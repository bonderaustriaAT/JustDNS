// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Supervises the optional listeners: the encrypted client-DNS endpoints (DoT
//! and DoH) and the custom block page.
//!
//! These are toggled from the dashboard, so they are not part of the main
//! `select!`: each runs as its own task a supervisor starts and stops to match
//! the live settings. A certificate swap needs no restart — the listeners read
//! their TLS config per connection from a shared slot the supervisor updates.

use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use arc_swap::{ArcSwap, ArcSwapOption};
use justdns_config::{BlockPage, EncryptedDns};
use justdns_dns::blockpage::{
    BlockContent, Landing, SharedContent, SharedPortal, SharedSink, SharedTls, serve_http,
    serve_https,
};
use justdns_dns::cert_store::{ALPN_HTTPS, CertStore};
use justdns_dns::doh::serve_doh;
use justdns_dns::pipeline::{BlockPageTarget, Pipeline};
use justdns_dns::router::Resolve;
use justdns_dns::server::serve_dot;
use justdns_dns::tls::TlsManager;
use justdns_web::RuntimeStatus;
use tokio::task::JoinHandle;
use tracing::{error, info};

/// The running DoT/DoH tasks.
struct State {
    dot: Option<JoinHandle<()>>,
    doh: Option<JoinHandle<()>>,
}

/// Starts, stops and re-certifies the DoT/DoH listeners to match the settings.
pub struct EndpointSupervisor<R> {
    pipeline: Arc<Pipeline<R>>,
    tls: Arc<TlsManager>,
    dot_addr: SocketAddr,
    doh_addr: SocketAddr,
    /// DoT/DoH flags here mean actually listening, not just enabled.
    status: Arc<RuntimeStatus>,
    state: Mutex<State>,
}

impl<R> EndpointSupervisor<R>
where
    R: Resolve + Send + Sync + 'static,
{
    /// Build the supervisor and bring the listeners up to match `settings`.
    /// Must be called from within the Tokio runtime (it spawns tasks).
    pub fn new(
        pipeline: Arc<Pipeline<R>>,
        tls: Arc<TlsManager>,
        dot_addr: SocketAddr,
        doh_addr: SocketAddr,
        settings: &EncryptedDns,
        status: Arc<RuntimeStatus>,
    ) -> Arc<Self> {
        let this = Arc::new(Self {
            pipeline,
            tls,
            dot_addr,
            doh_addr,
            status,
            state: Mutex::new(State {
                dot: None,
                doh: None,
            }),
        });
        this.apply(settings);
        this
    }

    /// Reconcile the running listeners with `settings`: point DoT/DoH at their
    /// selected certificates, then start or stop each listener to match its
    /// enable flag. Idempotent, so it is safe to call on every save.
    pub fn apply(&self, settings: &EncryptedDns) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);

        // Serve whatever certificate each endpoint now selects (a no-op when the
        // selection is unchanged). Done before (re)starting so a freshly enabled
        // listener comes up with the right certificate.
        let certs = self
            .tls
            .set_certs(settings.dot_cert_id.clone(), settings.doh_cert_id.clone());
        if let Err(error) = &certs {
            error!(%error, "could not apply the selected DoT/DoH certificates");
        }
        justdns_web::liveness::global()
            .set_error("tls", certs.err().map(|error| error.to_string()));

        self.reconcile_dot(&mut state, settings.dot_enabled);
        self.reconcile_doh(&mut state, settings.doh_enabled);
    }

    fn reconcile_dot(&self, state: &mut State, enabled: bool) {
        // A finished task (panicked) counts as stopped and is restarted.
        let running = state.dot.as_ref().is_some_and(|task| !task.is_finished());
        match (enabled, running) {
            (true, false) => {
                let addr = self.dot_addr;
                let pipeline = self.pipeline.clone();
                let tls = self.tls.clone();
                let status = self.status.clone();
                state.dot = Some(supervise_listener(
                    "dot",
                    addr,
                    move |up| status.set_dot(up),
                    move || serve_dot(addr, pipeline.clone(), tls.clone()),
                ));
                info!(%addr, "enabled DNS-over-TLS");
            }
            (false, _) if state.dot.is_some() => {
                if let Some(task) = state.dot.take() {
                    task.abort();
                }
                self.status.set_dot(false);
                justdns_web::liveness::global().set_error("dot", None);
                info!("disabled DNS-over-TLS");
            }
            _ => {}
        }
    }

    fn reconcile_doh(&self, state: &mut State, enabled: bool) {
        let running = state.doh.as_ref().is_some_and(|task| !task.is_finished());
        match (enabled, running) {
            (true, false) => {
                let addr = self.doh_addr;
                let pipeline = self.pipeline.clone();
                let tls = self.tls.clone();
                let status = self.status.clone();
                state.doh = Some(supervise_listener(
                    "doh",
                    addr,
                    move |up| status.set_doh(up),
                    move || serve_doh(addr, pipeline.clone(), tls.clone()),
                ));
                info!(%addr, "enabled DNS-over-HTTPS");
            }
            (false, _) if state.doh.is_some() => {
                if let Some(task) = state.doh.take() {
                    task.abort();
                }
                self.status.set_doh(false);
                justdns_web::liveness::global().set_error("doh", None);
                info!("disabled DNS-over-HTTPS");
            }
            _ => {}
        }
    }
}

