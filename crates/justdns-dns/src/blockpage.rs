// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The custom block page web server.
//!
//! When the block page is on, a blocked name resolves to this server's IP (see
//! the pipeline's block-page branch) so the browser connects here instead of to
//! a dead address. The server then does one of two things, depending on how it
//! is configured:
//!
//! * **Local mode** (no landing URL): every request — any host, any path — is
//!   answered in place with the self-contained explanation page, on plain HTTP
//!   (port 80) and on HTTPS (port 443). Over HTTPS the browser asked for the
//!   blocked domain, so the served certificate cannot match and a warning is
//!   shown first; that is unavoidable without a man-in-the-middle CA.
//!
//! * **Hosted mode** (a landing URL like `https://justdns.justfuture.at/blockpage`
//!   is set): a request that actually reached a *blocked* domain is answered with
//!   a `302` to the landing URL, carrying the blocked host as `?d=`. A request
//!   whose `Host` is the landing host itself is served the rendered page directly.
//!   Because the operator runs JustDNS on that hostname (via a DNS rewrite) and
//!   selects a certificate that is valid for it, the landing page loads over
//!   HTTPS with **no warning** and can name the domain the visitor tried to reach.
//!
//! * **Behind a reverse proxy** (hosted mode with `trust_forwarded` on): the same
//!   `302`-then-serve flow, but the operator's own proxy (nginx, Caddy, Nginx
//!   Proxy Manager, …) terminates TLS for the landing hostname and forwards here
//!   over plain HTTP. The proxy rewrites `Host`, so the landing-host match reads
//!   the visitor's original host from `X-Forwarded-Host`. JustDNS manages no
//!   certificate of its own in this mode — the proxy presents the valid one — so
//!   the setup needs only the landing URL and this node's address.
//!
//! The `Host` is also read from the HTTP/2 `:authority` pseudo-header, not just a
//! `Host` request header, so the landing-host match works whether a browser speaks
//! HTTP/1.1 or HTTP/2 (an HTTP/2 client sends no `Host` header at all).
//!
//! The served certificate and the page content are held behind [`ArcSwap`]s so
//! the binary's supervisor can swap them live when the settings or the selected
//! certificate change, without rebinding the listeners.

use std::convert::Infallible;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use arc_swap::ArcSwap;
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{CONTENT_TYPE, HOST, HeaderMap, HeaderValue, LOCATION};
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

/// The most a `POST /request-access` body may be, in bytes. The form carries only
/// a domain and a short reason, so anything larger is refused unread.
const MAX_REQUEST_BODY: usize = 4096;

/// A sink the block page calls when a visitor asks to have a blocked domain
/// released. The binary implements it: it works out which device/group the client
/// is, confirms the domain really is blocked for that client, looks up *why*, and
/// records the request for the dashboard queue.
///
/// Returns whether a request was actually recorded — `false` when the domain is
/// not blocked for that client (so the page can say so instead of claiming
/// success). It must not block for long; recording is a quick file write.
pub trait AccessRequestSink: Send + Sync {
    /// Record an "unblock this" ask for `domain` from `client`, with an optional
    /// reason. Returns `true` if a request was recorded.
    fn request_access(&self, client: IpAddr, domain: &str, reason: Option<&str>) -> bool;
}

