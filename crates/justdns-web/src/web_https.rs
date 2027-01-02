// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Dashboard over HTTPS on its own port (default 9443).
//!
//! Off until switched on in the settings. The plain listener stays open; an
//! optional redirect sends browser page loads over. Synced to every node (HA
//! collection `webHttps`).

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use arc_swap::ArcSwap;
use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use justdns_dns::cert_store::ALPN_HTTPS;
use rustls::ServerConfig;
use serde::Serialize;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tracing::{info, warn};

use super::AppState;

const POLL: Duration = Duration::from_secs(5);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HANDSHAKES: usize = 64;

/// Live state, shown on the certificates page.
#[derive(Default)]
pub struct WebHttps {
    port: u16,
    inner: Mutex<Status>,
    /// This node was reached over HTTPS once: port published, redirect safe.
    reachable: AtomicBool,
    /// Marker file keeping `reachable` across restarts.
    marker: OnceLock<PathBuf>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub running: bool,
    pub error: Option<String>,
}

impl WebHttps {
    pub fn new(port: u16) -> Arc<Self> {
        Arc::new(Self {
            port,
            inner: Mutex::default(),
            reachable: AtomicBool::new(false),
            marker: OnceLock::new(),
        })
    }

    /// Marker file. `known` = redirect on locally: counts only on the first start
    /// with this check (set by hand then, later it may come from the sync).
    pub fn set_marker(&self, path: PathBuf, known: bool) {
        if path.exists() {
            self.reachable.store(true, Ordering::Relaxed);
        }
        let first = path.with_extension("checked");
        let migrate = known && !first.exists();
        if let Err(error) = std::fs::write(&first, b"") {
            warn!(%error, "dashboard HTTPS marker not written");
        }
        let _ = self.marker.set(path);
        if migrate {
            self.mark_reachable();
        }
    }

    /// Reached over HTTPS: remember it.
    fn mark_reachable(&self) {
        if self.reachable.swap(true, Ordering::Relaxed) {
            return;
        }
        if let Some(path) = self.marker.get()
            && let Err(error) = std::fs::write(path, b"")
        {
            warn!(%error, "dashboard HTTPS marker not written");
        }
    }

