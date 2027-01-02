// SPDX-FileCopyrightText: 2027 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! HTTP/3 (QUIC) listener, runs alongside the HTTPS (TCP) listener on the
//! same port (UDP). Automatically active when HTTPS is on; disable with
//! `JUSTDNS_DISABLE_H3=1`.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use bytes::Bytes;
use h3::server::RequestResolver;
use http::{Request, Response};
use quinn::Endpoint;
use tokio::sync::Semaphore;
use tracing::{debug, info, warn};

use super::AppState;

const POLL: Duration = Duration::from_secs(5);
const MAX_CONNECTIONS: usize = 64;
const ALPN_H3: &[&[u8]] = &[b"h3"];

/// `true` when the user opted out via env.
pub(crate) fn disabled() -> bool {
    std::env::var("JUSTDNS_DISABLE_H3")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// Build a `quinn::ServerConfig` from a certificate id, using the cert store.
fn build_quinn_config(state: &AppState, cert_id: Option<&str>) -> io::Result<quinn::ServerConfig> {
    let store = state
        .certs
        .as_ref()
        .ok_or_else(|| io::Error::other("certificate store unavailable"))?;
    let tls = store.build_config(cert_id, ALPN_H3)?;
    let crypto = quinn::crypto::rustls::QuicServerConfig::try_from(tls)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut cfg = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    let transport = Arc::get_mut(&mut cfg.transport).unwrap();
    transport.max_concurrent_bidi_streams(64u32.into());
    transport.max_concurrent_uni_streams(16u32.into());
    Ok(cfg)
}

/// Reuse the same wanted-state check as the HTTPS module.
fn wanted_cert_id(state: &AppState) -> Option<(String, String)> {
    let settings = state.config.get().web_https;
    if !settings.enabled {
        return None;
    }
    let store = state.certs.as_ref()?;
    let id = settings
        .cert_id
        .filter(|id| store.exists(id))
        .or_else(|| store.default_id())?;
    let fp = store.info(&id)?.fingerprint;
    Some((id, fp))
}

/// Supervisor: tracks HTTPS settings and keeps the QUIC endpoint alive
/// with the same certificate.
pub(crate) fn spawn(state: AppState, addr: SocketAddr, app: Router) {
    tokio::spawn(async move {
        let mut endpoint: Option<Endpoint> = None;
        let mut current_fp: Option<String> = None;

        loop {
            let next = wanted_cert_id(&state);
            match (&next, &endpoint) {
                (None, Some(_)) => {
                    if let Some(ep) = endpoint.take() {
                        ep.close(0u32.into(), b"off");
                    }
                    current_fp = None;
                    info!("HTTP/3 stopped");
                }
                (Some((id, fp)), None) => {
                    match build_quinn_config(&state, Some(id)) {
                        Ok(cfg) => match Endpoint::server(cfg, addr) {
                            Ok(ep) => {
                                info!(%addr, "serving HTTP/3 (QUIC)");
                                let sem = Arc::new(Semaphore::new(MAX_CONNECTIONS));
                                start_accept(ep.clone(), app.clone(), sem);
                                endpoint = Some(ep);
                                current_fp = Some(fp.clone());
                            }
                            Err(e) => warn!(error = %e, %addr, "HTTP/3 bind failed"),
                        },
                        Err(e) => warn!(error = %e, "HTTP/3 config failed"),
                    }
                }
                (Some((id, fp)), Some(ep)) if current_fp.as_deref() != Some(fp) => {
                    match build_quinn_config(&state, Some(id)) {
                        Ok(cfg) => {
                            ep.set_server_config(Some(cfg));
                            current_fp = Some(fp.clone());
                            debug!("HTTP/3 certificate reloaded");
                        }
                        Err(e) => warn!(error = %e, "HTTP/3 cert reload failed"),
                    }
                }
                _ => {}
            }
            tokio::time::sleep(POLL).await;
        }
    });
}

/// Spawn a background task that accepts QUIC connections on the endpoint.
fn start_accept(endpoint: Endpoint, app: Router, sem: Arc<Semaphore>) {
    tokio::spawn(async move {
        loop {
            let Some(incoming) = endpoint.accept().await else {
                break;
            };
            let permit = match sem.clone().try_acquire_owned() {
                Ok(p) => p,
                Err(_) => continue,
            };
            let app = app.clone();
            tokio::spawn(async move {
                let _permit = permit;
                if let Err(e) = handle_connection(incoming, app).await {
                    debug!(error = %e, "H3 connection");
                }
            });
        }
    });
}

async fn handle_connection(
    incoming: quinn::Incoming,
    app: Router,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let conn = incoming.await?;
    let h3_conn = h3::server::builder()
        .build(h3_quinn::Connection::new(conn))
        .await?;
    serve_requests(h3_conn, app).await
}

async fn serve_requests(
    mut conn: h3::server::Connection<h3_quinn::Connection, Bytes>,
    app: Router,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    while let Some(resolver) = conn.accept().await? {
        let app = app.clone();
        tokio::spawn(async move {
            if let Err(e) = handle_request(resolver, app).await {
                debug!(error = %e, "H3 request");
            }
        });
    }
    Ok(())
}

async fn handle_request(
    resolver: RequestResolver<h3_quinn::Connection, Bytes>,
    app: Router,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use http_body_util::BodyExt;

    let (req, mut stream) = resolver.resolve_request().await?;

    // Collect the H3 request body so axum handlers can read it.
    use bytes::Buf;
    let mut body_bytes = Vec::new();
    while let Some(mut chunk) = stream.recv_data().await? {
        while chunk.has_remaining() {
            let slice = chunk.chunk();
            body_bytes.extend_from_slice(slice);
            let len = slice.len();
            chunk.advance(len);
        }
    }

    let (parts, _) = req.into_parts();
    let axum_req = Request::from_parts(parts, axum::body::Body::from(body_bytes));

    let response = tower::ServiceExt::oneshot(app, axum_req).await?;
    let (parts, body) = response.into_parts();

    stream.send_response(Response::from_parts(parts, ())).await?;

    let mut body = body;
    while let Some(frame) = body.frame().await {
        let frame = frame?;
        if let Some(data) = frame.data_ref() {
            stream.send_data(Bytes::copy_from_slice(data)).await?;
        }
        if frame.is_trailers() {
            if let Some(trailers) = frame.trailers_ref() {
                stream.send_trailers(trailers.clone()).await?;
            }
        }
    }

    stream.finish().await?;
    Ok(())
}
