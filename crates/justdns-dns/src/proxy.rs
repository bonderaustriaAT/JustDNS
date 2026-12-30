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
    CONNECTION, CONTENT_TYPE, COOKIE, HOST, HeaderMap, HeaderName, HeaderValue, LOCATION, SET_COOKIE, UPGRADE,
};
use hyper::{Method, Request, Response, StatusCode, Uri, Version};
use hyper_util::rt::TokioIo;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tokio::net::TcpStream;
use tokio::sync::{Notify, Semaphore};
use tokio_rustls::TlsConnector;
use tracing::{debug, warn};

/// Connect deadline to the target.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Default deadline for the target's response headers (long polling included).
pub const RESPONSE_TIMEOUT: Duration = Duration::from_secs(120);
/// Default idle limit of a proxied client connection (WebSocket, long requests).
pub const PROXY_IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// Open connections to targets at once.
static UPSTREAM: Semaphore = Semaphore::const_new(256);
/// Open WebSocket style tunnels at once.
static TUNNELS: Semaphore = Semaphore::const_new(256);

/// Body of a proxied or local answer.
pub type ProxyBody = BoxBody<Bytes, hyper::Error>;

/// Load-balancing strategy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LbStrategy {
    #[default]
    RoundRobin,
    Weighted,
    LeastConnections,
    IpHash,
}

/// One backend with its weight and active connection count.
struct LbBackend {
    target: ProxyTarget,
    weight: u32,
    active: std::sync::atomic::AtomicU32,
}

/// Selects a backend from multiple targets.
pub struct LoadBalancer {
    backends: Vec<LbBackend>,
    strategy: LbStrategy,
    counter: std::sync::atomic::AtomicUsize,
}

impl LoadBalancer {
    pub fn new(targets: Vec<(ProxyTarget, u32)>, strategy: LbStrategy) -> Self {
        Self {
            backends: targets
                .into_iter()
                .map(|(target, weight)| LbBackend {
                    target,
                    weight: weight.max(1),
                    active: std::sync::atomic::AtomicU32::new(0),
                })
                .collect(),
            strategy,
            counter: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    pub fn single(target: ProxyTarget) -> Self {
        Self::new(vec![(target, 1)], LbStrategy::RoundRobin)
    }

    pub fn pick(&self, client: IpAddr) -> Option<&ProxyTarget> {
        if self.backends.is_empty() {
            return None;
        }
        if self.backends.len() == 1 {
            return Some(&self.backends[0].target);
        }
        let idx = match self.strategy {
            LbStrategy::RoundRobin => {
                let n = self.counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                n % self.backends.len()
            }
            LbStrategy::Weighted => self.pick_weighted(),
            LbStrategy::LeastConnections => self.pick_least_conn(),
            LbStrategy::IpHash => {
                let hash = ip_hash(client);
                hash % self.backends.len()
            }
        };
        Some(&self.backends[idx].target)
    }

    /// Track connection start, returns a guard that decrements on drop.
    pub fn track(&self, client: IpAddr) -> Option<LbGuard<'_>> {
        let idx = self.index_of(client)?;
        self.backends[idx]
            .active
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(LbGuard {
            backend: &self.backends[idx],
        })
    }

    fn index_of(&self, client: IpAddr) -> Option<usize> {
        if self.backends.is_empty() {
            return None;
        }
        if self.backends.len() == 1 {
            return Some(0);
        }
        Some(match self.strategy {
            LbStrategy::RoundRobin => {
                // peek, don't advance
                self.counter.load(std::sync::atomic::Ordering::Relaxed) % self.backends.len()
            }
            LbStrategy::Weighted => self.pick_weighted(),
            LbStrategy::LeastConnections => self.pick_least_conn(),
            LbStrategy::IpHash => ip_hash(client) % self.backends.len(),
        })
    }

    fn pick_weighted(&self) -> usize {
        let total: u64 = self.backends.iter().map(|b| b.weight as u64).sum();
        if total == 0 {
            return 0;
        }
        let n = self.counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as u64;
        let mut target = n % total;
        for (i, b) in self.backends.iter().enumerate() {
            if target < b.weight as u64 {
                return i;
            }
            target -= b.weight as u64;
        }
        0
    }

    fn pick_least_conn(&self) -> usize {
        self.backends
            .iter()
            .enumerate()
            .min_by_key(|(_, b)| b.active.load(std::sync::atomic::Ordering::Relaxed))
            .map(|(i, _)| i)
            .unwrap_or(0)
    }
}

fn ip_hash(ip: IpAddr) -> usize {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ip.hash(&mut hasher);
    hasher.finish() as usize
}

/// Decrements active count on drop.
pub struct LbGuard<'a> {
    backend: &'a LbBackend,
}