    /// Reached over HTTPS at least once.
    pub fn reachable(&self) -> bool {
        self.reachable.load(Ordering::Relaxed)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn status(&self) -> Status {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set(&self, running: bool, error: Option<String>) {
        *self.inner.lock().unwrap_or_else(PoisonError::into_inner) = Status { running, error };
    }
}

/// Marks requests that came in over the HTTPS listener.
#[derive(Clone, Copy)]
pub(crate) struct ViaHttps;

/// Request arrived over the HTTPS listener.
pub(crate) fn via_https(extensions: &axum::http::Extensions) -> bool {
    extensions.get::<ViaHttps>().is_some()
}

/// Wanted listener state from the settings.
#[derive(Clone, PartialEq, Eq)]
struct Wanted {
    cert_id: Option<String>,
    /// Changes when the chosen certificate is renewed.
    not_after_ms: i64,
    fingerprint: String,
}

fn wanted(state: &AppState) -> Option<Wanted> {
    let settings = state.config.get().web_https;
    if !settings.enabled {
        return None;
    }
    let store = state.certs.as_ref()?;
    let id = settings
        .cert_id
        .filter(|id| store.exists(id))
        .or_else(|| store.default_id())?;
    let info = store.info(&id)?;
    Some(Wanted {
        cert_id: Some(id),
        not_after_ms: info.not_after_ms,
        fingerprint: info.fingerprint,
    })
}

/// Start the supervisor: binds, swaps certificates and stops with the setting.
pub(crate) fn spawn(state: AppState, addr: SocketAddr, app: Router) {
    tokio::spawn(async move {
        // Applied state; differs from wanted only while something fails.
        let mut current: Option<Wanted> = None;
        let mut server: Option<(tokio::task::JoinHandle<()>, Arc<ArcSwap<ServerConfig>>)> = None;
        let mut last_error: Option<String> = None;
        loop {
            let next = wanted(&state);
            if next != current {
                let failure = match &next {
                    None => {
                        if let Some((task, _)) = server.take() {
                            task.abort();
                            info!("dashboard HTTPS stopped");
                        }
                        state.web_https.set(false, None);
                        current = None;
                        None
                    }
                    Some(want) => match (build(&state, want), &server) {
                        (Ok(config), Some((_, tls))) => {
                            tls.store(Arc::new(config));
                            state.web_https.set(true, None);
                            current = next.clone();
                            None
                        }
                        (Ok(config), None) => match TcpListener::bind(addr).await {
                            Ok(listener) => {
                                let tls = Arc::new(ArcSwap::from_pointee(config));
                                let task = tokio::spawn(run(listener, tls.clone(), app.clone(), state.web_https.port()));
                                info!(%addr, "serving dashboard over HTTPS");
                                state.web_https.set(true, None);
                                server = Some((task, tls));
                                current = next.clone();
                                None
                            }
                            Err(error) => Some(format!("bind {addr}: {error}")),
                        },
                        // A running server keeps its previous certificate.
                        (Err(error), _) => Some(error.to_string()),
                    },
                };
                if let Some(message) = failure {
                    if last_error.as_deref() != Some(message.as_str()) {
                        warn!(error = %message, "dashboard HTTPS");
                    }
                    state.web_https.set(server.is_some(), Some(message.clone()));
                    last_error = Some(message);
                } else {
                    last_error = None;
                }
            }
            tokio::time::sleep(POLL).await;
        }
    });
}

/// `Alt-Svc: h3=":PORT"; ma=86400` when HTTP/3 is not disabled.
fn alt_svc_value(port: u16) -> Option<HeaderValue> {
    if super::web_h3::disabled() {
        return None;
    }
    HeaderValue::from_str(&format!("h3=\":{port}\"; ma=86400")).ok()
}

fn build(state: &AppState, want: &Wanted) -> io::Result<ServerConfig> {
    let store = state
        .certs
        .as_ref()
        .ok_or_else(|| io::Error::other("certificate store unavailable"))?;
    store.build_config(want.cert_id.as_deref(), ALPN_HTTPS)
}

async fn run(listener: TcpListener, tls: Arc<ArcSwap<ServerConfig>>, app: Router, port: u16) {
    use std::future::IntoFuture;
    let (tx, rx) = mpsc::channel(MAX_HANDSHAKES);
    let alt_svc = alt_svc_value(port);
    let app = app
        .layer(axum::Extension(ViaHttps))
        .layer(axum::middleware::map_response({
            let alt_svc = alt_svc;
            move |mut resp: Response| {
                let val = alt_svc.clone();
                async move {
                    if let Some(val) = val {
                        resp.headers_mut().insert("alt-svc", val);
                    }
                    resp
                }
            }
        }));
    // tap_io gives ConnectInfo<SocketAddr> for a custom listener.
    let serve = axum::serve(
        axum::serve::ListenerExt::tap_io(Handshaken(rx), |_| {}),
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .into_future();
    // One task: aborting it also drops the listener and frees the port.
    tokio::select! {
        () = accept_loop(listener, tls, tx) => {}
        _ = serve => {}
    }
}

/// Accept TCP and run handshakes in parallel, so a slow client blocks no one.
async fn accept_loop(
    listener: TcpListener,
    tls: Arc<ArcSwap<ServerConfig>>,
    tx: mpsc::Sender<(TlsStream<TcpStream>, SocketAddr)>,
) {
    let slots = Arc::new(tokio::sync::Semaphore::new(MAX_HANDSHAKES));
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(pair) => pair,
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let Ok(permit) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let acceptor = TlsAcceptor::from(tls.load_full());
        let tx = tx.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Ok(Ok(stream)) =
                tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await
            {
                let _ = tx.send((stream, peer)).await;
            }
        });
    }
}