/// The access-request sink shared with the serving tasks, if one is wired. `None`
/// leaves the block page read-only (the request button reports it is unavailable).
pub type SharedSink = Option<Arc<dyn AccessRequestSink>>;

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
/// page, so a claimed host never sees the block page.
pub trait PortalHandler: Send + Sync {
    /// Whether `host` (lowercased, no port) is served by this handler.
    fn claims(&self, host: &str) -> bool;
    /// Answer one request for a claimed host.
    fn serve(
        &self,
        request: PortalRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = PortalResponse> + Send + '_>>;
    /// Whether the shared HTTP listener is up (it also serves the block page).
    fn set_listening(&self, _up: bool) {}
    /// Whether a TLS handshake for `sni` is dropped before any certificate is
    /// sent, so a browser's HTTPS-first try falls back to HTTP (JustPort).
    fn refuse_tls(&self, _sni: &str) -> bool {
        false
    }
    /// Own TLS config for `sni`, served instead of the block-page certificate.
    fn tls_config(&self, _sni: &str) -> Option<Arc<ServerConfig>> {
        None
    }
    /// Reverse-proxy target for an HTTPS request to `host` (JustPort own domain).
    fn proxy_target(&self, _host: &str) -> Option<ProxyTarget> {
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

    fn proxy_target(&self, host: &str) -> Option<ProxyTarget> {
        self.claimant(host)
            .and_then(|handler| handler.proxy_target(host))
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

/// The operator-set text and routing for the block page.
#[derive(Clone, Debug)]
pub struct BlockContent {
    /// The heading.
    pub title: String,
    /// The explanatory line under the heading.
    pub message: String,
    /// Where the block page is hosted, when it lives at a real hostname.
    ///
    /// `Some` turns on *hosted mode*: a blocked domain that reached the server is
    /// redirected (`302`) to [`Landing::url`] with the blocked host appended as
    /// `?d=`, while a request to the landing host itself is served the rendered
    /// page. `None` is *local mode* — every request renders the page in place.
    pub landing: Option<Landing>,
    /// Trust the `X-Forwarded-Host` header to carry the host the visitor actually
    /// asked for. Set only when the block page sits **behind the operator's own
    /// reverse proxy** (which terminates TLS and forwards here over HTTP): the
    /// proxy rewrites `Host` to the upstream name, so the landing-host match has to
    /// read the original host from `X-Forwarded-Host` instead. Off by default, so a
    /// client can never spoof the header to steer the redirect when no proxy is in
    /// front.
    pub trust_forwarded: bool,
}

/// A parsed landing target: the full redirect URL plus the host that identifies
/// "this request is the landing page itself" rather than a blocked domain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landing {
    /// The full URL browsers are redirected to, verbatim as configured, e.g.
    /// `https://justdns.justfuture.at/blockpage`.
    pub url: String,
    /// The lowercased host that serves the page (`justdns.justfuture.at`), with
    /// any port dropped — used to recognise requests to the landing page.
    pub host: String,
}

impl Landing {
    /// Parse a configured landing URL into the redirect target and its serving
    /// host. Returns `None` for an empty string. Accepts a URL with or without a
    /// scheme and tolerates a path, query or fragment; the host is lowercased and
    /// any userinfo or port is dropped for matching, while [`url`](Self::url)
    /// keeps the operator's text exactly so the redirect lands where they wrote.
    pub fn parse(raw: &str) -> Option<Self> {
        let url = raw.trim();
        if url.is_empty() {
            return None;
        }
        let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
        let authority_end = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host)
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host)
            .to_ascii_lowercase();
        if host.is_empty() {
            return None;
        }
        Some(Self {
            url: url.to_owned(),
            host,
        })
    }
}

/// A live, swappable block-page text, shared with the serving tasks.
pub type SharedContent = Arc<ArcSwap<BlockContent>>;
/// A live, swappable HTTPS server config, shared with the HTTPS serving task.
pub type SharedTls = Arc<ArcSwap<ServerConfig>>;

/// Serve the block page over plain HTTP on `addr`. Returns only on a fatal
/// listener error (a dropped connection is routine and ignored).
pub async fn serve_http(
    addr: SocketAddr,
    content: SharedContent,
    sink: SharedSink,
    portal: SharedPortal,
) -> io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    let builder = Arc::new(net::http_builder());
    let limit = net::connection_limit();
    loop {
        let (stream, peer, permit) = net::accept(&listener, &limit).await;
        let content = content.clone();
        let sink = sink.clone();
        let portal = portal.clone();
        let builder = builder.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let stream = IdleTimeout::new(stream, net::IDLE_TIMEOUT);
            let service = service_fn(move |req| {
                let content = content.clone();
                let sink = sink.clone();
                let portal = portal.clone();
                async move {
                    Ok::<_, Infallible>(handle(req, &content, &sink, &portal, peer, false).await)
                }
            });
            if let Err(error) = builder
                .serve_connection(TokioIo::new(stream), service)
                .await
            {
                debug!(%peer, %error, "block-page HTTP connection ended");
            }
        });
    }
}

/// Serve the block page over HTTPS on `addr`, reading the TLS config per
/// connection so a certificate change takes effect without rebinding.
pub async fn serve_https(
    addr: SocketAddr,
    content: SharedContent,
    tls: SharedTls,
    sink: SharedSink,
    portal: SharedPortal,
) -> io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    let builder = Arc::new(net::http_builder());
    let limit = net::connection_limit();
    loop {
        let (stream, peer, permit) = net::accept(&listener, &limit).await;
        let config = tls.load_full();
        let content = content.clone();
        let sink = sink.clone();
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
                    debug!(%peer, "block-page TLS refused for a JustPort name");
                    return;
                }
                // A client aborting at the certificate warning is routine.
                Ok(Err(error)) => {
                    debug!(%peer, %error, "block-page TLS handshake failed");
                    return;
                }
                Err(_) => {
                    debug!(%peer, "block-page TLS handshake timed out");
                    return;
                }
            };
            let service = service_fn(move |req| {
                let content = content.clone();
                let sink = sink.clone();
                let portal = portal.clone();
                let long = own.then(|| long.clone());
                async move {
                    Ok::<_, Infallible>(
                        handle_https(req, &content, &sink, &portal, peer, long).await,
                    )
                }
            });
            if let Err(error) = builder
                .serve_connection_with_upgrades(TokioIo::new(stream), service)
                .await
            {
                debug!(%peer, %error, "block-page HTTPS connection ended");
            }
        });
    }
}

