// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The module web server.
//!
//! JustHome serves its glass page here and JustPort its reverse proxy, both on
//! plain HTTP (port 80) and on HTTPS (port 443). A request is handed to the
//! first [`PortalHandler`] that claims the host it names; a host no handler
//! claims gets a plain `404`.
//!
//! The `Host` is read from the HTTP/2 `:authority` pseudo-header as well as a
//! `Host` request header, so the host match works whether a browser speaks
//! HTTP/1.1 or HTTP/2 (an HTTP/2 client sends no `Host` header at all). Behind
//! the operator's own reverse proxy the original host comes from
//! `X-Forwarded-Host` instead, which is read only while that is trusted.
//!
//! The served certificate sits behind an [`ArcSwap`] so the binary's supervisor
//! can swap it live when the selected certificate changes, without rebinding the
//! listeners.

use std::convert::Infallible;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use arc_swap::ArcSwap;
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{CONTENT_TYPE, HOST, HeaderMap, HeaderValue};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use rustls::ServerConfig;
use rustls::server::Acceptor;
use tokio::net::TcpListener;
use tokio_rustls::LazyConfigAcceptor;
use tracing::debug;

use crate::net::{self, IdleTimeout};
use crate::proxy::{self, Admit, ProxyBody, ProxyTarget};

/// A request handed to a [`PortalHandler`]: the parts a portal needs, already
/// read (the body is capped at [`MAX_PORTAL_BODY`]).
#[derive(Clone, Debug)]
pub struct PortalRequest {
    pub method: String,
    pub path: String,
    pub query: String,
    /// The host the request named, lowercased, port dropped.
    pub host: String,
    pub cookie: Option<String>,
    pub accept_language: Option<String>,
    pub body: Bytes,
    pub client: IpAddr,
    /// Whether the request came in over TLS.
    pub https: bool,
    /// `Origin` header (CSRF check of own forms).
    pub origin: Option<String>,
    /// Came in on a JustPort certificate connection (own domain, proxied).
    pub proxied: bool,
}

/// A portal's answer.
#[derive(Clone, Debug)]
pub struct PortalResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub headers: Vec<(&'static str, String)>,
    pub body: Bytes,
}

/// The most a portal request body may be, in bytes (a login form).
pub const MAX_PORTAL_BODY: usize = 4096;

/// Serves pages for hostnames it claims (JustHome). Checked before the block
/// page, so a claimed host never reaches another handler.
pub trait PortalHandler: Send + Sync {
    /// Whether `host` (lowercased, no port) is served by this handler.
    fn claims(&self, host: &str) -> bool;
    /// Answer one request for a claimed host.
    fn serve(
        &self,
        request: PortalRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = PortalResponse> + Send + '_>>;
    /// Whether the shared HTTP listener is up.
    fn set_listening(&self, _up: bool) {}
    /// Whether a TLS handshake for `sni` is dropped before any certificate is
    /// sent, so a browser's HTTPS-first try falls back to HTTP (JustPort).
    fn refuse_tls(&self, _sni: &str) -> bool {
        false
    }
    /// Own TLS config for `sni`, served instead of the shared certificate.
    fn tls_config(&self, _sni: &str) -> Option<Arc<ServerConfig>> {
        None
    }
    /// Whether the host should redirect HTTP→HTTPS (force_https setting).
    fn proxy_force_https(&self, _host: &str) -> bool {
        false
    }
    /// Domain redirect: returns the target URL for a 301 redirect, if any.
    fn proxy_redirect(&self, _host: &str, _path: &str) -> Option<String> {
        None
    }
    /// Reverse-proxy target for an HTTPS request to `host` (JustPort own domain).
    /// `client` is used for load-balancing strategies like IP-hash.
    /// `path` enables path-based routing (prefix/exact match).
    fn proxy_target(&self, _host: &str, _path: &str, _client: IpAddr) -> Option<ProxyTarget> {
        None
    }
    /// Access check before a request is proxied to `host`. Paths under
    /// [`PROXY_OWN_PATH`] never reach the target, they go to [`Self::serve`].
    fn proxy_gate(
        &self,
        _host: &str,
        _request: GateRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Gate> + Send + '_>> {
        Box::pin(std::future::ready(Gate::Pass(Admit::default())))
    }
    /// Log a completed proxy request (access log).
    fn proxy_access_log(&self, _entry: AccessLogEntry) {}
    /// Check the response cache for a GET request.
    fn proxy_cache_get(&self, _host: &str, _path: &str) -> Option<CachedProxyResponse> {
        None
    }
    /// Store a response in the cache (only called for cacheable GET responses).
    fn proxy_cache_store(&self, _host: &str, _path: &str, _response: CachedProxyResponse) {}
}

/// A cached proxy response (status + headers + body + TTL).
#[derive(Clone)]
pub struct CachedProxyResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: bytes::Bytes,
}

