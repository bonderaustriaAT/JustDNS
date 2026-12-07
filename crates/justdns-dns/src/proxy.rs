// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Small reverse proxy for JustPort entries with an own domain: HTTPS ends
//! here, the request goes on to the target over HTTP/1.1, WebSocket included.

use std::net::IpAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Empty, Full};
use hyper::body::Body as _;
use hyper::body::Incoming;
use hyper::header::{
    CONNECTION, CONTENT_TYPE, COOKIE, HOST, HeaderMap, HeaderName, HeaderValue, LOCATION, UPGRADE,
};
use hyper::{Method, Request, Response, StatusCode, Uri, Version};
use hyper_util::rt::TokioIo;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{Notify, Semaphore};
use tokio_rustls::TlsConnector;
use tracing::debug;

/// Connect deadline to the target.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Deadline for the target's response headers (long polling included).
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(120);
/// Idle limit of a proxied client connection (WebSocket, long requests).
pub const PROXY_IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// Open connections to targets at once.
static UPSTREAM: Semaphore = Semaphore::const_new(256);
/// Open WebSocket style tunnels at once.
static TUNNELS: Semaphore = Semaphore::const_new(256);

/// Body of a proxied or local answer.
pub type ProxyBody = BoxBody<Bytes, hyper::Error>;

/// Where an own domain is proxied to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyTarget {
    /// Target speaks HTTPS (certificate not checked).
    pub https: bool,
    /// Host or IP, no brackets.
    pub host: String,
    pub port: u16,
    /// Start path for `/` (`""` = none).
    pub path: String,
    /// Addresses of `host` from JustDNS (empty = system resolver).
    pub addrs: Vec<IpAddr>,
}

impl ProxyTarget {
    /// `scheme://authority` forms the target may put in a `Location`.
    fn origins(&self) -> Vec<String> {
        let scheme = if self.https { "https" } else { "http" };
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let mut out = vec![format!("{scheme}://{host}:{}", self.port)];
        if self.port == if self.https { 443 } else { 80 } {
            out.push(format!("{scheme}://{host}"));
        }
        out
    }
}

/// Wrap a fixed body.
pub fn full(body: impl Into<Bytes>) -> ProxyBody {
    Full::new(body.into())
        .map_err(|never| match never {})
        .boxed()
}

fn empty() -> ProxyBody {
    Empty::new().map_err(|never| match never {}).boxed()
}

/// Forward `req` for the own domain `host` to `target`.
pub async fn forward(
    mut req: Request<Incoming>,
    host: &str,
    target: &ProxyTarget,
    client: IpAddr,
) -> Response<ProxyBody> {
    let upgrade = upgrade_of(req.headers());
    let page = matches!(*req.method(), Method::GET | Method::HEAD) && upgrade.is_none();
    if page && req.uri().path() == "/" && !target.path.is_empty() && target.path != "/" {
        let mut to = target.path.clone();
        if let Some(query) = req.uri().query() {
            to.push('?');
            to.push_str(query);
        }
        return simple(StatusCode::FOUND, Some(to), "");
    }
    let tunnel = match upgrade {
        Some(_) => match TUNNELS.try_acquire() {
            Ok(permit) => Some(permit),
            Err(_) => return simple(StatusCode::SERVICE_UNAVAILABLE, None, "too many tunnels"),
        },
        None => None,
    };
    let downstream = upgrade.as_ref().map(|_| hyper::upgrade::on(&mut req));
    let body_sent = Arc::new(Notify::new());
    let upstream_req = match build_request(req, host, upgrade.as_ref(), client, &body_sent) {
        Some(built) => built,
        None => return simple(StatusCode::BAD_REQUEST, None, "bad request"),
    };
    let mut sender = match connect(target).await {
        Ok(sender) => sender,
        Err(error) => {
            debug!(target = %target.host, %error, "JustPort proxy connect failed");
            return bad_gateway();
        }
    };
    // Response deadline counts from the end of the upload.
    let sent = body_sent.clone();
    let deadline = async move {
        sent.notified().await;
        tokio::time::sleep(RESPONSE_TIMEOUT).await;
    };
    let mut response = tokio::select! {
        answer = sender.send_request(upstream_req) => match answer {
            Ok(response) => response,
            Err(error) => {
                debug!(target = %target.host, %error, "JustPort proxy request failed");
                return bad_gateway();
            }
        },
        () = deadline => return simple(StatusCode::GATEWAY_TIMEOUT, None, "target timed out"),
    };
    if response.status() == StatusCode::SWITCHING_PROTOCOLS
        && let Some(downstream) = downstream
    {
        let upstream = hyper::upgrade::on(&mut response);
        tokio::spawn(async move {
            let _tunnel = tunnel;
            match tokio::try_join!(downstream, upstream) {
                Ok((down, up)) => {
                    let mut down =
                        crate::net::IdleTimeout::new(TokioIo::new(down), PROXY_IDLE_TIMEOUT);
                    let mut up = TokioIo::new(up);
                    let _ = tokio::io::copy_bidirectional(&mut down, &mut up).await;
                }
                Err(error) => debug!(%error, "JustPort proxy upgrade failed"),
            }
        });
        let (parts, _) = response.into_parts();
        let mut out = Response::from_parts(parts, empty());
        *out.version_mut() = Version::HTTP_11;
        return out;
    }
    let (mut parts, body) = response.into_parts();
    strip_hop_by_hop(&mut parts.headers, false);
    rewrite_location(&mut parts.headers, target, host);
    parts.version = Version::HTTP_11;
    Response::from_parts(parts, body.boxed())
}