struct Handshaken(mpsc::Receiver<(TlsStream<TcpStream>, SocketAddr)>);

impl axum::serve::Listener for Handshaken {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.0.recv().await {
            Some(pair) => pair,
            // Accept loop ended: park forever, the task gets aborted.
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok(SocketAddr::from(([0, 0, 0, 0], 0)))
    }
}

/// Send plain-HTTP page loads to HTTPS when switched on and running.
pub(crate) async fn redirect(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    if via_https(request.extensions()) {
        state.web_https.mark_reachable();
    } else if let Some(location) = redirect_target(&state, &request)
    {
        // Temporary and uncached: switching off must take effect at once.
        return (
            StatusCode::TEMPORARY_REDIRECT,
            [
                (header::LOCATION, location),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
        )
            .into_response();
    }
    next.run(request).await
}

fn redirect_target(state: &AppState, request: &Request) -> Option<HeaderValue> {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return None;
    }
    // Already HTTPS in front of a reverse proxy.
    let forwarded = request
        .headers()
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok());
    if forwarded.is_some_and(|v| v.eq_ignore_ascii_case("https")) {
        return None;
    }
    let path = request.uri().path();
    if path.starts_with("/api/") || path == "/api" || path == "/metrics" {
        return None;
    }
    let settings = state.config.get().web_https;
    // Synced from the primary: only once this node was reached over HTTPS itself.
    if !settings.enabled
        || !settings.redirect_http
        || !state.web_https.status().running
        || !state.web_https.reachable()
    {
        return None;
    }
    let host = request.headers().get(header::HOST)?.to_str().ok()?;
    let target = https_url(
        host,
        state.web_https.port(),
        request.uri().path_and_query()?.as_str(),
    )?;
    HeaderValue::from_str(&target).ok()
}

/// `https://host:port/path` from a Host header, port swapped.
fn https_url(host: &str, port: u16, path: &str) -> Option<String> {
    let name = if let Some(rest) = host.strip_prefix('[') {
        let end = rest.find(']')?;
        format!("[{}]", &rest[..end])
    } else {
        host.rsplit_once(':')
            .map_or(host, |(name, _)| name)
            .to_owned()
    };
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'));
    if !ok {
        return None;
    }
    let port = if port == 443 {
        String::new()
    } else {
        format!(":{port}")
    };
    Some(format!("https://{name}{port}{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_needs_https_reached_on_this_node() {
        let dir = std::env::temp_dir().join(format!(
            "justdns-webhttps-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("web-https-reachable");

        // Redirect set by hand before the update: kept once.
        let web = WebHttps::new(9443);
        web.set_marker(path.clone(), true);
        assert!(web.reachable() && path.exists());
        std::fs::remove_file(&path).unwrap();

        // Later starts: a synced redirect alone is no proof.
        let web = WebHttps::new(9443);
        web.set_marker(path.clone(), true);
        assert!(!web.reachable());
        web.mark_reachable();
        assert!(web.reachable() && path.exists());

        // Marker survives a restart.
        let web = WebHttps::new(9443);
        web.set_marker(path, false);
        assert!(web.reachable());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn url_swaps_port() {
        assert_eq!(
            https_url("dns.lan:8080", 9443, "/x?y=1").as_deref(),
            Some("https://dns.lan:9443/x?y=1")
        );
        assert_eq!(
            https_url("10.0.0.2", 443, "/").as_deref(),
            Some("https://10.0.0.2/")
        );
        assert_eq!(
            https_url("[fd00::1]:8080", 9443, "/").as_deref(),
            Some("https://[fd00::1]:9443/")
        );
        assert_eq!(https_url("evil.com/@x", 9443, "/"), None);
        assert_eq!(https_url(":8080", 9443, "/"), None);
    }
}