/// One completed proxy request for the access log.
pub struct AccessLogEntry {
    pub timestamp: std::time::SystemTime,
    pub client: IpAddr,
    pub host: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub latency_ms: u64,
    pub bytes_sent: u64,
}

/// Paths on a proxied domain that the portal serves itself (login, logout).
pub const PROXY_OWN_PATH: &str = "/.justport/";

/// The parts of a proxied request the access check sees.
#[derive(Clone, Debug)]
pub struct GateRequest {
    pub client: IpAddr,
    pub method: String,
    /// Path with query, as requested.
    pub path: String,
    pub cookie: Option<String>,
    pub authorization: Option<String>,
    pub accept_language: Option<String>,
}

/// Result of the access check.
#[derive(Clone, Debug)]
pub enum Gate {
    Pass(Admit),
    /// Answer here instead (403, login page, 401).
    Answer(PortalResponse),
}

/// The portal handler shared with the serving tasks, if one is wired.
pub type SharedPortal = Option<Arc<dyn PortalHandler>>;

/// Several portal handlers behind one listener (JustHome, JustPort). The first
/// that claims a host serves it.
pub struct PortalChain(Vec<Arc<dyn PortalHandler>>);

impl PortalChain {
    pub fn new(handlers: Vec<Arc<dyn PortalHandler>>) -> Self {
        Self(handlers)
    }

    fn claimant(&self, host: &str) -> Option<&Arc<dyn PortalHandler>> {
        self.0.iter().find(|handler| handler.claims(host))
    }
}

impl PortalHandler for PortalChain {
    fn claims(&self, host: &str) -> bool {
        self.claimant(host).is_some()
    }

    fn serve(
        &self,
        request: PortalRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = PortalResponse> + Send + '_>> {
        match self.claimant(&request.host) {
            Some(handler) => handler.serve(request),
            None => Box::pin(async {
                PortalResponse {
                    status: 404,
                    content_type: "text/plain; charset=utf-8",
                    headers: Vec::new(),
                    body: Bytes::from_static(b"not found"),
                }
            }),
        }
    }

    fn set_listening(&self, up: bool) {
        for handler in &self.0 {
            handler.set_listening(up);
        }
    }

    fn refuse_tls(&self, sni: &str) -> bool {
        self.claimant(sni)
            .is_some_and(|handler| handler.refuse_tls(sni))
    }

    fn tls_config(&self, sni: &str) -> Option<Arc<ServerConfig>> {
        self.claimant(sni)
            .and_then(|handler| handler.tls_config(sni))
    }

    fn proxy_force_https(&self, host: &str) -> bool {
        self.claimant(host)
            .is_some_and(|handler| handler.proxy_force_https(host))
    }

    fn proxy_redirect(&self, host: &str, path: &str) -> Option<String> {
        self.claimant(host)
            .and_then(|handler| handler.proxy_redirect(host, path))
    }

    fn proxy_target(&self, host: &str, path: &str, client: IpAddr) -> Option<ProxyTarget> {
        self.claimant(host)
            .and_then(|handler| handler.proxy_target(host, path, client))
    }

    fn proxy_cache_get(&self, host: &str, path: &str) -> Option<CachedProxyResponse> {
        self.claimant(host)
            .and_then(|handler| handler.proxy_cache_get(host, path))
    }

    fn proxy_cache_store(&self, host: &str, path: &str, response: CachedProxyResponse) {
        if let Some(handler) = self.claimant(host) {
            handler.proxy_cache_store(host, path, response);
        }
    }

    fn proxy_access_log(&self, entry: AccessLogEntry) {
        if let Some(handler) = self.claimant(&entry.host) {
            handler.proxy_access_log(entry);
        }
    }

    fn proxy_gate(
        &self,
        host: &str,
        request: GateRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Gate> + Send + '_>> {
        match self.claimant(host) {
            Some(handler) => handler.proxy_gate(host, request),
            None => Box::pin(std::future::ready(Gate::Pass(Admit::default()))),
        }
    }
}

/// Whether `X-Forwarded-Host` and `X-Forwarded-For` are trusted to carry what
/// the visitor originally asked for. Set only while the listener sits **behind
/// the operator's own reverse proxy** (which terminates TLS and forwards here
/// over HTTP): the proxy rewrites `Host`, so the host match has to read the
/// original from the header instead. Off by default, so a client can never spoof
/// the header when no proxy is in front. Held behind an [`AtomicBool`] so the
/// supervisor can flip it live.
pub type SharedTrust = Arc<AtomicBool>;