/// Upgrade token of a WebSocket style request.
fn upgrade_of(headers: &HeaderMap) -> Option<HeaderValue> {
    let wants = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"));
    if wants {
        headers.get(UPGRADE).cloned()
    } else {
        None
    }
}

/// Request body that signals when it is fully read.
struct Tracked {
    inner: Incoming,
    done: Option<Arc<Notify>>,
}

impl Tracked {
    fn new(inner: Incoming, done: &Arc<Notify>) -> Self {
        let mut tracked = Self {
            inner,
            done: Some(done.clone()),
        };
        if tracked.inner.is_end_stream() {
            tracked.finish();
        }
        tracked
    }

    fn finish(&mut self) {
        if let Some(done) = self.done.take() {
            done.notify_one();
        }
    }
}

impl hyper::body::Body for Tracked {
    type Data = Bytes;
    type Error = hyper::Error;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Bytes>, hyper::Error>>> {
        let this = self.get_mut();
        let poll = std::pin::Pin::new(&mut this.inner).poll_frame(cx);
        if matches!(poll, std::task::Poll::Ready(None | Some(Err(_)))) {
            this.finish();
        }
        poll
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        self.inner.size_hint()
    }
}

fn build_request(
    req: Request<Incoming>,
    host: &str,
    upgrade: Option<&HeaderValue>,
    client: IpAddr,
    body_sent: &Arc<Notify>,
) -> Option<Request<Tracked>> {
    let (mut parts, body) = req.into_parts();
    let body = Tracked::new(body, body_sent);
    let path = parts
        .uri
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");
    parts.uri = path.parse::<Uri>().ok()?;
    parts.version = Version::HTTP_11;
    let headers = &mut parts.headers;
    strip_hop_by_hop(headers, true);
    // HTTP/2 cookie crumbs as one HTTP/1.1 header.
    let cookies: Vec<String> = headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(str::to_owned)
        .collect();
    if cookies.len() > 1 {
        headers.insert(COOKIE, HeaderValue::from_str(&cookies.join("; ")).ok()?);
    }
    for name in [
        "x-forwarded-for",
        "x-forwarded-proto",
        "x-forwarded-host",
        "x-real-ip",
        "forwarded",
        "x-forwarded-port",
        "x-forwarded-prefix",
        "x-forwarded-server",
        "x-forwarded-ssl",
        "x-original-forwarded-for",
        "x-client-ip",
        "true-client-ip",
        "cf-connecting-ip",
    ] {
        headers.remove(name);
    }
    headers.insert(HOST, HeaderValue::from_str(host).ok()?);
    let ip = HeaderValue::from_str(&client.to_string()).ok()?;
    headers.insert(HeaderName::from_static("x-forwarded-for"), ip.clone());
    headers.insert(HeaderName::from_static("x-real-ip"), ip);
    headers.insert(
        HeaderName::from_static("x-forwarded-proto"),
        HeaderValue::from_static("https"),
    );
    headers.insert(
        HeaderName::from_static("x-forwarded-host"),
        HeaderValue::from_str(host).ok()?,
    );
    if let Some(upgrade) = upgrade {
        headers.insert(CONNECTION, HeaderValue::from_static("upgrade"));
        headers.insert(UPGRADE, upgrade.clone());
    }
    Some(Request::from_parts(parts, body))
}