/// How long a listener must run before it counts as listening (a failed bind
/// returns well within this).
const LISTEN_GRACE: Duration = Duration::from_secs(2);

/// Aborts the wrapped task when dropped, so aborting the supervisor also stops
/// the serving task it spawned.
struct AbortOnDrop<T>(JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Run `serve` forever: restart it with backoff whenever it fails, ends or
/// panics, and report through `listening` whether it is actually up.
fn supervise_listener<S, Fut>(
    name: &'static str,
    addr: SocketAddr,
    listening: impl Fn(bool) + Send + 'static,
    serve: S,
) -> JoinHandle<()>
where
    S: Fn() -> Fut + Send + 'static,
    Fut: Future<Output = std::io::Result<()>> + Send + 'static,
{
    tokio::spawn(async move {
        let liveness = justdns_web::liveness::global();
        let mut backoff = Duration::from_secs(1);
        loop {
            let mut task = AbortOnDrop(tokio::spawn(serve()));
            let early = tokio::select! {
                result = &mut task.0 => Some(result),
                () = tokio::time::sleep(LISTEN_GRACE) => None,
            };
            let result = match early {
                Some(result) => result,
                None => {
                    listening(true);
                    justdns_journal::ok(listener_area(name), "listen-up")
                        .key(name)
                        .detail(format!("{name} listening on {addr}"))
                        .record();
                    liveness.set_error(name, None);
                    backoff = Duration::from_secs(1);
                    (&mut task.0).await
                }
            };
            listening(false);
            let reason = match result {
                Ok(Ok(())) => "listener ended".to_owned(),
                Ok(Err(error)) => error.to_string(),
                Err(error) => format!("listener task failed: {error}"),
            };
            error!(listener = name, %addr, error = %reason, retry_in = ?backoff, "listener down; retrying");
            liveness.set_error(name, Some(format!("{reason} (address {addr})")));
            tokio::time::sleep(backoff).await;
            backoff = justdns_web::liveness::next_backoff(backoff);
        }
    })
}

/// Journal area of a supervised listener.
fn listener_area(name: &str) -> justdns_journal::Area {
    if name.starts_with("blockpage") {
        justdns_journal::Area::Blockpage
    } else {
        justdns_journal::Area::Dns
    }
}

/// The running block-page tasks and the certificate they were last built with.
struct BlockPageState {
    http: Option<JoinHandle<()>>,
    https: Option<JoinHandle<()>>,
    cert_id: Option<String>,
}

/// Starts, stops and re-certifies the custom block-page web server, and keeps
/// the DNS pipeline's block-page redirect target in step with the settings.
pub struct BlockPageSupervisor {
    store: Arc<CertStore>,
    /// The page text, shared live with the serving tasks.
    content: SharedContent,
    /// The HTTPS server config, shared live with the HTTPS serving task.
    https_tls: SharedTls,
    /// The DNS pipeline's redirect target — `Some` points blocked names at the
    /// block page, `None` leaves them at the null IP / NXDOMAIN.
    target: Arc<ArcSwapOption<BlockPageTarget>>,
    /// Where a visitor's "ask to unblock this" lands, if the feature is wired.
    sink: SharedSink,
    /// JustHome portals, served on their own hostnames ahead of the block page.
    portal: SharedPortal,
    http_addr: SocketAddr,
    https_addr: SocketAddr,
    state: Mutex<BlockPageState>,
}

impl BlockPageSupervisor {
    /// Build the supervisor and bring the block page up to match `settings`.
    /// Must be called from within the Tokio runtime (it spawns tasks).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        store: Arc<CertStore>,
        target: Arc<ArcSwapOption<BlockPageTarget>>,
        sink: SharedSink,
        portal: SharedPortal,
        http_addr: SocketAddr,
        https_addr: SocketAddr,
        settings: &BlockPage,
        portals_active: bool,
    ) -> Arc<Self> {
        let content = Arc::new(ArcSwap::from_pointee(content_of(settings)));
        let https_tls = Arc::new(ArcSwap::from_pointee(
            store
                .build_config(settings.cert_id.as_deref(), ALPN_HTTPS)
                .expect("the certificate store always has a default certificate"),
        ));
        let this = Arc::new(Self {
            store,
            content,
            https_tls,
            target,
            sink,
            portal,
            http_addr,
            https_addr,
            state: Mutex::new(BlockPageState {
                http: None,
                https: None,
                cert_id: settings.cert_id.clone(),
            }),
        });
        this.apply(settings, portals_active);
        this
    }

    /// Reconcile the block page with `settings`: update the page text and the
    /// served certificate, set or clear the DNS redirect target, and start or
    /// stop the HTTP/HTTPS listeners. The listeners also run while JustHome
    /// serves portals (`portals_active`), even with the block page off.
    /// Idempotent.
    pub fn apply(&self, settings: &BlockPage, portals_active: bool) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);

        self.content.store(Arc::new(content_of(settings)));
        self.rebuild_cert(settings.cert_id.as_deref());
        state.cert_id = settings.cert_id.clone();

        // Point blocked names at the block page (or stop doing so).
        if settings.enabled {
            self.target.store(Some(Arc::new(BlockPageTarget {
                v4: parse_ipv4(&settings.server_ipv4),
                v6: parse_ipv6(&settings.server_ipv6),
            })));
        } else {
            self.target.store(None);
        }

        // The node always serves HTTPS on its own :443 while the block page is on,
        // even behind a reverse proxy. A blocked domain is pointed straight at this
        // node (its `server_ipv4`), not at the proxy, so an `https://` visit to a
        // blocked name lands on *this* :443 — if nothing listened there the browser
        // would get a bare connection refusal instead of the redirect. The reverse
        // proxy only fronts the landing host (where it terminates TLS with a valid
        // certificate); it never sees the direct blocked-domain hits. The
        // certificate presented here is the store default, so a blocked `https://`
        // name still warns (we hold no certificate for it) and then redirects — the
        // same, unavoidable behaviour as without a proxy.
        let listen = settings.enabled || portals_active;
        justdns_journal::info(justdns_journal::Area::Blockpage, "apply")
            .detail(format!(
                "block page {}, JustHome portals {}, listeners {}, server ipv4 {:?} ipv6 {:?}, cert {}",
                if settings.enabled { "on" } else { "off" },
                if portals_active { "active" } else { "inactive" },
                if listen { "wanted" } else { "off" },
                settings.server_ipv4,
                settings.server_ipv6,
                settings.cert_id.as_deref().unwrap_or("default"),
            ))
            .record();
        self.reconcile(&mut state, listen, listen);
    }

    /// Rebuild the HTTPS config from the current certificate selection, so a
    /// renewed or regenerated certificate is served live. Called by the binary's
    /// certificate-reload closure after a store mutation.
    pub fn reload_cert(&self) {
        let cert_id = self
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .cert_id
            .clone();
        self.rebuild_cert(cert_id.as_deref());
    }

    fn rebuild_cert(&self, cert_id: Option<&str>) {
        match self.store.build_config(cert_id, ALPN_HTTPS) {
            Ok(config) => self.https_tls.store(Arc::new(config)),
            Err(error) => {
                error!(%error, "could not build the block-page HTTPS certificate");
                justdns_journal::fail(justdns_journal::Area::Blockpage, "https-cert")
                    .detail(error.to_string())
                    .record();
            }
        }
    }

    fn reconcile(&self, state: &mut BlockPageState, want_http: bool, want_https: bool) {
        let http_running = state.http.as_ref().is_some_and(|task| !task.is_finished());
        match (want_http, http_running) {
            (true, false) => {
                let http_addr = self.http_addr;
                let content = self.content.clone();
                let sink = self.sink.clone();
                let portal = self.portal.clone();
                let report = self.portal.clone();
                state.http = Some(supervise_listener(
                    "blockpage-http",
                    http_addr,
                    move |up| {
                        if let Some(report) = &report {
                            report.set_listening(up);
                        }
                    },
                    move || serve_http(http_addr, content.clone(), sink.clone(), portal.clone()),
                ));
                info!(%http_addr, "enabled the block-page HTTP listener");
            }
            (false, _) if state.http.is_some() => {
                if let Some(task) = state.http.take() {
                    task.abort();
                }
                if let Some(portal) = &self.portal {
                    portal.set_listening(false);
                }
                justdns_web::liveness::global().set_error("blockpage-http", None);
                info!("disabled the block-page HTTP listener");
                justdns_journal::info(justdns_journal::Area::Blockpage, "listen-stop")
                    .detail("blockpage-http stopped")
                    .record();
            }
            _ => {}
        }
        let https_running = state.https.as_ref().is_some_and(|task| !task.is_finished());
        match (want_https, https_running) {
            (true, false) => {
                let https_addr = self.https_addr;
                let content_https = self.content.clone();
                let tls = self.https_tls.clone();
                let sink = self.sink.clone();
                let portal = self.portal.clone();
                state.https = Some(supervise_listener(
                    "blockpage-https",
                    https_addr,
                    |_| {},
                    move || {
                        serve_https(
                            https_addr,
                            content_https.clone(),
                            tls.clone(),
                            sink.clone(),
                            portal.clone(),
                        )
                    },
                ));
                info!(%https_addr, "enabled the block-page HTTPS listener");
            }
            (false, _) if state.https.is_some() => {
                if let Some(task) = state.https.take() {
                    task.abort();
                }
                justdns_web::liveness::global().set_error("blockpage-https", None);
                info!("disabled the block-page HTTPS listener");
                justdns_journal::info(justdns_journal::Area::Blockpage, "listen-stop")
                    .detail("blockpage-https stopped")
                    .record();
            }
            _ => {}
        }
    }
}

/// The page text from the settings.
fn content_of(settings: &BlockPage) -> BlockContent {
    BlockContent {
        title: settings.title.clone(),
        message: settings.message.clone(),
        landing: Landing::parse(&settings.redirect_url),
        trust_forwarded: settings.behind_reverse_proxy,
    }
}

/// Parse a configured IPv4 string, treating empty/invalid as "none".
fn parse_ipv4(value: &str) -> Option<std::net::Ipv4Addr> {
    match value.trim().parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => Some(v4),
        _ => None,
    }
}

/// Parse a configured IPv6 string, treating empty/invalid as "none".
fn parse_ipv6(value: &str) -> Option<std::net::Ipv6Addr> {
    match value.trim().parse::<IpAddr>() {
        Ok(IpAddr::V6(v6)) => Some(v6),
        _ => None,
    }
}