/// A live, swappable HTTPS server config, shared with the HTTPS serving task.
pub type SharedTls = Arc<ArcSwap<ServerConfig>>;

/// Serve the module pages over plain HTTP on `addr`. Returns only on a fatal
/// listener error (a dropped connection is routine and ignored).
pub async fn serve_http(
    addr: SocketAddr,
    trust: SharedTrust,
    portal: SharedPortal,
) -> io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    let builder = Arc::new(net::http_builder());
    let limit = net::connection_limit();
    loop {
        let (stream, peer, permit) = net::accept(&listener, &limit).await;
        let trust = trust.clone();
        let portal = portal.clone();
        let builder = builder.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let stream = IdleTimeout::new(stream, net::IDLE_TIMEOUT);
            let service = service_fn(move |req| {
                let trust = trust.clone();
                let portal = portal.clone();
                async move { Ok::<_, Infallible>(handle(req, &trust, &portal, peer, false).await) }
            });
            if let Err(error) = builder
                .serve_connection(TokioIo::new(stream), service)
                .await
            {
                debug!(%peer, %error, "portal HTTP connection ended");
            }
        });
    }
}

/// Serve the module pages over HTTPS on `addr`, reading the TLS config per
/// connection so a certificate change takes effect without rebinding.
pub async fn serve_https(
    addr: SocketAddr,
    tls: SharedTls,
    trust: SharedTrust,
    portal: SharedPortal,
) -> io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    let builder = Arc::new(net::http_builder());
    let limit = net::connection_limit();
    loop {
        let (stream, peer, permit) = net::accept(&listener, &limit).await;
        let config = tls.load_full();
        let trust = trust.clone();
        let portal = portal.clone();
        let builder = builder.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let long = Arc::new(AtomicU64::new(0));
            let stream = IdleTimeout::new(stream, net::IDLE_TIMEOUT).with_long(long.clone());
            let refuse = portal.clone();
            let handshake = async move {
                let start = LazyConfigAcceptor::new(Acceptor::default(), stream).await?;
                let sni = start
                    .client_hello()
                    .server_name()
                    .map(bare_host)
                    .unwrap_or_default();
                if let Some(own) = refuse.as_ref().and_then(|portal| portal.tls_config(&sni)) {
                    return start.into_stream(own).await.map(|s| Some((s, true)));
                }
                if refuse
                    .as_ref()
                    .is_some_and(|portal| portal.refuse_tls(&sni))
                {
                    return Ok(None);
                }
                start.into_stream(config).await.map(|s| Some((s, false)))
            };
            let (stream, own) = match tokio::time::timeout(net::HANDSHAKE_TIMEOUT, handshake).await
            {
                Ok(Ok(Some(accepted))) => accepted,
                // JustPort name: close before any certificate, the browser retries on HTTP.
                Ok(Ok(None)) => {
                    debug!(%peer, "portal TLS refused for a JustPort name");
                    return;
                }
                // A client aborting at the certificate warning is routine.
                Ok(Err(error)) => {
                    debug!(%peer, %error, "portal TLS handshake failed");
                    return;
                }
                Err(_) => {
                    debug!(%peer, "portal TLS handshake timed out");
                    return;
                }
            };
            let service = service_fn(move |req| {
                let trust = trust.clone();
                let portal = portal.clone();
                let long = own.then(|| long.clone());
                async move {
                    Ok::<_, Infallible>(handle_https(req, &trust, &portal, peer, long).await)
                }
            });
            if let Err(error) = builder
                .serve_connection_with_upgrades(TokioIo::new(stream), service)
                .await
            {
                debug!(%peer, %error, "portal HTTPS connection ended");
            }
        });
    }
}

/// Parse `Cache-Control: max-age=N` or `Cache-Control: s-maxage=N`.
fn parse_cache_ttl(headers: &hyper::HeaderMap) -> Option<u32> {
    let val = headers.get(hyper::header::CACHE_CONTROL)?.to_str().ok()?;
    if val.contains("no-store") || val.contains("no-cache") || val.contains("private") {
        return None;
    }
    // Prefer s-maxage over max-age.
    for key in &["s-maxage=", "max-age="] {
        if let Some(pos) = val.find(key) {
            let rest = &val[pos + key.len()..];
            let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = num.parse::<u32>() {
                return Some(n);
            }
        }
    }
    None
}