/// Drop hop-by-hop headers and those named in `Connection`.
fn strip_hop_by_hop(headers: &mut HeaderMap, request: bool) {
    let named: Vec<String> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|token| token.trim().to_ascii_lowercase())
        .filter(|token| !token.is_empty())
        .collect();
    for name in named {
        headers.remove(name.as_str());
    }
    for name in [
        "connection",
        "keep-alive",
        "proxy-connection",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        headers.remove(name);
    }
    if request {
        headers.remove(HOST);
    }
}

/// Target origin in `Location` → the own domain.
fn rewrite_location(headers: &mut HeaderMap, target: &ProxyTarget, host: &str) {
    let Some(location) = headers.get(LOCATION).and_then(|v| v.to_str().ok()) else {
        return;
    };
    let mut origins = target.origins();
    origins.push(format!("http://{host}"));
    for origin in origins {
        let rest = location
            .get(..origin.len())
            .filter(|head| head.eq_ignore_ascii_case(&origin))
            .map(|_| &location[origin.len()..]);
        if let Some(rest) = rest
            && (rest.is_empty() || rest.starts_with(['/', '?', '#']))
        {
            let to = format!("https://{host}{rest}");
            if let Ok(value) = HeaderValue::from_str(&to) {
                headers.insert(LOCATION, value);
            }
            return;
        }
    }
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

async fn connect(
    target: &ProxyTarget,
) -> std::io::Result<hyper::client::conn::http1::SendRequest<Tracked>> {
    let timed_out = |what: &str| std::io::Error::new(std::io::ErrorKind::TimedOut, what.to_owned());
    let slot = tokio::time::timeout(CONNECT_TIMEOUT, UPSTREAM.acquire())
        .await
        .map_err(|_| timed_out("too many target connections"))?
        .map_err(std::io::Error::other)?;
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, async {
        if target.addrs.is_empty() {
            TcpStream::connect((target.host.as_str(), target.port)).await
        } else {
            let addrs: Vec<std::net::SocketAddr> = target
                .addrs
                .iter()
                .map(|ip| std::net::SocketAddr::new(*ip, target.port))
                .collect();
            TcpStream::connect(&addrs[..]).await
        }
    })
    .await
    .map_err(|_| timed_out("connect timed out"))??;
    let _ = tcp.set_nodelay(true);
    let io: Box<dyn Io> = if target.https {
        let name = ServerName::try_from(target.host.clone())
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
        let tls = tokio::time::timeout(
            CONNECT_TIMEOUT,
            TlsConnector::from(client_config()).connect(name, tcp),
        )
        .await
        .map_err(|_| timed_out("TLS timed out"))??;
        Box::new(tls)
    } else {
        Box::new(tcp)
    };
    let (sender, connection) = hyper::client::conn::http1::Builder::new()
        .handshake(TokioIo::new(io))
        .await
        .map_err(std::io::Error::other)?;
    tokio::spawn(async move {
        let _slot = slot;
        if let Err(error) = connection.with_upgrades().await {
            debug!(%error, "JustPort proxy upstream connection ended");
        }
    });
    Ok(sender)
}

/// TLS to the target: any certificate (home network services, self-signed).
fn client_config() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            #[allow(deprecated)]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let mut config = ClientConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()
                .expect("ring supports the default protocol versions")
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AnyCert(provider)))
                .with_no_client_auth();
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
            Arc::new(config)
        })
        .clone()
}

