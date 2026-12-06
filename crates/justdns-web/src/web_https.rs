// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Dashboard over HTTPS on its own port (default 9443).
//!
//! Off until switched on in the settings. The plain listener stays open; an
//! optional redirect sends browser page loads over. Node-local setting.

use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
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
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_HANDSHAKES: usize = 64;

/// Live state, shown on the certificates page.
#[derive(Default)]
pub struct WebHttps {
    port: u16,
    inner: Mutex<Status>,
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
        })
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
struct ViaHttps;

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
        let mut current: Option<Wanted> = None;
        let mut server: Option<(tokio::task::JoinHandle<()>, Arc<ArcSwap<ServerConfig>>)> = None;
        loop {
            let next = wanted(&state);
            if next != current {
                match (&next, server.take()) {
                    (None, Some((task, _))) => {
                        task.abort();
                        state.web_https.set(false, None);
                        info!("dashboard HTTPS stopped");
                    }
                    (Some(want), running) => match build(&state, want) {
                        Ok(config) => match running {
                            Some((task, tls)) => {
                                tls.store(Arc::new(config));
                                server = Some((task, tls));
                                state.web_https.set(true, None);
                            }
                            None => match TcpListener::bind(addr).await {
                                Ok(listener) => {
                                    let tls = Arc::new(ArcSwap::from_pointee(config));
                                    let task =
                                        tokio::spawn(run(listener, tls.clone(), app.clone()));
                                    info!(%addr, "serving dashboard over HTTPS");
                                    state.web_https.set(true, None);
                                    server = Some((task, tls));
                                }
                                Err(error) => {
                                    warn!(%addr, %error, "dashboard HTTPS could not bind");
                                    state
                                        .web_https
                                        .set(false, Some(format!("bind {addr}: {error}")));
                                }
                            },
                        },
                        Err(error) => {
                            warn!(%error, "dashboard HTTPS certificate unusable");
                            if let Some((task, _)) = running {
                                task.abort();
                            }
                            state.web_https.set(false, Some(error.to_string()));
                        }
                    },
                    (None, None) => {}
                }
                // Retry a failed bind on the next round.
                current = if server.is_some() || next.is_none() {
                    next
                } else {
                    None
                };
            }
            tokio::time::sleep(POLL).await;
        }
    });
}

fn build(state: &AppState, want: &Wanted) -> io::Result<ServerConfig> {
    let store = state
        .certs
        .as_ref()
        .ok_or_else(|| io::Error::other("certificate store unavailable"))?;
    store.build_config(want.cert_id.as_deref(), ALPN_HTTPS)
}

async fn run(listener: TcpListener, tls: Arc<ArcSwap<ServerConfig>>, app: Router) {
    use std::future::IntoFuture;
    let (tx, rx) = mpsc::channel(MAX_HANDSHAKES);
    let app = app.layer(axum::Extension(ViaHttps));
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
    if request.extensions().get::<ViaHttps>().is_none()
        && let Some(location) = redirect_target(&state, &request)
    {
        return (
            StatusCode::PERMANENT_REDIRECT,
            [(header::LOCATION, location)],
        )
            .into_response();
    }
    next.run(request).await
}

fn redirect_target(state: &AppState, request: &Request) -> Option<HeaderValue> {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return None;
    }
    let path = request.uri().path();
    if path.starts_with("/api/") || path == "/api" || path == "/metrics" {
        return None;
    }
    let settings = state.config.get().web_https;
    if !settings.enabled || !settings.redirect_http || !state.web_https.status().running {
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