impl Drop for LbGuard<'_> {
    fn drop(&mut self) {
        self.backend
            .active
            .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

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
    pub options: ProxyOptions,
}

/// Set or remove one header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderRule {
    /// `None` removes the header.
    pub value: Option<String>,
    pub name: String,
}

/// Per-entry proxy settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyOptions {
    /// `Host` = the target's address instead of the own domain.
    pub host_target: bool,
    /// Check the target's certificate (public CAs).
    pub verify_tls: bool,
    pub websocket: bool,
    /// Applied to the request after the proxy's own headers.
    pub request_headers: Vec<HeaderRule>,
    /// Applied to the target's answer.
    pub response_headers: Vec<HeaderRule>,
    pub response_timeout: Duration,
    pub idle_timeout: Duration,
    /// Largest request body in bytes.
    pub max_body: Option<u64>,
}

impl Default for ProxyOptions {
    fn default() -> Self {
        Self {
            host_target: false,
            verify_tls: false,
            websocket: true,
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            response_timeout: RESPONSE_TIMEOUT,
            idle_timeout: PROXY_IDLE_TIMEOUT,
            max_body: None,
        }
    }
}

/// What the access check let through, and what to hide from the target.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Admit {
    /// Session cookie of the proxy login, not passed on.
    pub strip_cookie: Option<String>,
    /// Basic-Auth credentials of the proxy, not passed on.
    pub strip_authorization: bool,
}