/// An HTTPS request: an own JustPort domain goes through the access check to
/// the reverse proxy, the rest to [`handle`]. Proxied only on a connection
/// with a JustPort certificate (`long` set), which then gets the entry's idle
/// limit.
async fn handle_https(
    req: Request<hyper::body::Incoming>,
    content: &SharedContent,
    sink: &SharedSink,
    portal: &SharedPortal,
    peer: SocketAddr,
    long: Option<Arc<AtomicU64>>,
) -> Response<ProxyBody> {
    if let (Some(portal), Some(long)) = (portal, long) {
        let current = content.load();
        let host = bare_host(&effective_host(
            req.headers(),
            req.uri(),
            current.trust_forwarded,
        ));
        if let Some(target) = portal.proxy_target(&host) {
            let client = proxy_client_ip(req.headers(), peer, current.trust_forwarded);
            if req.uri().path().starts_with(PROXY_OWN_PATH) {
                return handle_portal(req, portal.as_ref(), host, &current, peer, true, Some(peer.ip()))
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
                    proxy::forward(req, &host, &target, client, &admit).await
                }
                Gate::Answer(answer) => portal_response(answer)
                    .map(|body| body.map_err(|never| match never {}).boxed()),
            };
        }
    }
    handle(req, content, sink, portal, peer, true)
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

/// Handle any request. A `POST /request-access` is the visitor asking to have a
/// blocked domain released (routed to the access sink); every other request
/// resolves the host it was sent to and the query string and dispatches through
/// [`build_response`]. The page chrome is rendered in the visitor's language
/// (German by default, English when the browser prefers it); the operator's
/// own heading and message are shown as written either way.
async fn handle(
    req: Request<hyper::body::Incoming>,
    content: &SharedContent,
    sink: &SharedSink,
    portal: &SharedPortal,
    peer: SocketAddr,
    https: bool,
) -> Response<Full<Bytes>> {
    let content = content.load();
    if let Some(portal) = portal {
        let host = bare_host(&effective_host(
            req.headers(),
            req.uri(),
            content.trust_forwarded,
        ));
        if portal.claims(&host) {
            return handle_portal(req, portal.as_ref(), host, &content, peer, https, None).await;
        }
    }
    if req.method() == Method::POST && req.uri().path() == "/request-access" {
        return handle_request_access(req, &content, sink, peer).await;
    }
    let host = effective_host(req.headers(), req.uri(), content.trust_forwarded);
    let query = req.uri().query().unwrap_or("").to_owned();
    let labels = page_lang(req.headers());
    build_response(&host, &query, &content, labels)
}