/// An HTTPS request: an own JustPort domain goes through the access check to
/// the reverse proxy, the rest to [`handle`]. Proxied only on a connection
/// with a JustPort certificate (`long` set), which then gets the entry's idle
/// limit.
async fn handle_https(
    req: Request<hyper::body::Incoming>,
    trust: &SharedTrust,
    portal: &SharedPortal,
    peer: SocketAddr,
    long: Option<Arc<AtomicU64>>,
) -> Response<ProxyBody> {
    if let (Some(portal), Some(long)) = (portal, long) {
        let trusted = trust.load(Ordering::Relaxed);
        let host = bare_host(&effective_host(req.headers(), req.uri(), trusted));
        let client = proxy_client_ip(req.headers(), peer, trusted);
        let req_path = req.uri().path();
        if let Some(location) = portal.proxy_redirect(&host, req_path) {
            return Response::builder()
                .status(301)
                .header(hyper::header::LOCATION, location)
                .body(
                    http_body_util::Empty::new()
                        .map_err(|never| match never {})
                        .boxed(),
                )
                .unwrap();
        }
        if let Some(target) = portal.proxy_target(&host, req_path, client) {
            if req.uri().path().starts_with(PROXY_OWN_PATH) {
                return handle_portal(req, portal.as_ref(), host, trusted, peer, true, Some(peer.ip()))
                    .await
                    .map(|body| body.map_err(|never| match never {}).boxed());
            }
            let header = |name| {
                req.headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned)
            };
            // Lossy: one non-ASCII cookie must not hide the session cookie.
            let cookie = {
                let all: Vec<String> = req
                    .headers()
                    .get_all(hyper::header::COOKIE)
                    .iter()
                    .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
                    .collect();
                (!all.is_empty()).then(|| all.join("; "))
            };
            let request = GateRequest {
                // Access list and throttle: the real peer, never a header.
                client: peer.ip(),
                method: req.method().as_str().to_owned(),
                path: req
                    .uri()
                    .path_and_query()
                    .map_or_else(|| "/".to_owned(), |p| p.as_str().to_owned()),
                cookie,
                authorization: header(hyper::header::AUTHORIZATION),
                accept_language: header(hyper::header::ACCEPT_LANGUAGE),
            };
            let gate = portal.proxy_gate(&host, request).await;
            return match gate {
                Gate::Pass(admit) => {
                    long.store(
                        target.options.idle_timeout.as_secs().max(1),
                        Ordering::Relaxed,
                    );
                    let method = req.method().to_string();
                    let path = req
                        .uri()
                        .path_and_query()
                        .map_or_else(|| "/".to_owned(), |p| p.as_str().to_owned());
                    // Response cache: serve from cache for GET requests.
                    if method == "GET" {
                        if let Some(cached) = portal.proxy_cache_get(&host, &path) {
                            let mut builder = Response::builder().status(cached.status);
                            for (k, v) in &cached.headers {
                                builder = builder.header(k.as_str(), v.as_str());
                            }
                            builder = builder.header("x-justport-cache", "hit");
                            let body: ProxyBody = Full::new(cached.body)
                                .map_err(|never| match never {})
                                .boxed();
                            return builder.body(body).unwrap();
                        }
                    }
                    let t0 = std::time::Instant::now();
                    let is_get = method == "GET";
                    let resp = proxy::forward(req, &host, &target, client, &admit).await;
                    let status = resp.status().as_u16();
                    portal.proxy_access_log(AccessLogEntry {
                        timestamp: std::time::SystemTime::now(),
                        client,
                        host: host.clone(),
                        method,
                        path: path.clone(),
                        status,
                        latency_ms: t0.elapsed().as_millis() as u64,
                        bytes_sent: 0,
                    });
                    // Cache cacheable GET 2xx responses.
                    if is_get && (200..300).contains(&status) {
                        if let Some(ttl) = parse_cache_ttl(resp.headers()) {
                            if ttl > 0 {
                                let (parts, body) = resp.into_parts();
                                match http_body_util::BodyExt::collect(body).await {
                                    Ok(collected) => {
                                        let bytes = collected.to_bytes();
                                        // Only cache bodies up to 1 MiB.
                                        if bytes.len() <= 1_048_576 {
                                            let headers: Vec<(String, String)> = parts
                                                .headers
                                                .iter()
                                                .map(|(k, v)| {
                                                    (k.as_str().to_owned(), v.to_str().unwrap_or("").to_owned())
                                                })
                                                .collect();
                                            portal.proxy_cache_store(
                                                &host,
                                                &path,
                                                CachedProxyResponse {
                                                    status: parts.status.as_u16(),
                                                    headers: headers.clone(),
                                                    body: bytes.clone(),
                                                },
                                            );
                                            let mut builder = Response::builder().status(parts.status);
                                            for (k, v) in &headers {
                                                builder = builder.header(k.as_str(), v.as_str());
                                            }
                                            let body: ProxyBody = Full::new(bytes)
                                                .map_err(|never| match never {})
                                                .boxed();
                                            return builder.body(body).unwrap();
                                        }
                                        let body: ProxyBody = Full::new(bytes)
                                            .map_err(|never| match never {})
                                            .boxed();
                                        return Response::from_parts(parts, body);
                                    }
                                    Err(_) => {
                                        return Response::builder()
                                            .status(502)
                                            .body(
                                                Full::new(Bytes::from_static(b"cache body collect error"))
                                                    .map_err(|never| match never {})
                                                    .boxed(),
                                            )
                                            .unwrap();
                                    }
                                }
                            }
                        }
                    }
                    resp
                }
                Gate::Answer(answer) => portal_response(answer)
                    .map(|body| body.map_err(|never| match never {}).boxed()),
            };
        }
    }
    handle(req, trust, portal, peer, true)
        .await
        .map(|body| body.map_err(|never| match never {}).boxed())
}