impl ProxyTarget {
    /// `host[:port]` as the target's own `Host`.
    fn authority(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == if self.https { 443 } else { 80 } {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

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
    admit: &Admit,
) -> Response<ProxyBody> {
    let options = &target.options;
    let upgrade = upgrade_of(req.headers());
    if upgrade.is_some() && !options.websocket {
        return simple(StatusCode::FORBIDDEN, None, "WebSocket is off for this address");
    }
    if let Some(max) = options.max_body
        && content_length(req.headers()).is_some_and(|len| len > max)
    {
        return simple(StatusCode::PAYLOAD_TOO_LARGE, None, "request too large");
    }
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
    let body_sent = Arc::new(BodyState::default());
    let upstream_req = match build_request(req, host, target, upgrade.as_ref(), client, admit, &body_sent)
    {
        Some(built) => built,
        None => return simple(StatusCode::BAD_REQUEST, None, "bad request"),
    };
    let mut sender = match connect(target, upgrade.is_some()).await {
        Ok(sender) => sender,
        Err(error) => {
            warn!(target = %target.host, %error, "JustPort proxy connect failed");
            return bad_gateway();
        }
    };
    // Response deadline counts from the end of the upload.
    let sent = body_sent.clone();
    let response_timeout = options.response_timeout;
    let deadline = async move {
        sent.done.notified().await;
        tokio::time::sleep(response_timeout).await;
    };
    let mut response = tokio::select! {
        answer = sender.send_request(upstream_req) => match answer {
            Ok(response) => response,
            Err(error) => {
                if body_sent.over.load(std::sync::atomic::Ordering::Relaxed) {
                    return simple(StatusCode::PAYLOAD_TOO_LARGE, None, "request too large");
                }
                warn!(target = %target.host, %error, "JustPort proxy request failed");
                return bad_gateway();
            }
        },
        () = deadline => return simple(StatusCode::GATEWAY_TIMEOUT, None, "target timed out"),
    };
    if response.status() == StatusCode::SWITCHING_PROTOCOLS
        && let Some(downstream) = downstream
    {
        let upstream = hyper::upgrade::on(&mut response);
        let idle = options.idle_timeout;
        tokio::spawn(async move {
            let _tunnel = tunnel;
            match tokio::try_join!(downstream, upstream) {
                Ok((down, up)) => {
                    let mut down = crate::net::IdleTimeout::new(TokioIo::new(down), idle);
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
    if let Some(cookie) = &admit.strip_cookie {
        drop_set_cookie(&mut parts.headers, cookie);
    }
    apply_rules(&mut parts.headers, &options.response_headers);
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

fn content_length(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(hyper::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok())
}

/// Set or remove headers; invalid names or values are skipped.
fn apply_rules(headers: &mut HeaderMap, rules: &[HeaderRule]) {
    for rule in rules {
        let Ok(name) = HeaderName::from_bytes(rule.name.as_bytes()) else {
            continue;
        };
        match &rule.value {
            None => {
                headers.remove(&name);
            }
            Some(value) => {
                if let Ok(value) = HeaderValue::from_str(value) {
                    headers.insert(name, value);
                }
            }
        }
    }
}

/// `Cookie` pairs as raw bytes (values may hold non-ASCII).
fn cookie_pairs(headers: &HeaderMap) -> Vec<Vec<u8>> {
    headers
        .get_all(COOKIE)
        .iter()
        .flat_map(|v| v.as_bytes().split(|b| *b == b';'))
        .map(<[u8]>::trim_ascii)
        .filter(|pair| !pair.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

/// Replace `Cookie` with `pairs` joined, none = no header.
fn set_cookies(headers: &mut HeaderMap, pairs: &[Vec<u8>]) {
    headers.remove(COOKIE);
    if !pairs.is_empty()
        && let Ok(value) = HeaderValue::from_bytes(&pairs.join(&b"; "[..]))
    {
        headers.insert(COOKIE, value);
    }
}

/// `Cookie` without the pairs named `name`.
fn drop_cookie(headers: &mut HeaderMap, name: &str) {
    let kept: Vec<Vec<u8>> = cookie_pairs(headers)
        .into_iter()
        .filter(|pair| pair.split(|b| *b == b'=').next().map(<[u8]>::trim_ascii) != Some(name.as_bytes()))
        .collect();
    set_cookies(headers, &kept);
}

/// `Set-Cookie` of the target without cookies named `name` (proxy login).
fn drop_set_cookie(headers: &mut HeaderMap, name: &str) {
    let kept: Vec<HeaderValue> = headers
        .get_all(SET_COOKIE)
        .iter()
        .filter(|value| {
            value.as_bytes().split(|b| *b == b'=').next().map(<[u8]>::trim_ascii)
                != Some(name.as_bytes())
        })
        .cloned()
        .collect();
    headers.remove(SET_COOKIE);
    for value in kept {
        headers.append(SET_COOKIE, value);
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Request body that signals when it is fully read and stops past a limit.
struct Tracked {
    inner: Incoming,
    done: Option<Arc<BodyState>>,
    left: Option<u64>,
}

/// Upload end and limit hit, shared with [`forward`].
#[derive(Default)]
struct BodyState {
    done: Notify,
    over: std::sync::atomic::AtomicBool,
}

impl Tracked {
    fn new(inner: Incoming, done: &Arc<BodyState>, limit: Option<u64>) -> Self {
        let mut tracked = Self {
            inner,
            done: Some(done.clone()),
            left: limit,
        };
        if tracked.inner.is_end_stream() {
            tracked.finish();
        }
        tracked
    }

    fn finish(&mut self) {
        if let Some(done) = self.done.take() {
            done.done.notify_one();
        }
    }
}

impl hyper::body::Body for Tracked {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Bytes>, BoxError>>> {
        use std::task::Poll;
        let this = self.get_mut();
        let poll = std::pin::Pin::new(&mut this.inner).poll_frame(cx);
        if matches!(poll, Poll::Ready(None | Some(Err(_)))) {
            this.finish();
        }
        if let (Poll::Ready(Some(Ok(frame))), Some(left)) = (&poll, this.left.as_mut())
            && let Some(data) = frame.data_ref()
        {
            let len = data.len() as u64;
            if len > *left {
                if let Some(state) = &this.done {
                    state.over.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                this.finish();
                return Poll::Ready(Some(Err("request body over the limit".into())));
            }
            *left -= len;
        }
        poll.map(|frame| frame.map(|result| result.map_err(BoxError::from)))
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
    target: &ProxyTarget,
    upgrade: Option<&HeaderValue>,
    client: IpAddr,
    admit: &Admit,
    body_sent: &Arc<BodyState>,
) -> Option<Request<Tracked>> {
    let (mut parts, body) = req.into_parts();
    let body = Tracked::new(body, body_sent, target.options.max_body);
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
    if headers.get_all(COOKIE).iter().count() > 1 {
        let pairs = cookie_pairs(headers);
        set_cookies(headers, &pairs);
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
    let own_host = if target.options.host_target {
        target.authority()
    } else {
        host.to_owned()
    };
    headers.insert(HOST, HeaderValue::from_str(&own_host).ok()?);
    if let Some(cookie) = &admit.strip_cookie {
        drop_cookie(headers, cookie);
    }
    if admit.strip_authorization {
        headers.remove(hyper::header::AUTHORIZATION);
    }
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
    apply_rules(headers, &target.options.request_headers);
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

pub fn is_internal_target(target: &ProxyTarget) -> bool {
    if let Ok(ip) = target.host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_link_local(),
            std::net::IpAddr::V6(v6) => v6.is_loopback(),
        };
    }
    target.addrs.iter().any(|ip| match ip {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => v6.is_loopback(),
    })
}

/// Abstraction over HTTP/1.1 and HTTP/2 upstream senders.
enum Upstream {
    H1(hyper::client::conn::http1::SendRequest<Tracked>),
    H2(hyper::client::conn::http2::SendRequest<Tracked>),
}

impl Upstream {
    async fn send_request(
        &mut self,
        req: Request<Tracked>,
    ) -> hyper::Result<Response<Incoming>> {
        match self {
            Self::H1(sender) => sender.send_request(req).await,
            Self::H2(sender) => sender.send_request(req).await,
        }
    }

}

async fn connect(
    target: &ProxyTarget,
    force_h1: bool,
) -> std::io::Result<Upstream> {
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
    if target.https {
        let name = ServerName::try_from(target.host.clone())
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
        if !target.options.verify_tls {
            tracing::warn!(host = %target.host, "Reverse-Proxy: TLS-Zertifikat wird nicht geprueft");
        }
        let tls = tokio::time::timeout(
            CONNECT_TIMEOUT,
            TlsConnector::from(client_config(target.options.verify_tls)).connect(name, tcp),
        )
        .await
        .map_err(|_| timed_out("TLS timed out"))??;
        let negotiated_h2 = !force_h1
            && tls.get_ref().1.alpn_protocol() == Some(b"h2");
        if negotiated_h2 {
            let (sender, connection) = hyper::client::conn::http2::Builder::new(
                hyper_util::rt::TokioExecutor::new(),
            )
            .handshake(TokioIo::new(tls))
            .await
            .map_err(std::io::Error::other)?;
            tokio::spawn(async move {
                let _slot = slot;
                if let Err(error) = connection.await {
                    debug!(%error, "JustPort proxy h2 upstream ended");
                }
            });
            return Ok(Upstream::H2(sender));
        }
        let (sender, connection) = hyper::client::conn::http1::Builder::new()
            .handshake(TokioIo::new(tls))
            .await
            .map_err(std::io::Error::other)?;
        tokio::spawn(async move {
            let _slot = slot;
            if let Err(error) = connection.with_upgrades().await {
                debug!(%error, "JustPort proxy h1+tls upstream ended");
            }
        });
        Ok(Upstream::H1(sender))
    } else {
        let (sender, connection) = hyper::client::conn::http1::Builder::new()
            .handshake(TokioIo::new(tcp))
            .await
            .map_err(std::io::Error::other)?;
        tokio::spawn(async move {
            let _slot = slot;
            if let Err(error) = connection.with_upgrades().await {
                debug!(%error, "JustPort proxy upstream connection ended");
            }
        });
        Ok(Upstream::H1(sender))
    }
}

/// TLS to the target: any certificate (home network services, self-signed),
/// or checked against the public CAs.
fn client_config(verify: bool) -> Arc<ClientConfig> {
    static CHECKED: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    if verify {
        return CHECKED
            .get_or_init(|| {
                #[allow(deprecated)]
                let provider = Arc::new(rustls::crypto::ring::default_provider());
                let roots = rustls::RootCertStore {
                    roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
                };
                let mut config = ClientConfig::builder_with_provider(provider)
                    .with_safe_default_protocol_versions()
                    .expect("ring supports the default protocol versions")
                    .with_root_certificates(roots)
                    .with_no_client_auth();
                config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
                Arc::new(config)
            })
            .clone();
    }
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
            config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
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
            options: ProxyOptions::default(),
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
        proxy_with(upstream, path, ProxyOptions::default(), Admit::default()).await
    }

    async fn proxy_with(
        upstream: u16,
        path: &str,
        options: ProxyOptions,
        admit: Admit,
    ) -> std::net::SocketAddr {
        let target = ProxyTarget {
            https: false,
            host: "127.0.0.1".into(),
            port: upstream,
            path: path.into(),
            addrs: Vec::new(),
            options,
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let target = target.clone();
                let admit = admit.clone();
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |req| {
                        let target = target.clone();
                        let admit = admit.clone();
                        async move {
                            Ok::<_, std::convert::Infallible>(
                                forward(
                                    req,
                                    "app.example.com",
                                    &target,
                                    "192.168.1.9".parse().unwrap(),
                                    &admit,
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

    #[tokio::test]
    async fn header_rules_host_and_admit_apply() {
        use tokio::io::AsyncWriteExt;
        let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = upstream.local_addr().unwrap().port();
        let seen = tokio::spawn(async move {
            let (mut stream, _) = upstream.accept().await.unwrap();
            let got = read_head(&mut stream).await;
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nX-Powered-By: php\r\nX-Frame-Options: ALLOW\r\nSet-Cookie: __Host-justport=evil; Path=/\r\nSet-Cookie: c=3\r\nContent-Length: 2\r\n\r\nok")
                .await
                .unwrap();
            got.to_ascii_lowercase()
        });
        let options = ProxyOptions {
            host_target: true,
            request_headers: vec![
                HeaderRule {
                    name: "x-test".into(),
                    value: Some("yes".into()),
                },
                HeaderRule {
                    name: "x-drop".into(),
                    value: None,
                },
            ],
            response_headers: vec![
                HeaderRule {
                    name: "x-frame-options".into(),
                    value: Some("SAMEORIGIN".into()),
                },
                HeaderRule {
                    name: "x-powered-by".into(),
                    value: None,
                },
            ],
            ..ProxyOptions::default()
        };
        let admit = Admit {
            strip_cookie: Some("__Host-justport".into()),
            strip_authorization: true,
        };
        let addr = proxy_with(port, "", options, admit).await;
        let (_, answer) = raw(
            addr,
            "GET /a HTTP/1.1\r\nHost: app.example.com\r\nX-Drop: 1\r\nAuthorization: Basic eDp5\r\nCookie: a=1; __Host-justport=secret; b=2\r\n\r\n",
        )
        .await;
        let answer = answer.to_ascii_lowercase();
        assert!(answer.starts_with("http/1.1 200"), "{answer}");
        assert!(answer.contains("x-frame-options: sameorigin"), "{answer}");
        assert!(!answer.contains("x-powered-by"), "{answer}");
        assert!(!answer.contains("evil"), "{answer}");
        assert!(answer.contains("set-cookie: c=3"), "{answer}");
        let seen = seen.await.unwrap();
        assert!(seen.contains(&format!("host: 127.0.0.1:{port}")), "{seen}");
        assert!(seen.contains("x-test: yes"), "{seen}");
        assert!(!seen.contains("x-drop"), "{seen}");
        assert!(!seen.contains("authorization"), "{seen}");
        assert!(!seen.contains("secret"), "{seen}");
        assert!(seen.contains("a=1"), "{seen}");
        assert!(seen.contains("b=2"), "{seen}");
    }

    #[tokio::test]
    async fn websocket_off_and_upload_limit() {
        let dead = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = dead.local_addr().unwrap().port();
        drop(dead);
        let options = ProxyOptions {
            websocket: false,
            max_body: Some(10),
            ..ProxyOptions::default()
        };
        let addr = proxy_with(port, "", options, Admit::default()).await;
        let (_, answer) = raw(
            addr,
            "GET /ws HTTP/1.1\r\nHost: app.example.com\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n",
        )
        .await;
        assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
        let (_, answer) = raw(
            addr,
            "POST /up HTTP/1.1\r\nHost: app.example.com\r\nContent-Length: 11\r\n\r\n01234567890",
        )
        .await;
        assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
    }

    #[tokio::test]
    async fn chunked_upload_over_the_limit_gets_413() {
        use tokio::io::AsyncReadExt;
        let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = upstream.local_addr().unwrap().port();
        // Target reads the body and never answers.
        tokio::spawn(async move {
            let (mut stream, _) = upstream.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            while matches!(stream.read(&mut buf).await, Ok(n) if n > 0) {}
        });
        let options = ProxyOptions {
            max_body: Some(10),
            ..ProxyOptions::default()
        };
        let addr = proxy_with(port, "", options, Admit::default()).await;
        let (_, answer) = raw(
            addr,
            "POST /up HTTP/1.1\r\nHost: app.example.com\r\nTransfer-Encoding: chunked\r\n\r\n10\r\n0123456789abcdef\r\n0\r\n\r\n",
        )
        .await;
        assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
    }

    #[test]
    fn ipv6_origin_has_brackets() {
        let target = ProxyTarget {
            https: false,
            host: "fd00::5".into(),
            port: 8080,
            path: String::new(),
            addrs: Vec::new(),
            options: ProxyOptions::default(),
        };
        assert_eq!(target.origins(), vec!["http://[fd00::5]:8080".to_owned()]);
    }
}