/// Hand a request for a claimed host to the portal handler.
async fn handle_portal(
    req: Request<hyper::body::Incoming>,
    portal: &dyn PortalHandler,
    host: String,
    content: &BlockContent,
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
    let forwarded_https = content.trust_forwarded
        && header("x-forwarded-proto").is_some_and(|proto| proto.eq_ignore_ascii_case("https"));
    let client =
        client.unwrap_or_else(|| forwarded_client_ip(req.headers(), peer, content.trust_forwarded));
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

/// Handle `POST /request-access`: read the small form body, work out the client
/// address (the forwarded one behind a trusted proxy, else the TCP peer), and ask
/// the sink to record the request. Replies with a tiny JSON object the page's
/// inline script reads: `{"ok":true}` when a request was recorded, `{"ok":false}`
/// when the domain is not actually blocked for this client or no sink is wired.
async fn handle_request_access(
    req: Request<hyper::body::Incoming>,
    content: &BlockContent,
    sink: &SharedSink,
    peer: SocketAddr,
) -> Response<Full<Bytes>> {
    let Some(sink) = sink else {
        // No sink wired (the block page is serving read-only); report unavailable.
        return json_ok(false);
    };
    let client = forwarded_client_ip(req.headers(), peer, content.trust_forwarded);
    let body = match Limited::new(req.into_body(), MAX_REQUEST_BODY)
        .collect()
        .await
    {
        Ok(collected) => collected.to_bytes(),
        // Too large or a dropped body: nothing to record.
        Err(_) => return json_ok(false),
    };
    let (domain, reason) = parse_access_form(&body);
    if domain.is_empty() {
        return json_ok(false);
    }
    let created = sink.request_access(client, &domain, reason.as_deref());
    json_ok(created)
}

/// The client address a request came from: the first `X-Forwarded-For` entry when
/// the block page trusts its reverse proxy (the proxy is the TCP peer, the visitor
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

/// Pull `domain` and the optional `reason` out of an `application/x-www-form-
/// urlencoded` body. Unknown fields are ignored; the domain is required by the
/// caller. Values are form-decoded (`+` → space, then `%XX`).
fn parse_access_form(body: &[u8]) -> (String, Option<String>) {
    let text = String::from_utf8_lossy(body);
    let mut domain = String::new();
    let mut reason: Option<String> = None;
    for pair in text.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        match key {
            "domain" => domain = form_decode(value),
            "reason" => {
                let decoded = form_decode(value);
                if !decoded.trim().is_empty() {
                    reason = Some(decoded);
                }
            }
            _ => {}
        }
    }
    (domain, reason)
}

/// Decode one `application/x-www-form-urlencoded` value: `+` becomes a space, then
/// `%XX` escapes are decoded.
fn form_decode(value: &str) -> String {
    percent_decode(&value.replace('+', " "))
}

/// A tiny JSON reply for the request-access endpoint, carrying only `ok`.
fn json_ok(ok: bool) -> Response<Full<Bytes>> {
    let body = if ok {
        "{\"ok\":true}"
    } else {
        "{\"ok\":false}"
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/json; charset=utf-8")
        .header("cache-control", "no-store")
        .body(Full::new(Bytes::from(body)))
        .unwrap_or_else(|_| error_response())
}

/// Resolve the host a request was aimed at, coping with HTTP/2 and a front proxy:
///
/// * When `trust_forwarded` is set (the block page is behind the operator's own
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

/// Decide what a request to `host` (with query string `query`) is answered with:
///
/// * Hosted mode, request **to the landing host** → render the page (`200`),
///   naming the blocked domain taken from `?d=` when present.
/// * Hosted mode, request **to any other host** (a blocked domain that was
///   pointed here) → `302` to the landing URL with the blocked host as `?d=`.
/// * Local mode (no landing) → render the page in place (`451`).
fn build_response(
    host: &str,
    query: &str,
    content: &BlockContent,
    labels: &PageLabels,
) -> Response<Full<Bytes>> {
    if let Some(landing) = &content.landing {
        if same_host(host, &landing.host) {
            // This IS the landing page, served on its own valid-certificate host.
            let domain = domain_from_query(query);
            return page_response(&domain, content, StatusCode::OK, labels);
        }
        // A blocked domain reached us: send the browser on to the landing page,
        // carrying the domain it tried to reach so the page can name it.
        let location = redirect_location(&landing.url, host);
        if let Ok(value) = HeaderValue::from_str(&location) {
            return Response::builder()
                .status(StatusCode::FOUND)
                .header(LOCATION, value)
                .header("cache-control", "no-store")
                .body(Full::new(Bytes::new()))
                .unwrap_or_else(|_| error_response());
        }
        // An un-encodable location is not expected; fall back to the local page.
    }
    page_response(
        host,
        content,
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
        labels,
    )
}

/// Render the page for `domain` with the given status and the no-store headers.
fn page_response(
    domain: &str,
    content: &BlockContent,
    status: StatusCode,
    labels: &PageLabels,
) -> Response<Full<Bytes>> {
    let html = render_page(domain, &content.title, &content.message, labels);
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/html; charset=utf-8")
        .header("cache-control", "no-store")
        .body(Full::new(Bytes::from(html)))
        .unwrap_or_else(|_| error_response())
}

/// A bare `500` used only if building a normal response somehow fails.
fn error_response() -> Response<Full<Bytes>> {
    Response::builder()
        .status(StatusCode::INTERNAL_SERVER_ERROR)
        .body(Full::new(Bytes::new()))
        .expect("static status response builds")
}

/// Whether a request `Host` header names the landing host, ignoring any port and
/// ASCII case. `landing_host` is already lowercased and port-free.
fn same_host(host_header: &str, landing_host: &str) -> bool {
    let host = host_header
        .rsplit_once(':')
        .map_or(host_header, |(host, _)| host);
    host.eq_ignore_ascii_case(landing_host)
}

/// Append the blocked host to the landing URL as `?d=` (or `&d=` if the URL
/// already carries a query), percent-encoding it so the `Location` is always a
/// valid header value.
fn redirect_location(landing_url: &str, blocked_host: &str) -> String {
    let separator = if landing_url.contains('?') { '&' } else { '?' };
    format!("{landing_url}{separator}d={}", percent_encode(blocked_host))
}

/// Pull the `d` query parameter (the blocked domain) out of a query string and
/// percent-decode it for display. Empty when absent.
fn domain_from_query(query: &str) -> String {
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("d="))
        .map(percent_decode)
        .unwrap_or_default()
}