/// Accepts any certificate, still checks the handshake signature.
#[derive(Debug)]
struct AnyCert(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCert {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn bad_gateway() -> Response<ProxyBody> {
    simple(
        StatusCode::BAD_GATEWAY,
        None,
        "JustPort: target not reachable",
    )
}

fn simple(status: StatusCode, location: Option<String>, text: &'static str) -> Response<ProxyBody> {
    let mut builder = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/plain; charset=utf-8")
        .header("cache-control", "no-store");
    if let Some(location) = location
        && let Ok(value) = HeaderValue::from_str(&location)
    {
        builder = builder.header(LOCATION, value);
    }
    builder
        .body(full(text))
        .unwrap_or_else(|_| Response::new(full("")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(https: bool, port: u16) -> ProxyTarget {
        ProxyTarget {
            https,
            host: "192.168.20.61".into(),
            port,
            path: String::new(),
            addrs: Vec::new(),
        }
    }

    #[test]
    fn location_of_the_target_points_to_the_own_domain() {
        let mut headers = HeaderMap::new();
        headers.insert(
            LOCATION,
            HeaderValue::from_static("https://192.168.20.61:8787/login?x=1"),
        );
        rewrite_location(&mut headers, &target(true, 8787), "artex.example.com");
        assert_eq!(headers[LOCATION], "https://artex.example.com/login?x=1");
    }

    #[test]
    fn default_port_and_foreign_locations() {
        let mut headers = HeaderMap::new();
        headers.insert(LOCATION, HeaderValue::from_static("http://192.168.20.61/a"));
        rewrite_location(&mut headers, &target(false, 80), "kino.example.com");
        assert_eq!(headers[LOCATION], "https://kino.example.com/a");

        let mut headers = HeaderMap::new();
        headers.insert(
            LOCATION,
            HeaderValue::from_static("https://other.example/a"),
        );
        rewrite_location(&mut headers, &target(false, 80), "kino.example.com");
        assert_eq!(headers[LOCATION], "https://other.example/a");

        let mut headers = HeaderMap::new();
        headers.insert(
            LOCATION,
            HeaderValue::from_static("http://192.168.20.61:8096evil/a"),
        );
        rewrite_location(&mut headers, &target(false, 8096), "kino.example.com");
        assert_eq!(headers[LOCATION], "http://192.168.20.61:8096evil/a");
    }

    #[test]
    fn plain_http_location_of_the_own_domain_becomes_https() {
        let mut headers = HeaderMap::new();
        headers.insert(
            LOCATION,
            HeaderValue::from_static("HTTP://Kino.Example.com/x"),
        );
        rewrite_location(&mut headers, &target(false, 8096), "kino.example.com");
        assert_eq!(headers[LOCATION], "https://kino.example.com/x");
    }

    #[test]
    fn hop_by_hop_headers_are_dropped() {
        let mut headers = HeaderMap::new();
        headers.insert(CONNECTION, HeaderValue::from_static("keep-alive, x-secret"));
        headers.insert("x-secret", HeaderValue::from_static("1"));
        headers.insert("keep-alive", HeaderValue::from_static("timeout=5"));
        headers.insert("transfer-encoding", HeaderValue::from_static("chunked"));
        headers.insert("cookie", HeaderValue::from_static("a=b"));
        headers.insert(HOST, HeaderValue::from_static("x"));
        strip_hop_by_hop(&mut headers, true);
        assert_eq!(headers.len(), 1);
        assert_eq!(headers["cookie"], "a=b");
    }

    #[test]
    fn websocket_upgrade_is_detected() {
        let mut headers = HeaderMap::new();
        headers.insert(CONNECTION, HeaderValue::from_static("keep-alive, Upgrade"));
        headers.insert(UPGRADE, HeaderValue::from_static("websocket"));
        assert_eq!(upgrade_of(&headers).unwrap(), "websocket");
        headers.insert(CONNECTION, HeaderValue::from_static("keep-alive"));
        assert!(upgrade_of(&headers).is_none());
    }

    /// Proxy in front of `upstream`, served on a fresh local port.
    async fn proxy_in_front_of(upstream: u16, path: &str) -> std::net::SocketAddr {
        let target = ProxyTarget {
            https: false,
            host: "127.0.0.1".into(),
            port: upstream,
            path: path.into(),
            addrs: Vec::new(),
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let target = target.clone();
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |req| {
                        let target = target.clone();
                        async move {
                            Ok::<_, std::convert::Infallible>(
                                forward(
                                    req,
                                    "app.example.com",
                                    &target,
                                    "192.168.1.9".parse().unwrap(),
                                )
                                .await,
                            )
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .with_upgrades()
                        .await;
                });
            }
        });
        addr
    }

    /// Read until the end of the header block.
    async fn read_head(stream: &mut TcpStream) -> String {
        use tokio::io::AsyncReadExt;
        let mut buf = vec![0u8; 4096];
        let mut got = String::new();
        while !got.contains("\r\n\r\n") {
            let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut buf))
                .await
                .expect("read timed out")
                .unwrap();
            assert!(n > 0, "closed early: {got}");
            got.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        got
    }

    async fn raw(addr: std::net::SocketAddr, request: &str) -> (TcpStream, String) {
        use tokio::io::AsyncWriteExt;
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let head = read_head(&mut stream).await;
        (stream, head)
    }

    #[tokio::test]
    async fn request_is_forwarded_with_host_and_rewritten_location() {
        use tokio::io::AsyncWriteExt;
        let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = upstream.local_addr().unwrap().port();
        let seen = tokio::spawn(async move {
            let (mut stream, _) = upstream.accept().await.unwrap();
            let got = read_head(&mut stream).await;
            let reply = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/next\r\nContent-Length: 2\r\n\r\nok"
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
            got.to_ascii_lowercase()
        });
        let addr = proxy_in_front_of(port, "").await;
        let (_, answer) = raw(
            addr,
            "GET /login?a=1 HTTP/1.1\r\nHost: app.example.com\r\nX-Forwarded-For: 6.6.6.6\r\n\r\n",
        )
        .await;
        assert!(answer.starts_with("HTTP/1.1 302"), "{answer}");
        assert!(
            answer.contains("location: https://app.example.com/next"),
            "{answer}"
        );
        let seen = seen.await.unwrap();
        assert!(seen.starts_with("get /login?a=1 http/1.1"), "{seen}");
        assert!(seen.contains("host: app.example.com"), "{seen}");
        assert!(seen.contains("x-forwarded-proto: https"), "{seen}");
        assert!(seen.contains("x-forwarded-for: 192.168.1.9"), "{seen}");
        assert!(!seen.contains("6.6.6.6"), "{seen}");
    }

    #[tokio::test]
    async fn websocket_upgrade_passes_through() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = upstream.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut stream, _) = upstream.accept().await.unwrap();
            let got = read_head(&mut stream).await;
            assert!(
                got.to_ascii_lowercase().contains("upgrade: websocket"),
                "{got}"
            );
            stream
                .write_all(
                    b"HTTP/1.1 101 Switching Protocols\r\nConnection: upgrade\r\nUpgrade: websocket\r\n\r\n",
                )
                .await
                .unwrap();
            let mut buf = vec![0u8; 64];
            loop {
                let n = stream.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                stream.write_all(&buf[..n]).await.unwrap();
            }
        });
        let addr = proxy_in_front_of(port, "").await;
        let (mut stream, answer) = raw(
            addr,
            "GET /ws HTTP/1.1\r\nHost: app.example.com\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n",
        )
        .await;
        assert!(answer.starts_with("HTTP/1.1 101"), "{answer}");
        stream.write_all(b"ping").await.unwrap();
        let mut buf = [0u8; 4];
        tokio::time::timeout(Duration::from_secs(10), stream.read_exact(&mut buf))
            .await
            .expect("echo timed out")
            .unwrap();
        assert_eq!(&buf, b"ping");
    }

    #[tokio::test]
    async fn root_goes_to_the_start_path_and_dead_target_is_502() {
        let dead = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = dead.local_addr().unwrap().port();
        drop(dead);
        let addr = proxy_in_front_of(port, "/web/index.html").await;
        let (_, answer) = raw(addr, "GET /?x=1 HTTP/1.1\r\nHost: app.example.com\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 302"), "{answer}");
        assert!(answer.contains("location: /web/index.html?x=1"), "{answer}");
        // Not a page load: forwarded, so the dead target answers 502.
        let (_, answer) = raw(
            addr,
            "POST / HTTP/1.1\r\nHost: app.example.com\r\nContent-Length: 0\r\n\r\n",
        )
        .await;
        assert!(answer.starts_with("HTTP/1.1 502"), "{answer}");
        let (_, answer) = raw(addr, "GET /a HTTP/1.1\r\nHost: app.example.com\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 502"), "{answer}");
    }

    #[test]
    fn ipv6_origin_has_brackets() {
        let target = ProxyTarget {
            https: false,
            host: "fd00::5".into(),
            port: 8080,
            path: String::new(),
            addrs: Vec::new(),
        };
        assert_eq!(target.origins(), vec!["http://[fd00::5]:8080".to_owned()]);
    }
}