/// Client address passed to a proxied target: the peer, or behind a trusted
/// proxy the entry it appended (last of `X-Forwarded-For`).
fn proxy_client_ip(headers: &HeaderMap, peer: SocketAddr, trust_forwarded: bool) -> IpAddr {
    if trust_forwarded
        && let Some(ip) = headers
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .last()
            .and_then(|last| last.trim().parse().ok())
    {
        return ip;
    }
    peer.ip()
}

/// Handle any request: resolve the host it names and hand it to the handler that
/// claims it. A host no handler claims gets a plain `404`.
async fn handle(
    req: Request<hyper::body::Incoming>,
    trust: &SharedTrust,
    portal: &SharedPortal,
    peer: SocketAddr,
    https: bool,
) -> Response<Full<Bytes>> {
    let trusted = trust.load(Ordering::Relaxed);
    if let Some(portal) = portal {
        let host = bare_host(&effective_host(req.headers(), req.uri(), trusted));
        if portal.claims(&host) {
            if !https && portal.proxy_force_https(&host) {
                let path = req.uri().path_and_query().map(|pq| pq.as_str()).unwrap_or("/");
                let location = format!("https://{host}{path}");
                return Response::builder()
                    .status(StatusCode::MOVED_PERMANENTLY)
                    .header(hyper::header::LOCATION, location)
                    .body(Full::new(Bytes::from_static(b"redirecting to HTTPS")))
                    .unwrap_or_else(|_| error_response());
            }
            return handle_portal(req, portal.as_ref(), host, trusted, peer, https, None).await;
        }
    }
    not_found()
}

/// A host no handler claims.
fn not_found() -> Response<Full<Bytes>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Full::new(Bytes::from_static(b"not found")))
        .unwrap_or_else(|_| error_response())
}