/// Percent-encode everything outside the URL unreserved set, so a host can be
/// placed safely in a query string. Hostnames are unreserved already, so this is
/// usually a no-op; it only guards against an unusual blocked name.
fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Reverse [`percent_encode`]: decode `%XX` escapes, leaving everything else as
/// is. Invalid escapes are passed through verbatim.
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The fixed chrome of the block page, per language. The heading and the
/// explanatory line are the operator's own text (`BlockContent`) and are shown
/// as written regardless of language; these labels are everything else a
/// visitor sees, so the page is always fully German or fully English.
struct PageLabels {
    /// The button that opens the request panel.
    open: &'static str,
    /// The label over the reason textarea.
    reason: &'static str,
    /// The textarea's placeholder.
    reason_hint: &'static str,
    /// The button that submits the ask.
    send: &'static str,
    /// The confirmation after a recorded ask.
    sent: &'static str,
    /// The error when the domain is not blocked or no sink is wired.
    not_blocked: &'static str,
    /// The error when delivery failed.
    send_failed: &'static str,
    /// The word before the product name in the footer.
    brand: &'static str,
}

/// German page chrome — the default, matching the operator's usual audience.
static DE: PageLabels = PageLabels {
    open: "Seite freigeben lassen",
    reason: "Begr\u{00fc}ndung (optional)",
    reason_hint: "Warum brauchst du diese Seite?",
    send: "Anfrage senden",
    sent: "Anfrage gesendet \u{2014} der Administrator entscheidet.",
    not_blocked: "Nicht geblockt oder nicht sendbar.",
    send_failed: "Konnte nicht gesendet werden.",
    brand: "gesch\u{fc}tzt durch",
};

/// English page chrome, for a browser that prefers English.
static EN: PageLabels = PageLabels {
    open: "Ask to unblock this page",
    reason: "Reason (optional)",
    reason_hint: "Why do you need this site?",
    send: "Send request",
    sent: "Request sent \u{2014} the administrator decides.",
    not_blocked: "Not blocked, or requests are unavailable.",
    send_failed: "The request could not be sent.",
    brand: "protected by",
};

/// The visitor's page language: German unless the browser's language list names
/// English first. Only the primary subtag is considered, so `de-AT`, `de-DE`
/// and `de` all pick German and `en-US` picks English; anything else keeps the
/// German default.
fn page_lang(headers: &HeaderMap) -> &'static PageLabels {
    let Some(accept) = headers
        .get("accept-language")
        .and_then(|value| value.to_str().ok())
    else {
        return &DE;
    };
    for part in accept.split(',') {
        let tag = part
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if tag.starts_with("de") {
            return &DE;
        }
        if tag.starts_with("en") {
            return &EN;
        }
    }
    &DE
}

/// Render the self-contained block page. All dynamic values are HTML-escaped so
/// a crafted host or a configured title/message can never inject markup.
fn render_page(host: &str, title: &str, message: &str, labels: &PageLabels) -> String {
    let title = escape(title);
    let message = escape(message);
    let host = escape(host);
    let host_block = if host.is_empty() {
        String::new()
    } else {
        format!("<p class=\"host\">{host}</p>")
    };
    // The "ask to unblock" affordance only makes sense when a specific domain is
    // named; without one there is nothing to request. The domain rides in a
    // data-attribute (already HTML-escaped) and the inline script posts it back.
    let request_block = if host.is_empty() {
        String::new()
    } else {
        format!(
            "<div class=\"rq\" id=\"rq\" data-domain=\"{host}\">\
<button type=\"button\" class=\"rqbtn\" id=\"rqOpen\">{open}</button>\
<div class=\"rqpanel\" id=\"rqPanel\" hidden>\
<label class=\"rqlbl\" for=\"rqReason\">{reason}</label>\
<textarea id=\"rqReason\" class=\"rqta\" rows=\"3\" maxlength=\"280\" \
placeholder=\"{hint}\"></textarea>\
<button type=\"button\" class=\"rqbtn rqsend\" id=\"rqSend\">{send}</button>\
<p class=\"rqmsg\" id=\"rqMsg\"></p></div>\
<p class=\"rqdone\" id=\"rqDone\" hidden>{sent}</p>\
</div>",
            open = labels.open,
            reason = labels.reason,
            hint = labels.reason_hint,
            send = labels.send,
            sent = labels.sent,
        )
    };
    let script = if host.is_empty() {
        String::new()
    } else {
        "<script>(function(){var r=document.getElementById('rq');if(!r)return;\
var o=document.getElementById('rqOpen'),p=document.getElementById('rqPanel'),\
s=document.getElementById('rqSend'),t=document.getElementById('rqReason'),\
m=document.getElementById('rqMsg'),dn=document.getElementById('rqDone'),d=r.dataset.domain;\
o.addEventListener('click',function(){p.hidden=false;o.hidden=true;t.focus();});\
s.addEventListener('click',function(){s.disabled=true;m.textContent='';\
var b='domain='+encodeURIComponent(d)+'&reason='+encodeURIComponent(t.value||'');\
fetch('/request-access',{method:'POST',headers:{'Content-Type':'application/x-www-form-urlencoded'},body:b})\
.then(function(x){return x.json().catch(function(){return{ok:false};});})\
.then(function(j){if(j&&j.ok){p.hidden=true;dn.hidden=false;}else{s.disabled=false;\
m.textContent='{NOT_BLOCKED}';}})\
.catch(function(){s.disabled=false;m.textContent='{SEND_FAILED}';});});})();</script>"
            .replace("{NOT_BLOCKED}", labels.not_blocked)
            .replace("{SEND_FAILED}", labels.send_failed)
    };
    format!(
        "<!doctype html>\n<html lang=\"{lang_attr}\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{title}</title>\
<style>:root{{color-scheme:dark}}\
*{{box-sizing:border-box}}\
body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;\
padding:28px;font:16px/1.6 system-ui,-apple-system,Segoe UI,Roboto,sans-serif;\
background:#0f1115;color:#e7ece9}}\
main{{max-width:33rem;text-align:center}}\
.dot{{width:13px;height:13px;border-radius:50%;background:#e0564f;display:inline-block;\
position:relative;margin-bottom:22px}}\
.dot::after{{content:\"\";position:absolute;inset:-7px;border-radius:50%;\
border:2px solid #e0564f;opacity:.5;animation:pq 2.4s ease-out infinite}}\
@keyframes pq{{0%{{transform:scale(.6);opacity:.6}}100%{{transform:scale(1.5);opacity:0}}}}\
@media(prefers-reduced-motion:reduce){{.dot::after{{animation:none;opacity:.35}}}}\
h1{{font-size:1.65rem;font-weight:600;margin:0 0 .55rem;letter-spacing:-.015em}}\
p{{margin:0;color:#aab2ad}}\
.host{{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:.92rem;\
color:#e7ece9;background:rgba(255,255,255,.06);border:1px solid rgba(255,255,255,.08);\
border-radius:9px;padding:9px 13px;display:inline-block;margin-top:20px;word-break:break-all}}\
.rq{{margin-top:26px}}\
.rqbtn{{appearance:none;border:1px solid rgba(255,255,255,.14);background:rgba(255,255,255,.04);\
color:#e7ece9;font:inherit;font-size:.9rem;padding:10px 18px;border-radius:9px;cursor:pointer;\
transition:background .15s,border-color .15s}}\
.rqbtn:hover{{background:rgba(255,255,255,.09);border-color:rgba(255,255,255,.22)}}\
.rqbtn:focus-visible{{outline:2px solid #37a97e;outline-offset:2px}}\
.rqpanel{{margin-top:16px;text-align:left;display:inline-block;max-width:24rem;width:100%}}\
.rqlbl{{display:block;font-size:.82rem;color:#aab2ad;margin-bottom:6px}}\
.rqta{{width:100%;box-sizing:border-box;resize:vertical;font:inherit;font-size:.9rem;\
color:#e7ece9;background:rgba(255,255,255,.05);border:1px solid rgba(255,255,255,.12);\
border-radius:9px;padding:9px 11px}}\
.rqta:focus-visible{{outline:2px solid #37a97e;outline-offset:1px}}\
.rqsend{{margin-top:11px;background:#37a97e;border-color:#37a97e;color:#07130d;font-weight:600}}\
.rqsend:hover{{background:#43c492;border-color:#43c492}}\
.rqsend:disabled{{opacity:.55;cursor:default}}\
.rqmsg{{margin-top:9px;font-size:.82rem;color:#e0a44f;min-height:1em}}\
.rqdone{{margin-top:18px;font-size:.92rem;color:#37a97e}}\
.brand{{margin-top:30px;font-size:.72rem;color:#6c756f;text-transform:uppercase;\
letter-spacing:.14em}}\
.brand b{{color:#37a97e;font-weight:700}}</style></head>\
<body><main><span class=\"dot\"></span><h1>{title}</h1><p>{message}</p>{host_block}\
{request_block}\
<p class=\"brand\">{brand} <b>JustDNS</b></p></main>{script}</body></html>",
        lang_attr = if std::ptr::eq(labels, &EN) {
            "en"
        } else {
            "de"
        },
        title = title,
        message = message,
        host_block = host_block,
        request_block = request_block,
        brand = labels.brand,
    )
}