/// Hand a request for a claimed host to the portal handler.
async fn handle_portal(
    req: Request<hyper::body::Incoming>,
    portal: &dyn PortalHandler,
    host: String,
    trusted: bool,
    peer: SocketAddr,
    https: bool,
    client: Option<IpAddr>,
) -> Response<Full<Bytes>> {
    let header = |name: &str| {
        req.headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let cookie = header("cookie");
    let accept_language = header("accept-language");
    let origin = header("origin");
    let proxied = client.is_some();
    let forwarded_https = trusted
        && header("x-forwarded-proto").is_some_and(|proto| proto.eq_ignore_ascii_case("https"));
    let client = client.unwrap_or_else(|| forwarded_client_ip(req.headers(), peer, trusted));
    let method = req.method().as_str().to_owned();
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or("").to_owned();
    let body = if req.method() == Method::POST {
        match Limited::new(req.into_body(), MAX_PORTAL_BODY)
            .collect()
            .await
        {
            Ok(collected) => collected.to_bytes(),
            Err(_) => {
                return Response::builder()
                    .status(StatusCode::PAYLOAD_TOO_LARGE)
                    .body(Full::new(Bytes::new()))
                    .unwrap_or_else(|_| error_response());
            }
        }
    } else {
        Bytes::new()
    };
    let answer = portal
        .serve(PortalRequest {
            method,
            path,
            query,
            host,
            cookie,
            accept_language,
            body,
            client,
            https: https || forwarded_https,
            origin,
            proxied,
        })
        .await;
    portal_response(answer)
}

/// A portal's answer as an HTTP response.
fn portal_response(answer: PortalResponse) -> Response<Full<Bytes>> {
    let mut builder = Response::builder()
        .status(StatusCode::from_u16(answer.status).unwrap_or(StatusCode::OK))
        .header(CONTENT_TYPE, answer.content_type);
    for (name, value) in &answer.headers {
        if let Ok(value) = HeaderValue::from_str(value) {
            builder = builder.header(*name, value);
        }
    }
    builder
        .body(Full::new(answer.body))
        .unwrap_or_else(|_| error_response())
}

/// `host` lowercased with any port and trailing dot dropped.
fn bare_host(host: &str) -> String {
    let host = host.trim();
    let host = if let Some(rest) = host.strip_prefix('[') {
        rest.split_once(']').map_or(rest, |(inner, _)| inner)
    } else {
        host.rsplit_once(':')
            .filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()))
            .map_or(host, |(name, _)| name)
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// The client address a request came from: the first `X-Forwarded-For` entry when
/// the reverse proxy in front is trusted (the proxy is the TCP peer, the visitor
/// is in the header), otherwise the TCP peer. An unparsable forwarded value falls
/// back to the peer, so a spoofed header can never erase the real source.
fn forwarded_client_ip(headers: &HeaderMap, peer: SocketAddr, trust_forwarded: bool) -> IpAddr {
    if trust_forwarded {
        if let Some(forwarded) = headers
            .get("x-forwarded-for")
            .and_then(|value| value.to_str().ok())
        {
            if let Some(first) = forwarded.split(',').next() {
                if let Ok(ip) = first.trim().parse::<IpAddr>() {
                    return ip;
                }
            }
        }
    }
    peer.ip()
}

/// Resolve the host a request was aimed at, coping with HTTP/2 and a front proxy:
///
/// * When `trust_forwarded` is set (the listener is behind the operator's own
///   reverse proxy), the first `X-Forwarded-Host` value wins — the proxy puts the
///   visitor's original host there after rewriting `Host` to the upstream name.
/// * Otherwise the `Host` request header (HTTP/1.1), then the URI authority
///   (HTTP/2, where there is no `Host` header and the `:authority` pseudo-header
///   lands in the URI). Empty when nothing names a host.
fn effective_host(headers: &HeaderMap, uri: &Uri, trust_forwarded: bool) -> String {
    if trust_forwarded {
        if let Some(forwarded) = headers
            .get("x-forwarded-host")
            .and_then(|value| value.to_str().ok())
        {
            // A proxy chain may send a comma-separated list; the first is the
            // host the original visitor asked for.
            let first = forwarded.split(',').next().unwrap_or("").trim();
            if !first.is_empty() {
                return first.to_owned();
            }
        }
    }
    if let Some(host) = headers.get(HOST).and_then(|value| value.to_str().ok()) {
        if !host.is_empty() {
            return host.to_owned();
        }
    }
    uri.host().unwrap_or("").to_owned()
}

/// A bare `500` used only if building a normal response somehow fails.
fn error_response() -> Response<Full<Bytes>> {
    Response::builder()
        .status(StatusCode::INTERNAL_SERVER_ERROR)
        .body(Full::new(Bytes::new()))
        .expect("static status response builds")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Claims one host, refuses TLS for it.
    struct OnePort(&'static str);

    impl PortalHandler for OnePort {
        fn claims(&self, host: &str) -> bool {
            host == self.0
        }
        fn serve(
            &self,
            request: PortalRequest,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = PortalResponse> + Send + '_>>
        {
            let body = Bytes::from(format!("{}:{}", self.0, request.path));
            Box::pin(async move {
                PortalResponse {
                    status: 302,
                    content_type: "text/plain",
                    headers: vec![("location", "http://10.0.0.1:8096/".to_owned())],
                    body,
                }
            })
        }
        fn refuse_tls(&self, sni: &str) -> bool {
            sni == self.0
        }
    }

    #[tokio::test]
    async fn chain_dispatches_to_the_claiming_handler() {
        let chain = PortalChain::new(vec![
            Arc::new(OnePort("home.justdns")),
            Arc::new(OnePort("kino.justdns")),
        ]);
        assert!(chain.claims("kino.justdns"));
        assert!(!chain.claims("other.justdns"));
        assert!(chain.refuse_tls("kino.justdns"));
        assert!(!chain.refuse_tls("other.justdns"));
        let answer = chain
            .serve(PortalRequest {
                method: "GET".into(),
                path: "/web".into(),
                query: String::new(),
                host: "kino.justdns".into(),
                cookie: None,
                accept_language: None,
                body: Bytes::new(),
                client: IpAddr::from([127, 0, 0, 1]),
                https: false,
                origin: None,
                proxied: false,
            })
            .await;
        assert_eq!(answer.body, Bytes::from("kino.justdns:/web"));
    }

    #[tokio::test]
    async fn https_refuses_a_justport_name_before_the_certificate() {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};

        let cert = rcgen::generate_simple_self_signed(vec![
            "home.justdns".to_owned(),
            "kino.justdns".to_owned(),
        ])
        .unwrap();
        let der = CertificateDer::from(cert.cert.der().to_vec());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()));
        let server =
            crate::cert_store::build_config(vec![der.clone()], key, &[b"http/1.1"]).unwrap();
        let tls: SharedTls = Arc::new(ArcSwap::from_pointee(server));
        let trust: SharedTrust = Arc::new(AtomicBool::new(false));
        let portal: SharedPortal = Some(Arc::new(OnePort("kino.justdns")));
        let addr = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        tokio::spawn(serve_https(addr, tls, trust, portal));
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;

        let mut roots = rustls::RootCertStore::empty();
        roots.add(der).unwrap();
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let client = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let connector = tokio_rustls::TlsConnector::from(Arc::new(client));
        let connect = |name: &'static str| {
            let connector = connector.clone();
            async move {
                let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
                connector
                    .connect(ServerName::try_from(name).unwrap(), tcp)
                    .await
            }
        };
        assert!(
            connect("kino.justdns").await.is_err(),
            "JustPort name refused"
        );
        assert!(
            connect("home.justdns").await.is_ok(),
            "other names handshake"
        );
    }

    struct ProxyPort {
        tls: Arc<ServerConfig>,
        port: u16,
        admit: Admit,
    }

    impl PortalHandler for ProxyPort {
        fn claims(&self, _host: &str) -> bool {
            false
        }
        fn serve(
            &self,
            _request: PortalRequest,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = PortalResponse> + Send + '_>>
        {
            Box::pin(async {
                PortalResponse {
                    status: 404,
                    content_type: "text/plain",
                    headers: Vec::new(),
                    body: Bytes::new(),
                }
            })
        }
        fn tls_config(&self, sni: &str) -> Option<Arc<ServerConfig>> {
            (sni == "kino.justdns").then(|| self.tls.clone())
        }
        fn proxy_target(&self, host: &str, _path: &str, _client: IpAddr) -> Option<ProxyTarget> {
            (host == "kino.justdns").then(|| ProxyTarget {
                https: false,
                host: "127.0.0.1".into(),
                port: self.port,
                path: String::new(),
                addrs: Vec::new(),
                options: crate::proxy::ProxyOptions::default(),
            })
        }
        fn proxy_gate(
            &self,
            _host: &str,
            _request: GateRequest,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Gate> + Send + '_>> {
            let admit = self.admit.clone();
            Box::pin(std::future::ready(Gate::Pass(admit)))
        }
    }

    /// HTTPS → Proxy → HTTP-Ziel, mit und ohne Anmeldung, HTTP/1.1 und HTTP/2.
    #[tokio::test]
    async fn https_proxy_reaches_target_with_and_without_login() {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};

        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = target.local_addr().unwrap().port();
        let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = target.accept().await.unwrap();
                let log = log.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |req: Request<hyper::body::Incoming>| {
                        let log = log.clone();
                        async move {
                            let auth = req.headers().get("authorization").is_some();
                            let cookie = req
                                .headers()
                                .get("cookie")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("")
                                .to_owned();
                            log.lock()
                                .unwrap()
                                .push(format!("{} auth={auth} cookie={cookie}", req.uri()));
                            Ok::<_, Infallible>(Response::new(Full::new(Bytes::from("ziel ok"))))
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });

        let cert = rcgen::generate_simple_self_signed(vec!["kino.justdns".to_owned()]).unwrap();
        let der = CertificateDer::from(cert.cert.der().to_vec());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()));
        let own = crate::cert_store::build_config(
            vec![der.clone()],
            key.clone_key(),
            &[b"h2", b"http/1.1"],
        )
        .unwrap();
        let fallback =
            crate::cert_store::build_config(vec![der.clone()], key, &[b"http/1.1"]).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(der).unwrap();

        for (label, admit) in [
            ("ohne Anmeldung", Admit::default()),
            (
                "Basic",
                Admit {
                    strip_cookie: None,
                    strip_authorization: true,
                },
            ),
            (
                "JustDNS-Login",
                Admit {
                    strip_cookie: Some("jdport".to_owned()),
                    strip_authorization: false,
                },
            ),
        ] {
            let tls: SharedTls = Arc::new(ArcSwap::from_pointee(fallback.clone()));
            let trust: SharedTrust = Arc::new(AtomicBool::new(false));
            let portal: SharedPortal = Some(Arc::new(ProxyPort {
                tls: Arc::new(own.clone()),
                port,
                admit,
            }));
            let addr = std::net::TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap();
            tokio::spawn(serve_https(addr, tls, trust, portal));
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;

            for alpn in [b"http/1.1".to_vec(), b"h2".to_vec()] {
                #[allow(deprecated)]
                let provider = Arc::new(rustls::crypto::ring::default_provider());
                let mut client = rustls::ClientConfig::builder_with_provider(provider)
                    .with_safe_default_protocol_versions()
                    .unwrap()
                    .with_root_certificates(roots.clone())
                    .with_no_client_auth();
                client.alpn_protocols = vec![alpn.clone()];
                let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
                let stream = tokio_rustls::TlsConnector::from(Arc::new(client))
                    .connect(ServerName::try_from("kino.justdns").unwrap(), tcp)
                    .await
                    .unwrap();
                let request = || {
                    Request::builder()
                        .uri("https://kino.justdns/seite")
                        .header("host", "kino.justdns")
                        .header("authorization", "Basic dXNlcjpwdw==")
                        .header("cookie", "jdport=abc; app=1")
                        .body(Full::new(Bytes::new()))
                        .unwrap()
                };
                let response = if alpn == b"h2" {
                    let (mut sender, conn) = hyper::client::conn::http2::Builder::new(
                        hyper_util::rt::TokioExecutor::new(),
                    )
                    .handshake(TokioIo::new(stream))
                    .await
                    .unwrap();
                    tokio::spawn(conn);
                    sender.send_request(request()).await.unwrap()
                } else {
                    let (mut sender, conn) =
                        hyper::client::conn::http1::handshake(TokioIo::new(stream))
                            .await
                            .unwrap();
                    tokio::spawn(conn);
                    sender.send_request(request()).await.unwrap()
                };
                let status = response.status();
                let body = response.into_body().collect().await.unwrap().to_bytes();
                assert_eq!(
                    status,
                    StatusCode::OK,
                    "{label} {}: {}",
                    String::from_utf8_lossy(&alpn),
                    String::from_utf8_lossy(&body)
                );
                assert_eq!(body, Bytes::from("ziel ok"));
            }
        }
        let seen = seen.lock().unwrap();
        assert!(
            seen.iter()
                .any(|l| l.contains("auth=false cookie=jdport=abc; app=1")),
            "{seen:?}"
        );
        assert!(seen.iter().any(|l| l.contains("auth=true")), "{seen:?}");
        assert!(
            seen.iter().any(|l| l.ends_with("auth=true cookie=app=1")),
            "{seen:?}"
        );
    }

    #[test]
    fn bare_host_drops_port_case_and_dot() {
        use super::bare_host;
        assert_eq!(bare_host("Home.LAN:8080"), "home.lan");
        assert_eq!(bare_host("home.lan."), "home.lan");
        assert_eq!(bare_host("[::1]:443"), "::1");
        assert_eq!(bare_host("192.168.1.5"), "192.168.1.5");
        assert_eq!(bare_host(""), "");
    }

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(
                hyper::header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    #[test]
    fn host_comes_from_the_host_header_on_http1() {
        let h = headers(&[("host", "justdns.justfuture.at")]);
        let uri: Uri = "/portal?d=x".parse().unwrap();
        assert_eq!(effective_host(&h, &uri, false), "justdns.justfuture.at");
    }

    #[test]
    fn host_comes_from_the_authority_on_http2() {
        // An HTTP/2 request carries no Host header; the authority is in the URI.
        let h = HeaderMap::new();
        let uri: Uri = "https://justdns.justfuture.at/portal?d=x"
            .parse()
            .unwrap();
        assert_eq!(effective_host(&h, &uri, false), "justdns.justfuture.at");
    }

    #[test]
    fn forwarded_host_is_used_only_when_trusted() {
        // Behind the proxy the real host is in X-Forwarded-Host; Host is the upstream.
        let h = headers(&[
            ("host", "justdns.internal:8080"),
            ("x-forwarded-host", "blocked.justfuture.at"),
        ]);
        let uri: Uri = "/portal?d=x".parse().unwrap();
        assert_eq!(effective_host(&h, &uri, true), "blocked.justfuture.at");
        // Without trust, the forwarded header is ignored (a client could spoof it).
        assert_eq!(effective_host(&h, &uri, false), "justdns.internal:8080");
    }

    #[test]
    fn forwarded_host_takes_the_first_of_a_list() {
        let h = headers(&[("x-forwarded-host", "blocked.justfuture.at, proxy.internal")]);
        let uri: Uri = "/bp".parse().unwrap();
        assert_eq!(effective_host(&h, &uri, true), "blocked.justfuture.at");
    }

}