/// Minimal HTML-escape for text placed into the page.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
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
        let content: SharedContent = Arc::new(ArcSwap::from_pointee(content(None)));
        let portal: SharedPortal = Some(Arc::new(OnePort("kino.justdns")));
        let addr = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        tokio::spawn(serve_https(addr, content, tls, None, portal));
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
        fn proxy_target(&self, host: &str) -> Option<ProxyTarget> {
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
            let content: SharedContent = Arc::new(ArcSwap::from_pointee(content(None)));
            let portal: SharedPortal = Some(Arc::new(ProxyPort {
                tls: Arc::new(own.clone()),
                port,
                admit,
            }));
            let addr = std::net::TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap();
            tokio::spawn(serve_https(addr, content, tls, None, portal));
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

    use super::*;

    fn content(landing: Option<Landing>) -> BlockContent {
        BlockContent {
            title: "Gesperrt".into(),
            message: "Blockiert.".into(),
            landing,
            trust_forwarded: false,
        }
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
    fn renders_host_and_text() {
        let page = render_page("ads.example.com", "Gesperrt", "Blockiert.", &DE);
        assert!(page.contains("<h1>Gesperrt</h1>"));
        assert!(page.contains("Blockiert."));
        assert!(page.contains("ads.example.com"));
        assert!(page.starts_with("<!doctype html>"));
    }

    #[test]
    fn escapes_injection_attempts() {
        let page = render_page("<script>evil()</script>", "a&b", "x<y", &DE);
        assert!(!page.contains("<script>evil"));
        assert!(page.contains("&lt;script&gt;"));
        assert!(page.contains("a&amp;b"));
        assert!(page.contains("x&lt;y"));
    }

    #[test]
    fn empty_host_omits_the_block() {
        let page = render_page("", "T", "M", &DE);
        assert!(!page.contains("class=\"host\""));
    }

    #[test]
    fn local_mode_serves_the_page() {
        let resp = build_response("ads.example.com", "", &content(None), &DE);
        assert_eq!(resp.status(), StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS);
        assert!(resp.headers().get(LOCATION).is_none());
    }

    #[test]
    fn hosted_mode_redirects_a_blocked_domain() {
        let landing = Landing::parse("https://justdns.justfuture.at/blockpage").unwrap();
        let resp = build_response("ads.example.com", "", &content(Some(landing)), &DE);
        assert_eq!(resp.status(), StatusCode::FOUND);
        assert_eq!(
            resp.headers().get(LOCATION).unwrap(),
            "https://justdns.justfuture.at/blockpage?d=ads.example.com"
        );
    }

    #[test]
    fn hosted_mode_appends_with_ampersand_when_url_has_a_query() {
        let landing = Landing::parse("https://host.example/bp?src=dns").unwrap();
        let resp = build_response("ads.example.com", "", &content(Some(landing)), &DE);
        assert_eq!(
            resp.headers().get(LOCATION).unwrap(),
            "https://host.example/bp?src=dns&d=ads.example.com"
        );
    }

    #[test]
    fn hosted_mode_serves_the_page_on_the_landing_host() {
        let landing = Landing::parse("https://justdns.justfuture.at/blockpage").unwrap();
        // The browser, redirected here, asks the landing host with ?d=.
        let resp = build_response(
            "justdns.justfuture.at",
            "d=ads.example.com",
            &content(Some(landing)),
            &DE,
        );
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers().get(LOCATION).is_none());
    }

    #[test]
    fn landing_host_match_ignores_port_and_case() {
        let landing = Landing::parse("https://JustDNS.justfuture.at/blockpage").unwrap();
        assert_eq!(landing.host, "justdns.justfuture.at");
        let resp = build_response(
            "justdns.justfuture.at:443",
            "",
            &content(Some(landing.clone())),
            &DE,
        );
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[test]
    fn landing_parse_without_scheme_or_path() {
        let landing = Landing::parse("justdns.justfuture.at").unwrap();
        assert_eq!(landing.host, "justdns.justfuture.at");
        assert_eq!(landing.url, "justdns.justfuture.at");
        assert!(Landing::parse("   ").is_none());
    }

    #[test]
    fn domain_param_round_trips_through_encode_and_decode() {
        let location = redirect_location("https://host/bp", "a b.example.com");
        assert_eq!(location, "https://host/bp?d=a%20b.example.com");
        assert_eq!(domain_from_query("d=a%20b.example.com"), "a b.example.com");
        assert_eq!(domain_from_query("x=1&d=ads.net"), "ads.net");
        assert_eq!(domain_from_query(""), "");
    }

    #[test]
    fn host_comes_from_the_host_header_on_http1() {
        let h = headers(&[("host", "justdns.justfuture.at")]);
        let uri: Uri = "/blockpage?d=x".parse().unwrap();
        assert_eq!(effective_host(&h, &uri, false), "justdns.justfuture.at");
    }

    #[test]
    fn host_comes_from_the_authority_on_http2() {
        // An HTTP/2 request carries no Host header; the authority is in the URI.
        let h = HeaderMap::new();
        let uri: Uri = "https://justdns.justfuture.at/blockpage?d=x"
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
        let uri: Uri = "/blockpage?d=x".parse().unwrap();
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

    #[test]
    fn http2_landing_request_is_served_not_looped() {
        // Regression: an HTTP/2 request to the landing host (no Host header) must
        // render the page, not 302 back to itself forever.
        let landing = Landing::parse("https://justdns.justfuture.at/blockpage").unwrap();
        let c = content(Some(landing));
        let h = HeaderMap::new();
        let uri: Uri = "https://justdns.justfuture.at/blockpage?d=ads.example"
            .parse()
            .unwrap();
        let host = effective_host(&h, &uri, c.trust_forwarded);
        let resp = build_response(&host, uri.query().unwrap_or(""), &c, &DE);
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers().get(LOCATION).is_none());
    }

    #[test]
    fn proxy_landing_request_is_served_on_forwarded_host() {
        // Behind a proxy: Host is the upstream, X-Forwarded-Host is the landing.
        let landing = Landing::parse("https://blocked.justfuture.at/blockpage").unwrap();
        let mut c = content(Some(landing));
        c.trust_forwarded = true;
        let h = headers(&[
            ("host", "192.168.20.5:80"),
            ("x-forwarded-host", "blocked.justfuture.at"),
        ]);
        let uri: Uri = "/blockpage?d=ads.example".parse().unwrap();
        let host = effective_host(&h, &uri, c.trust_forwarded);
        let resp = build_response(&host, uri.query().unwrap_or(""), &c, &DE);
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers().get(LOCATION).is_none());
    }

    #[test]
    fn page_is_german_by_default_and_english_when_the_browser_prefers_it() {
        // No header, or a German-speaking browser: the German chrome.
        assert!(std::ptr::eq(page_lang(&HeaderMap::new()), &DE));
        let de_at = headers(&[("accept-language", "de-AT,de;q=0.9,en;q=0.8")]);
        assert!(std::ptr::eq(page_lang(&de_at), &DE));
        let page = render_page("ads.example.com", "Gesperrt", "Blockiert.", &DE);
        assert!(page.contains("Seite freigeben lassen"));
        assert!(page.contains("<html lang=\"de\">"));

        // An English-speaking browser gets the English chrome, with the
        // operator's own heading and message shown as written either way.
        let en = headers(&[("accept-language", "en-US,en;q=0.9,de;q=0.8")]);
        let labels = page_lang(&en);
        assert!(std::ptr::eq(labels, &EN));
        let page = render_page("ads.example.com", "Gesperrt", "Blockiert.", labels);
        assert!(page.contains("Ask to unblock this page"));
        assert!(page.contains("<html lang=\"en\">"));
        assert!(
            page.contains("<h1>Gesperrt</h1>"),
            "the operator text is shared"
        );

        // A language the page does not carry, with no English fallback in the
        // list, keeps the German default.
        let fr = headers(&[("accept-language", "fr-FR,fr;q=0.9")]);
        assert!(std::ptr::eq(page_lang(&fr), &DE));
    }
}
