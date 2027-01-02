// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! HTTP API, WebSocket streams, authentication and the embedded web UI.
//!
//! The JSON API under `/api` reads the query log's hot view so the dashboard
//! can show live figures. Everything else falls through to the embedded
//! single-page UI: its assets are embedded into the binary in release builds;
//! in debug builds `rust-embed` reads them from `ui/dist` at runtime, so a
//! debug build compiles even before the UI is built.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{DefaultBodyLimit, FromRef, FromRequestParts, Path, Query, Request, State};

use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{delete, get, post, put};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use base64::Engine as _;
use justdns_audit::{AuditEntry, AuditStore};
use justdns_auth::{AuthError, Role, SessionState, SessionStore, User, UserStore};
use justdns_clients::{
    ClientError, ClientResolver, ClientStore, Device, DeviceKind, Group, PolicyDelta, parse_target,
};
use justdns_config::{
    BackupProtocol, BackupSync, Cluster, ConfigStore, MailProvider, MailSecurity, MethodKind,
    Notifications, PortalServer, Settings,
};
use justdns_dns::cache::DnsCache;
use justdns_dns::cert_store::{CertInfo, CertKind, CertRecord, CertStore};
use justdns_filter::Blocker;
use justdns_geoip::{GeoDb, GeoInfo};
use justdns_lists::{
    CustomList, ListEntry, ListError, ListKind, ListStore, ListsView, RefreshOutcome, Subscription,
    UserLists,
};
use justdns_rewrite::{Alias, CertLink, Rewrite, RewriteError, RewriteStore, RewritesView};
use justdns_schedule::{
    Schedule, ScheduleDraft, ScheduleError, ScheduleStore, ScheduleTarget, TargetScope, parse_tz,
};
use justdns_store::{
    ActivityBucket, Cursor, DnssecStatus, DomainCount, PhishingFilter, QueryEvent, QueryFilter,
    QuerySource, QueryTrace, QueryTransport, ResolverStat, Store,
};
use reports::{
    REPORT_TOP_N, RenderLang, Report, ReportPeriod, ReportStore, ReportSummary, adhoc_window,
    due_daily, due_weekly, to_csv, to_html,
};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tracing::{info, warn};

mod api_tokens;
mod backup_sync;
mod clock;
pub mod connect;
mod forwarding;
mod geo_watch;
mod ha;
mod ha_crypto;
mod ha_diag;
mod ha_tools;
mod vip;
pub mod home;
mod import;
mod integration;
mod log_export;
mod log_purge;
pub mod justacme;
pub mod justdhcp;
pub mod justport;
pub mod justport_proxy;
pub mod justspeed;
pub mod justzone;
pub mod liveness;
mod web_h3;
mod web_https;
pub use page_capture::global as page_capture;
mod metrics;
mod node_health;
mod mail;
mod notify;
mod oidc_web;
mod page_capture;
mod privacy_module;
mod reports;
mod restart;
pub mod support;
mod syslog;
mod update;
mod write_audit;
use syslog::LogRecord;
pub use syslog::{LogBuffer, LogLevelControl, QUIET_DEPS, RingLayer, RuntimeStatus, filter_spec};
use update::{UpdateChannel, UpdateChecker, UpdateProgress};

/// Name of the cookie that carries the session token. HttpOnly and
/// SameSite=Strict; not marked Secure because the dashboard is served over
/// plain HTTP on the LAN, where a Secure cookie would never be sent back.
const SESSION_COOKIE: &str = "justdns_session";

/// Name of the persistent remember-me cookie (30 days, signed HMAC token).
const REMEMBER_COOKIE: &str = "justdns_remember";

/// Default number of recent queries returned by `/api/queries`.
const DEFAULT_QUERY_LIMIT: usize = 50;
/// Upper bound on how many recent queries a caller may request at once.
const MAX_QUERY_LIMIT: usize = 500;
/// How many of a peer's query-log events to pull per HA sync cycle. Bounds the
/// per-round transfer; a large backlog is caught up over several cycles.
const HA_QUERY_PULL_LIMIT: usize = 5_000;
/// Milliseconds in a day, for turning the retention setting into a cutoff.
const MS_PER_DAY: i64 = 24 * 60 * 60 * 1_000;
/// How often the query log is pruned to the retention window.
const RETENTION_PRUNE_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// How often the scheduler checks whether a report window has come due. A few
/// times an hour is ample — windows are day-grained — and cheap when nothing is
/// due (a read of the config and the stored report list).
const REPORT_CHECK_INTERVAL: Duration = Duration::from_secs(15 * 60);
/// How often the notification evaluator checks its alert conditions.
const ALERT_CHECK_INTERVAL: Duration = Duration::from_secs(60);
/// Default number of diagnostic log events returned by `/api/logs/system`.
const DEFAULT_LOG_LIMIT: usize = 200;
/// Upper bound on diagnostic log events a caller may request at once.
const MAX_LOG_LIMIT: usize = 2000;
/// How many recent queries to scan when counting the active clients.
const ACTIVE_CLIENT_WINDOW: usize = 1000;

/// How many failed login/second-factor attempts for one username within the
/// window before further attempts are refused.
const MAX_LOGIN_ATTEMPTS: u32 = 10;
/// How many failed attempts one source address may make against the login and
/// second-factor endpoints within the window. Generous for a household signing
/// in a few devices, tight enough that scripted guessing has to spread over
/// many addresses instead of hiding behind ever-fresh usernames.
const MAX_IP_LOGIN_ATTEMPTS: u32 = 40;
/// Failed API-token attempts per address within the login window.
const MAX_TOKEN_FAILURES: u32 = 20;
/// The rolling window over which failed attempts are counted.
const LOGIN_WINDOW: Duration = Duration::from_secs(300);
/// Cap on distinct throttle keys held at once, so a spray of made-up usernames
/// cannot grow the map without bound. Expired entries sweep themselves out;
/// this is the backstop, and a fresh unknown key past it is quietly not
/// counted rather than a live one being evicted.
const MAX_THROTTLE_KEYS: usize = 4096;
/// Longest username a login accepts (bytes, as the account store checks).
const MAX_USERNAME_BYTES: usize = 64;
/// Longest password a login accepts (bytes, as the account store checks).
const MAX_PASSWORD_BYTES: usize = 1024;

/// Smallest sync key the wizard accepts. The key alone authorises the peer
/// snapshot, which from HA Stage B carries every password hash and TOTP secret,
/// so it must not be guessable. A pinned env key is the operator's own call and
/// is not checked here.
const MIN_SYNC_KEY_LEN: usize = 32;

/// The single bucket key for the peer-auth failure throttle. The peer API has no
/// per-user identity before the token is verified, so wrong-token attempts share
/// one global budget — only failures count, so a valid peer (checked first) never
/// shares it.
const HA_PEER_THROTTLE_KEY: &str = "ha-peer";

/// A soft, in-memory rate limiter for the login and second-factor endpoints,
/// keyed by username (or by source address, for the per-address budget). It
/// slows an online guess of a password, TOTP or recovery code; it is not
/// persisted, so a restart clears it (acceptable for a LAN box).
#[derive(Clone)]
struct LoginThrottle {
    /// How many failures within the window lock the key.
    max_attempts: u32,
    inner: Arc<Mutex<HashMap<String, ThrottleSlot>>>,
}

/// One throttle key's window: failures, window start, and whether the lock was
/// already reported (one audit entry per lock window).
struct ThrottleSlot {
    count: u32,
    started: Instant,
    noticed: bool,
}

impl ThrottleSlot {
    fn fresh() -> Self {
        Self {
            count: 0,
            started: Instant::now(),
            noticed: false,
        }
    }
}

/// Outcome of [`LoginThrottle::try_reserve`].
#[derive(Debug, PartialEq, Eq)]
enum Reserve {
    /// An attempt was counted; refund it on success.
    Counted,
    /// Locked. `first` is true once per lock window (log it then only).
    Locked { first: bool },
}

/// Longest throttle key kept (bytes), so caller-chosen names cannot bloat the map.
const MAX_THROTTLE_KEY_BYTES: usize = 160;

/// Clip a throttle key to [`MAX_THROTTLE_KEY_BYTES`] on a char boundary.
fn throttle_key(key: &str) -> &str {
    if key.len() <= MAX_THROTTLE_KEY_BYTES {
        return key;
    }
    let mut cut = MAX_THROTTLE_KEY_BYTES;
    while !key.is_char_boundary(cut) {
        cut -= 1;
    }
    &key[..cut]
}

/// The login throttle key: username plus source address (socket IP; the
/// dashboard has no trusted-proxy setting), so a stranger cannot lock a user out
/// from elsewhere.
fn login_key(username: &str, addr: Option<IpAddr>) -> String {
    match addr {
        Some(ip) => format!("{username}|{ip}"),
        None => format!("{username}|-"),
    }
}

impl LoginThrottle {
    fn new() -> Self {
        Self::with_limit(MAX_LOGIN_ATTEMPTS)
    }

    /// A throttle with its own failure budget, for a limiter that is not about
    /// usernames (the per-address login budget).
    fn with_limit(max_attempts: u32) -> Self {
        Self {
            max_attempts,
            inner: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Whether `key` has used up its attempts for the current window. A window
    /// that has elapsed is reset (and the key forgotten) on the way through.
    fn is_locked(&self, key: &str) -> bool {
        let key = throttle_key(key);
        let mut map = self.inner.lock().expect("throttle lock poisoned");
        match map.get(key) {
            Some(slot) => {
                if slot.started.elapsed() > LOGIN_WINDOW {
                    map.remove(key);
                    false
                } else {
                    slot.count >= self.max_attempts
                }
            }
            None => false,
        }
    }

    /// Note one failed attempt for `key`, starting a fresh window if the last
    /// one has elapsed.
    fn note_failure(&self, key: &str) {
        let _ = self.reserve_inner(key, false);
    }

    /// Check and count one attempt atomically, before the expensive check runs,
    /// so parallel requests cannot all slip past the budget. Refund on success.
    fn try_reserve(&self, key: &str) -> Reserve {
        self.reserve_inner(key, true)
    }

    fn reserve_inner(&self, key: &str, gate: bool) -> Reserve {
        let key = throttle_key(key);
        let mut map = self.inner.lock().expect("throttle lock poisoned");
        // A flood of distinct keys (made-up usernames) must not grow the map
        // without bound; sweep what has expired and, still at the cap, skip an
        // unknown fresh key instead of evicting a live one.
        if map.len() >= MAX_THROTTLE_KEYS {
            let now = Instant::now();
            map.retain(|_, slot| now.duration_since(slot.started) < LOGIN_WINDOW);
            if map.len() >= MAX_THROTTLE_KEYS && !map.contains_key(key) {
                return Reserve::Counted;
            }
        }
        let slot = map
            .entry(key.to_owned())
            .or_insert_with(ThrottleSlot::fresh);
        if slot.started.elapsed() > LOGIN_WINDOW {
            *slot = ThrottleSlot::fresh();
        }
        if gate && slot.count >= self.max_attempts {
            let first = !slot.noticed;
            slot.noticed = true;
            return Reserve::Locked { first };
        }
        slot.count += 1;
        Reserve::Counted
    }

    /// Give back one reserved attempt (the check it guarded succeeded).
    fn refund(&self, key: &str) {
        let key = throttle_key(key);
        let mut map = self.inner.lock().expect("throttle lock poisoned");
        if let Some(slot) = map.get_mut(key) {
            slot.count = slot.count.saturating_sub(1);
        }
    }

    /// Forget a key's attempts after a successful sign-in.
    fn clear(&self, key: &str) {
        self.inner
            .lock()
            .expect("throttle lock poisoned")
            .remove(throttle_key(key));
    }
}

#[derive(RustEmbed)]
#[folder = "ui/dist/"]
struct Assets;

/// A closure the binary supplies to rebuild the live DoT/DoH and module web TLS
/// configs after a certificate is renewed or regenerated, so the change is
/// served without a restart.
type CertReload = Arc<dyn Fn() + Send + Sync>;

/// What the API handlers share: the query log, the editable configuration, the
/// blocking engine (to explain why a name was blocked), the account list and
/// the live session table. Each handler extracts just the piece it needs via
/// [`FromRef`].
#[derive(Clone)]
struct AppState {
    store: Store,
    config: ConfigStore,
    blocker: Arc<Blocker>,
    lists: ListStore,
    rewrites: RewriteStore,
    clients: ClientStore,
    schedules: ScheduleStore,
    cache: DnsCache,
    /// Live-Upstream-Pool (Bootstrap beim Upstream-Test).
    upstreams: justdns_dns::router::SharedRouter,
    /// Kurzzeit-Cache der Privacy-Auswertungen.
    privacy_cache: Arc<PrivacyCache>,
    users: UserStore,
    sessions: SessionStore,
    /// In-flight OIDC authorization states (state param → pending).
    oidc_states: Arc<oidc_web::OidcStateStore>,
    /// The append-only security audit log (logins, account and settings changes).
    audit: AuditStore,
    /// Soft rate limiter for the login and second-factor endpoints, so a stolen
    /// password cannot be paired with a brute-forced TOTP or recovery code.
    throttle: LoginThrottle,
    /// Soft rate limiter for failed peer-auth attempts, so the shared sync key —
    /// which alone unlocks the credential-bearing peer snapshot — cannot be
    /// brute-forced against the peer API at line rate.
    peer_auth_throttle: LoginThrottle,
    /// Per-address budget for the unauthenticated login endpoints, so scripted
    /// guessing cannot hide behind ever-fresh usernames (the per-username
    /// throttle above never bites those).
    ip_throttle: LoginThrottle,
    /// Failed API-token attempts per source address.
    token_throttle: LoginThrottle,
    /// Last use per API token, in memory only.
    token_seen: api_tokens::TokenSeen,
    /// Mark the session cookie `Secure`. Off by default, because the dashboard
    /// is commonly served over plain HTTP on a LAN; set for installs that put
    /// HTTPS in front (a certificate of their own or a reverse proxy).
    cookie_secure: bool,
    /// The shared certificate store backing DoT/DoH and the module web server. `None`
    /// when TLS could not be prepared at startup, in which case the `/api/certs`
    /// and `/api/tls` endpoints report it as unavailable rather than failing.
    certs: Option<Arc<CertStore>>,
    /// Rebuilds the live DoT/DoH and module web TLS configs from the current
    /// selections, so a renewed or regenerated certificate is served at once.
    /// Supplied by the binary; `None` in tests and when TLS is unavailable.
    cert_reload: Option<CertReload>,
    /// The ports the DoT and DoH listeners bind, so the UI can show copy-ready
    /// endpoint addresses. Taken from the binary's configuration.
    dot_port: u16,
    doh_port: u16,
    /// The bounded ring of recent diagnostic log events, shown on the System page.
    logs: LogBuffer,
    /// Live runtime state (uptime, listener and feed status) for the health and
    /// diagnostics endpoints.
    status: Arc<RuntimeStatus>,
    /// Runtime control over the global log verbosity, so an admin can raise it to
    /// debug/trace temporarily from the System page. Not persisted — a restart
    /// returns to the shipping default.
    log_level: Arc<LogLevelControl>,
    /// The bearer token that guards `GET /metrics`. `None` disables the endpoint
    /// entirely (it answers 404); when set, a scraper must present it.
    metrics_token: Option<Arc<str>>,
    /// Checks GitHub for newer releases and mediates the on-disk update protocol
    /// the updater sidecar watches. Shared so the background checker and the API
    /// handlers see the same cache.
    update: Arc<UpdateChecker>,
    /// High-availability sync: this node's identity, pairing state and ledger.
    /// Shared so the background sync loop, the peer endpoints and the management
    /// API all see the same state. Off (and inert) until the user enables it.
    ha: Arc<ha::Ha>,
    vip: Arc<vip::VipManager>,
    /// Node master key. Seals the pre-update backup when no password is given.
    sealer: justdns_secret::Sealer,
    /// Generated summary reports, persisted on the data volume. The scheduler
    /// thread writes into it; the `/api/reports` handlers read from it.
    reports: ReportStore,
    /// Live progress of a cluster-wide rolling update, driven from the primary
    /// node. Shared so the orchestrator thread writes it and the status endpoint
    /// reads it. Idle until an admin starts one; node-local and not persisted (a
    /// restart — including the primary's own update at the end — resets it).
    cluster_update: Arc<Mutex<ClusterUpdate>>,
    /// Ein Protokoll-Export zur Zeit.
    export_busy: Arc<std::sync::atomic::AtomicBool>,
    /// Startzeiten der Exporte je Benutzer, fuer die Drosselung.
    export_starts: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
    /// Letzter Kontakt je Peer (Version, Absender), für das Cluster-Update.
    peer_seen: Arc<Mutex<HashMap<String, PeerSeen>>>,
    /// Offline GeoIP databases for enriching answer addresses with their country
    /// and network (ASN) on the read path. `None` when no database is present, in
    /// which case the log and privacy views simply carry no geo data. Node-local:
    /// the database paths come from the binary's environment, never the synced
    /// settings, so a bring-your-own path on one node never leaks to the cluster.
    geo: Option<Arc<GeoDb>>,
    /// Swappable GeoDb holder for live-reload and status API.
    geo_holder: Option<Arc<justdns_geoip::GeoDbHolder>>,
    /// Runtime outputs of the opt-in Privacy module (the chaff log and its
    /// counters). Inert until an admin enables the module in settings; the
    /// background generator reads the live switch from the config, so this holds
    /// only what the API reads back, never the on/off state itself.
    privacy: privacy_module::PrivacyRuntime,
    /// Conditional Forwarding table and PTR name cache, shared with the pipeline.
    forwarder: Arc<justdns_dns::forward::Forwarder>,
    /// Per-session budget for the forwarding test endpoint.
    forward_tests: forwarding::TestLimiter,
    /// JustHome portals.
    home: Arc<home::HomeService>,
    /// JustPort short names.
    port: Arc<justport::PortService>,
    /// JustZone zones.
    zones: Arc<justzone::ZoneService>,
    /// JustConnect hosts, credentials, sessions.
    connect: Arc<connect::ConnectService>,
    /// JustACME providers, orders, renewal.
    acme: Arc<justacme::AcmeService>,
    /// JustDHCP server, leases, config.
    dhcp: Arc<justdns_dhcp::DhcpService>,
    /// JustSpeed periodic speed tests.
    speed: Arc<justspeed::SpeedService>,
    /// Signed remember-me tokens (30d device cookie).
    remember_key: Arc<justdns_auth::remember::RememberKey>,
    /// Dashboard HTTPS listener state.
    web_https: Arc<web_https::WebHttps>,
    /// Port des HTTP-Listeners, fuer den Proxy-Hinweis in der Oberflaeche.
    web_port: u16,
    /// Short-lived cache for `/api/stats/clock`.
    clock_cache: clock::ClockCache,
}

impl FromRef<AppState> for Arc<PrivacyCache> {
    fn from_ref(state: &AppState) -> Self {
        state.privacy_cache.clone()
    }
}

impl FromRef<AppState> for Store {
    fn from_ref(state: &AppState) -> Self {
        state.store.clone()
    }
}

impl FromRef<AppState> for Arc<justdns_dns::forward::Forwarder> {
    fn from_ref(state: &AppState) -> Self {
        state.forwarder.clone()
    }
}

impl FromRef<AppState> for ConfigStore {
    fn from_ref(state: &AppState) -> Self {
        state.config.clone()
    }
}

impl FromRef<AppState> for Arc<Blocker> {
    fn from_ref(state: &AppState) -> Self {
        state.blocker.clone()
    }
}

impl FromRef<AppState> for ListStore {
    fn from_ref(state: &AppState) -> Self {
        state.lists.clone()
    }
}

impl FromRef<AppState> for RewriteStore {
    fn from_ref(state: &AppState) -> Self {
        state.rewrites.clone()
    }
}

impl FromRef<AppState> for ClientStore {
    fn from_ref(state: &AppState) -> Self {
        state.clients.clone()
    }
}

impl FromRef<AppState> for ScheduleStore {
    fn from_ref(state: &AppState) -> Self {
        state.schedules.clone()
    }
}

impl FromRef<AppState> for DnsCache {
    fn from_ref(state: &AppState) -> Self {
        state.cache.clone()
    }
}

impl FromRef<AppState> for UserStore {
    fn from_ref(state: &AppState) -> Self {
        state.users.clone()
    }
}

impl FromRef<AppState> for SessionStore {
    fn from_ref(state: &AppState) -> Self {
        state.sessions.clone()
    }
}

impl FromRef<AppState> for AuditStore {
    fn from_ref(state: &AppState) -> Self {
        state.audit.clone()
    }
}

impl FromRef<AppState> for LogBuffer {
    fn from_ref(state: &AppState) -> Self {
        state.logs.clone()
    }
}

impl FromRef<AppState> for Arc<RuntimeStatus> {
    fn from_ref(state: &AppState) -> Self {
        state.status.clone()
    }
}

impl FromRef<AppState> for Arc<LogLevelControl> {
    fn from_ref(state: &AppState) -> Self {
        state.log_level.clone()
    }
}

impl FromRef<AppState> for Arc<UpdateChecker> {
    fn from_ref(state: &AppState) -> Self {
        state.update.clone()
    }
}

impl FromRef<AppState> for ReportStore {
    fn from_ref(state: &AppState) -> Self {
        state.reports.clone()
    }
}

impl FromRef<AppState> for Option<Arc<GeoDb>> {
    fn from_ref(state: &AppState) -> Self {
        state.geo.clone()
    }
}

impl FromRef<AppState> for Option<Arc<justdns_geoip::GeoDbHolder>> {
    fn from_ref(state: &AppState) -> Self {
        state.geo_holder.clone()
    }
}

/// Bind `addr` and serve the API and embedded UI until the listener fails.
///
/// This is the web layer's composition root: it takes each shared store the
/// handlers need as its own argument, so the list is long by nature.
#[allow(clippy::too_many_arguments)]
pub async fn serve(
    addr: SocketAddr,
    store: Store,
    config: ConfigStore,
    blocker: Arc<Blocker>,
    lists: ListStore,
    rewrites: RewriteStore,
    clients: ClientStore,
    schedules: ScheduleStore,
    cache: DnsCache,
    users: UserStore,
    sessions: SessionStore,
    audit: AuditStore,
    reports_path: std::path::PathBuf,
    certs: Option<Arc<CertStore>>,
    cert_reload: Option<CertReload>,
    dot_port: u16,
    doh_port: u16,
    logs: LogBuffer,
    status: Arc<RuntimeStatus>,
    log_level: Arc<LogLevelControl>,
    metrics_token: Option<Arc<str>>,
    geo: Option<Arc<GeoDb>>,
    geo_holder: Option<Arc<justdns_geoip::GeoDbHolder>>,
    resolver: justdns_dns::router::SharedRouter,
    forwarder: Arc<justdns_dns::forward::Forwarder>,
    // Seals the secret-bearing state files the web layer owns itself: ha.json,
    // which carries the cluster sync key. The same machine key the binary
    // already uses for the account and settings stores.
    sealer: justdns_secret::Sealer,
    home: Arc<home::HomeService>,
    port: Arc<justport::PortService>,
    zones: Arc<justzone::ZoneService>,
    connect: Arc<connect::ConnectService>,
    acme: Arc<justacme::AcmeService>,
    dhcp: Arc<justdns_dhcp::DhcpService>,
    speed: Arc<justspeed::SpeedService>,
    web_https_addr: SocketAddr,
) -> std::io::Result<()> {
    // The update checker reads GitHub (public tags) and mediates the on-disk
    // protocol the updater sidecar watches. The periodic check runs on its own
    // thread because the HTTP client is blocking; it is gated on the live setting,
    // so turning update checks off stops the outbound calls without a restart.
    let update = Arc::new(UpdateChecker::from_env(status.version()));
    {
        let update = update.clone();
        let config = config.clone();
        liveness::spawn_supervised("update-check", None, move || {
            std::thread::sleep(Duration::from_secs(15));
            move || {
                if config.get().update_checks {
                    update.refresh();
                }
                // Half an hour: frequent enough that an update surfaces on its
                // own, sparse enough that the unauthenticated GitHub endpoint
                // stays well below its rate limit.
                std::thread::sleep(Duration::from_secs(30 * 60));
            }
        });
    }

    // High-availability sync. The manager loads its node-local state from
    // `<data>/ha.json`; it is inert until the user enables HA and pairs a peer.
    // The state file carries the sync key, so it is sealed at rest like the
    // other secret-bearing files.
    let ha = Arc::new(ha::Ha::from_env(status.version(), sealer.clone()));

    // Generated summary reports, loaded from the data volume (empty on first run).
    let reports = ReportStore::load(&reports_path);

    let remember_key = Arc::new(
        justdns_auth::remember::RememberKey::load_or_create(
            update.data_dir().join("remember.key"),
        )?,
    );

    let app_state = AppState {
        store,
        config,
        blocker,
        lists,
        rewrites,
        clients,
        schedules,
        cache,
        upstreams: resolver.clone(),
        privacy_cache: Arc::default(),
        users,
        sessions,
        oidc_states: Arc::new(oidc_web::OidcStateStore::new()),
        audit,
        throttle: LoginThrottle::new(),
        peer_auth_throttle: LoginThrottle::new(),
        ip_throttle: LoginThrottle::with_limit(MAX_IP_LOGIN_ATTEMPTS),
        token_throttle: LoginThrottle::with_limit(MAX_TOKEN_FAILURES),
        token_seen: api_tokens::TokenSeen::default(),
        // Off by default: the dashboard is commonly plain HTTP on a LAN, where
        // a Secure cookie would be dropped. Set JUSTDNS_COOKIE_SECURE=1 when
        // HTTPS is in front (own certificate or reverse proxy).
        cookie_secure: env_flag("JUSTDNS_COOKIE_SECURE"),
        certs,
        cert_reload,
        dot_port,
        doh_port,
        logs,
        status,
        log_level,
        metrics_token,
        update,
        ha,
        vip: Arc::new(vip::VipManager::new()),
        sealer,
        reports,
        cluster_update: Arc::new(Mutex::new(ClusterUpdate::default())),
        export_busy: Arc::default(),
        export_starts: Arc::default(),
        peer_seen: Arc::default(),
        geo,
        geo_holder,
        privacy: privacy_module::PrivacyRuntime::new(),
        forwarder,
        forward_tests: forwarding::TestLimiter::default(),
        home,
        port,
        zones,
        connect,
        acme,
        dhcp,
        speed,
        remember_key,
        web_https: web_https::WebHttps::new(web_https_addr.port()),
        web_port: addr.port(),
        clock_cache: clock::ClockCache::default(),
    };
    app_state.web_https.set_marker(
        app_state.update.data_dir().join(WEB_HTTPS_MARKER),
        app_state.config.get().web_https.redirect_http,
    );
    app_state.home.spawn_checks();
    justacme::spawn_renewer(app_state.clone());
    justdhcp::spawn_role_watch(app_state.clone());
    justspeed::spawn_scheduler(app_state.clone());
    justport::spawn_local_ca(app_state.clone());

    // Privacy module: the chaff generator runs for the life of the process but
    // parks on a cheap sleep while the module is off, so a node that never opts
    // in carries no added load. It resolves decoys over the same upstream pool
    // as real traffic (indistinguishable on the wire) while bypassing the
    // pipeline, so the decoys never reach the query log or the counters.
    privacy_module::spawn_chaff_generator(
        app_state.privacy.clone(),
        app_state.config.clone(),
        resolver,
    );
    spawn_graph_worker(
        app_state.privacy.clone(),
        app_state.store.clone(),
        app_state.clients.clone(),
        app_state.config.clone(),
    );

    // Fill the module server IP from this node's own cluster address when the
    // admin left it blank, so a blocked name points at the right node without
    // anyone typing the IP by hand. Node-local and idempotent (see the function).
    autofill_portal_ips(&app_state);

    // The HA sync loop pulls each peer's snapshot, merges it and applies the
    // result — on its own blocking thread, like the update checker. It is gated on
    // HA being enabled with at least one peer, so turning HA off stops all peer
    // traffic without a restart. Each peer is synced independently, so one node
    // being down never blocks the sync among the rest (the mesh stays converged).
    {
        let state = app_state.clone();
        liveness::spawn_supervised("ha-sync", None, move || {
            let interval = state.ha.interval();
            // A short warm-up so the stores and listeners are up before first sync.
            std::thread::sleep(Duration::from_secs(10));
            move || {
                if state.ha.enabled() {
                    sync_mesh(&state);
                    vip_check(&state);
                }
                std::thread::sleep(interval);
            }
        });
    }

    // VIP: eigener 10s-Timer zwischen den Sync-Zyklen
    {
        let state = app_state.clone();
        liveness::spawn_supervised("vip-check", None, move || {
            std::thread::sleep(Duration::from_secs(15));
            move || {
                if state.ha.enabled() {
                    vip_check(&state);
                }
                std::thread::sleep(Duration::from_secs(vip::VIP_CHECK_INTERVAL_SECS));
            }
        });
    }

    // Last sidecar phase into the journal (result of an update that restarted us).
    let _ = app_state.update.progress();

    // Query-log retention. Independent of HA: the durable DuckDB log is pruned to
    // the configured window (`log_retention_days`) so it does not grow without
    // bound. The prune is queued to the store's writer, serialised with the writes
    // so it never races the appender. Runs on its own thread, like the checkers.
    {
        let state = app_state.clone();
        liveness::spawn_supervised("log-prune", None, move || {
            std::thread::sleep(Duration::from_secs(45));
            move || {
                let days = i64::from(state.config.get().log_retention_days.max(1));
                state.store.prune(now_ms() as i64 - days * MS_PER_DAY);
                std::thread::sleep(RETENTION_PRUNE_INTERVAL);
            }
        });
    }

    // Scheduled summary reports. Checks a few times an hour whether a daily or
    // weekly window has come due (in the instance's timezone) and, if so and it
    // is not already stored, generates it. Both cadences are off by default, so
    // this does nothing until the admin turns one on.
    {
        let state = app_state.clone();
        liveness::spawn_supervised("reports", None, move || {
            std::thread::sleep(Duration::from_secs(30));
            move || {
                run_due_reports(&state);
                std::thread::sleep(REPORT_CHECK_INTERVAL);
            }
        });
    }

    // Active notifications. A small evaluator checks a few alert conditions
    // (a node going unreachable, an update available, a certificate nearing
    // expiry, a device's blocked-lookup spike) and posts to the configured
    // webhook. It reads the live config each pass, so it does nothing until the
    // admin turns notifications on — and uses the blocking `ureq` client, so it
    // runs on its own thread like the checkers above. A timed pass covers the
    // polled conditions; a phishing hit also wakes it at once (via the store's
    // alert signal), so that webhook goes out in a moment instead of waiting up
    // to a full interval. Each pass flushes the query log first so the just-
    // recorded hit is already queryable.
    {
        let state = app_state.clone();
        liveness::spawn_supervised("alerts", None, move || {
            let store = state.store.clone();
            let evaluator = notify::AlertEvaluator::new(
                state.config.clone(),
                state.ha.clone(),
                state.update.clone(),
                state.certs.clone(),
                store.clone(),
                state.clients.clone(),
                state.geo.clone(),
            );
            // Let the node settle before the first pass (a nudge can cut it short).
            let mut seen = store.alert_generation();
            store.wait_for_alert(&mut seen, Duration::from_secs(15));
            move || {
                store.flush_blocking();
                evaluator.evaluate();
                store.wait_for_alert(&mut seen, ALERT_CHECK_INTERVAL);
            }
        });
    }

    // Scheduled off-box config backup. Reads the live config each tick, so it does
    // nothing until the admin turns it on; only the primary backs up (a manual run
    // is allowed anywhere). Its own thread like the checkers above.
    backup_sync::spawn_scheduler(app_state.clone());

    // Cron-Scheduler: active script schedules
    let _scheduler = {
        let connect = app_state.connect.clone();
        let audit_store = app_state.audit.clone();
        let data_fn: Arc<dyn Fn() -> Arc<justdns_connect::Data> + Send + Sync> =
            Arc::new(move || connect.store.snapshot());
        let connect2 = app_state.connect.clone();
        let credential_fn: justdns_connect::scheduler::CredentialFn =
            Arc::new(move |cred_id: &str| {
                use justdns_connect::credentials;
                let secret = credentials::secret_for(&connect2.store, &connect2.secrets, cred_id).ok()?;
                match secret {
                    justdns_connect::Secret::Key { ref openssh } => {
                        justdns_connect::keys::load(openssh)
                            .ok()
                            .map(|k| justdns_connect::script_runner::ScriptAuth::Key(Box::new(k)))
                    }
                    justdns_connect::Secret::Password { ref password } => {
                        Some(justdns_connect::script_runner::ScriptAuth::Password(
                            zeroize::Zeroizing::new(password.clone()),
                        ))
                    }
                }
            });
        let audit_fn: justdns_connect::scheduler::AuditFn =
            Arc::new(move |action: &str, detail: &str, _user: &str| {
                let combined = format!("{action}: {detail}");
                let entry = justdns_audit::AuditEntry::success("scheduler", combined);
                journal_audit(&entry);
                let _ = audit_store.record(entry);
            });
        justdns_connect::scheduler::start(
            data_fn,
            app_state.connect.run_history.clone(),
            credential_fn,
            audit_fn,
            justdns_connect::session::is_private_target,
        )
    };

    let app = router(app_state.clone());
    web_https::spawn(app_state.clone(), web_https_addr, app.clone());
    if !web_h3::disabled() {
        web_h3::spawn(app_state, web_https_addr, app.clone());
    }

    let listener = TcpListener::bind(addr).await?;
    info!(%addr, "serving web UI and API");
    // Connection info travels with each request so the login endpoints can
    // budget attempts per source address; the handlers read it softly, so a
    // router driven without it (the test suite) simply opts out.
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
}

/// The Content-Security-Policy served with every response. It is deliberately
/// tight — `default-src 'self'` — with only the exceptions the bundled dashboard
/// actually needs:
/// - `style-src` allows `'unsafe-inline'` because the UI sets inline `style`
///   attributes (e.g. meter-bar widths); scripts carry no such allowance, as the
///   build emits only external, self-hosted modules.
/// - fonts are bundled with the dashboard, so `font-src` stays on `'self'`.
///
/// `frame-ancestors 'none'` blocks clickjacking; `object-src 'none'` and
/// `base-uri 'self'` close off plugin and base-tag tricks.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; \
base-uri 'self'; \
object-src 'none'; \
frame-ancestors 'none'; \
form-action 'self'; \
script-src 'self'; \
style-src 'self' 'unsafe-inline'; \
font-src 'self'; \
img-src 'self' data: blob:; \
connect-src 'self'; \
worker-src 'self'; \
manifest-src 'self'";

/// Attach the invisible browser-hardening headers to every response: a strict
/// Content-Security-Policy, plus anti-sniffing, anti-clickjacking, a tight
/// referrer policy and a locked-down permissions policy. On by default, nothing
/// to configure. No `Strict-Transport-Security` yet — the dashboard is commonly
/// reached over plain HTTP, and HSTS there would be a foot-gun; it belongs with
/// serving the dashboard over HTTPS by default.
///
/// Also the cross-site request guard ([`cross_site_rejection`]) and
/// `Cache-Control: no-store` on every API response (some carry secrets: MFA
/// setup, admin settings, backups).
async fn security_headers(request: Request, next: Next) -> Response {
    let is_api = request.uri().path().starts_with("/api/");
    let mut response = match cross_site_rejection(&request) {
        Some(rejected) => rejected,
        None => next.run(request).await,
    };
    let headers = response.headers_mut();
    if is_api && !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
    }
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        header::HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::X_FRAME_OPTIONS,
        header::HeaderValue::from_static("DENY"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        header::HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::HeaderName::from_static("permissions-policy"),
        header::HeaderValue::from_static(
            "camera=(), microphone=(), geolocation=(), browsing-topics=(), interest-cohort=()",
        ),
    );
    response
}

/// CSRF guard for state-changing `/api/` requests (login and setup included).
/// Refused when the browser says the request is cross-site: `Sec-Fetch-Site`
/// other than `same-origin`/`none`, or (older browsers, no `Sec-Fetch-Site`) an
/// `Origin` that matches neither `Host` nor `X-Forwarded-Host`. Requests without
/// either header (curl, scripts, HA peers with `X-Ha-Auth`) pass: a browser
/// always sends one of them on a cross-site write.
fn cross_site_rejection(request: &Request) -> Option<Response> {
    if matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) || !request.uri().path().starts_with("/api/")
    {
        return None;
    }
    let headers = request.headers();
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let refused = if let Some(site) = headers.get("sec-fetch-site") {
        !matches!(site.to_str(), Ok("same-origin" | "none"))
    } else if let Some(origin) = headers.get(header::ORIGIN) {
        let origin_host = origin
            .to_str()
            .ok()
            .and_then(|o| o.split_once("://"))
            .map(|(_, rest)| rest.trim_end_matches('/'));
        let matches_host = |candidate: Option<&str>| {
            candidate.is_some_and(|h| origin_host.is_some_and(|o| o.eq_ignore_ascii_case(h.trim())))
        };
        let authority = request.uri().authority().map(|a| a.as_str());
        let forwarded = text("x-forwarded-host").and_then(|v| v.split(',').next());
        !(matches_host(text("host")) || matches_host(authority) || matches_host(forwarded))
    } else {
        false
    };
    refused.then(|| {
        (
            StatusCode::FORBIDDEN,
            "cross-site request refused".to_owned(),
        )
            .into_response()
    })
}

/// Seitenanalyse: runtime only, so writable on followers too.
const PAGE_CAPTURE_PATH: &str = "/api/diag/page-capture";
/// Opening an SSH session writes nothing shared, so followers allow it.
const CONNECT_SESSIONS_PATH: &str = "/api/connect/sessions";
/// Reachability checks only read.
const CONNECT_PROBE_PATH: &str = "/api/connect/probe";
const CONNECT_UNLOCK_PATH: &str = "/api/connect/unlock";
/// Browser error reports; any signed-in user, node-local (follower too).
const CLIENT_ERRORS_PATH: &str = "/api/diag/client-errors";
/// Node-local debug window.
const REPRODUCE_PATH: &str = "/api/support/reproduce";
/// Probleme quittieren: Journal ist node-lokal.
const PROBLEM_ACK_PATH: &str = "/api/support/problems/ack";

/// Read-only forwarding test: open to viewers and on followers.
const FORWARD_TEST_PATH: &str = "/api/forwarding/test";

fn router(state: AppState) -> Router {
    // The data API sits behind a login guard. The auth endpoints and the static
    // UI (so the login screen itself can load) stay public.
    let protected = Router::new()
        .route("/api/stats", get(stats))
        .route("/api/stats/day", get(stats_day))
        .route("/api/stats/top-domains", get(top_domains))
        .route("/api/stats/resolvers", get(resolvers))
        .route("/api/stats/clock", get(clock::stats_clock))
        .route("/api/stats/range", get(clock::stats_range))
        .route(
            "/api/stats/window-figures",
            get(clock::stats_window_figures),
        )
        .route("/api/stats/query-types", get(clock::stats_query_types))
        .route("/api/stats/block-reasons", get(clock::stats_block_reasons))
        .route("/api/cluster/stats", get(clock::cluster_stats))
        .route("/api/cluster/health", get(node_health::cluster_health))
        .route("/api/integration", get(integration::summary))
        .route("/api/activity", get(activity))
        .route("/api/queries", get(queries))
        .route("/api/queries/history", get(queries_history))
        .route("/api/queries/export", get(log_export::export))
        .route("/api/queries/purge", post(log_purge::purge))
        .route("/api/queries/trace", get(query_trace))
        .route("/api/privacy/trackers", get(privacy_trackers))
        .route("/api/privacy/networks", get(privacy_networks))
        .route("/api/privacy/block", post(privacy_block))
        .route("/api/privacy/graph", get(privacy_graph))
        .route("/api/privacy/chaff", get(privacy_chaff))
        .route("/api/nodes", get(nodes))
        .route("/api/dnssec", get(dnssec))
        .route("/api/phishing/brands", get(phishing_brands))
        .route("/api/justgeo/status", get(justgeo_status))
        .route("/api/justgeo/reload", post(justgeo_reload))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/forwarding", get(forwarding::get_forwarding))
        .route("/api/forwarding/rules", post(forwarding::create_rule))
        .route(
            "/api/forwarding/rules/{id}",
            put(forwarding::update_rule).delete(forwarding::delete_rule),
        )
        .route("/api/forwarding/templates", get(forwarding::get_templates))
        .route(FORWARD_TEST_PATH, post(forwarding::test_rule))
        .route("/api/acme", get(justacme::get_view))
        .route("/api/acme/settings", put(justacme::put_settings))
        .route("/api/acme/providers", post(justacme::create_provider))
        .route(
            "/api/acme/providers/{id}",
            put(justacme::update_provider).delete(justacme::delete_provider),
        )
        .route(
            "/api/acme/providers/{id}/test",
            post(justacme::test_provider),
        )
        .route("/api/acme/orders", post(justacme::create_order))
        .route(
            "/api/acme/orders/{id}",
            put(justacme::update_order).delete(justacme::delete_order),
        )
        .route("/api/acme/orders/{id}/issue", post(justacme::issue_now))
        .route(
            "/api/acme/accounts/{ca}/check",
            post(justacme::check_account),
        )
        .route("/api/acme/request", post(justacme::request_cert))
        .route("/api/cert-options", get(justacme::get_cert_options))
        .route("/api/dhcp", get(justdhcp::get_view))
        .route("/api/dhcp/config", put(justdhcp::put_config))
        .route("/api/dhcp/pools", post(justdhcp::create_pool))
        .route("/api/dhcp/pools/{id}", put(justdhcp::update_pool).delete(justdhcp::delete_pool))
        .route("/api/dhcp/leases", get(justdhcp::get_leases))
        .route("/api/dhcp/leases/export", get(justdhcp::export_leases))
        .route("/api/dhcp/leases/{mac}", delete(justdhcp::delete_lease))
        .route("/api/dhcp/leases/{mac}/static", post(justdhcp::convert_to_static))
        .route("/api/dhcp/static", post(justdhcp::create_static))
        .route("/api/dhcp/static/{mac}", put(justdhcp::update_static).delete(justdhcp::delete_static))
        .route("/api/dhcp/events", get(justdhcp::get_events))
        .route("/api/speed/config", get(justspeed::get_config).put(justspeed::put_config))
        .route("/api/speed/run", post(justspeed::run_test))
        .route("/api/speed/progress", get(justspeed::get_progress))
        .route("/api/speed/results", get(justspeed::get_results))
        .route("/api/speed/results/latest", get(justspeed::get_latest))
        .route("/api/speed/stats", get(justspeed::get_stats))
        .route("/api/speed/consent", post(justspeed::post_consent))
        // Die Datei-Wege nehmen ein Archiv in base64, darum ein eigener
        // Koerper-Rahmen statt der 2 MB des Vorgabewerts.
        .route(
            "/api/import/probe",
            post(import::probe).layer(DefaultBodyLimit::max(import::MAX_BODY)),
        )
        .route(
            "/api/import/analyze",
            post(import::analyze).layer(DefaultBodyLimit::max(import::MAX_BODY)),
        )
        .route(
            "/api/import/apply",
            post(import::apply).layer(DefaultBodyLimit::max(import::MAX_BODY)),
        )
        .route("/api/import/report/{id}", get(import::download))
        .route("/api/justzone", get(justzone::get_zones))
        .route("/api/justzone/test", get(justzone::test_name))
        .route("/api/justzone/zones", post(justzone::create_zone))
        .route(
            "/api/justzone/zones/{name}",
            put(justzone::update_zone).delete(justzone::delete_zone),
        )
        .route("/api/justport", get(justport::get_port))
        .route("/api/justport/status", get(justport::get_status))
        .route("/api/justport/access-log", get(justport::get_access_log))
        .route("/api/justport/local-ca", get(justport::get_local_ca))
        .route("/api/justport/local-ca/rotate", post(justport::rotate_local_ca))
        .route(
            "/api/justport/local-ca/{file}",
            get(justport::download_local_ca),
        )
        .route("/api/justport/entries", post(justport::create_entry))
        .route(
            "/api/justport/entries/{name}",
            put(justport::update_entry).delete(justport::delete_entry),
        )
        .route("/api/connect", get(connect::get_view))
        .route("/api/connect/folders", post(connect::create_folder))
        .route(
            "/api/connect/folders/{id}",
            put(connect::update_folder).delete(connect::delete_folder),
        )
        .route("/api/connect/hosts", post(connect::create_host))
        .route(
            "/api/connect/hosts/{id}",
            put(connect::update_host).delete(connect::delete_host),
        )
        .route(
            "/api/connect/hosts/{id}/forget-key",
            post(connect::forget_host_key),
        )
        .route("/api/connect/credentials", post(connect::create_credential))
        .route(
            "/api/connect/credentials/{id}",
            put(connect::update_credential).delete(connect::delete_credential),
        )
        .route(CONNECT_SESSIONS_PATH, post(connect::create_session))
        .route("/api/connect/ws", get(connect::websocket))
        .route("/api/connect/suggestions", get(connect::suggestions))
        .route(CONNECT_PROBE_PATH, post(connect::probe))
        .route(CONNECT_UNLOCK_PATH, post(connect::unlock))
        .route("/api/connect/scripts", get(connect::list_scripts).post(connect::create_script))
        .route(
            "/api/connect/scripts/{id}",
            put(connect::update_script).delete(connect::delete_script),
        )
        .route("/api/connect/scripts/{id}/run", post(connect::run_script))
        .route("/api/connect/scripts/{id}/run/stream", post(connect::run_script_stream))
        .route("/api/connect/hosts/{id}/files", get(connect::sftp_list))
        .route("/api/connect/hosts/{id}/files/download", get(connect::sftp_download))
        .route("/api/connect/hosts/{id}/files/upload", post(connect::sftp_upload))
        .route("/api/connect/hosts/{id}/files/delete", post(connect::sftp_delete))
        .route("/api/connect/hosts/{id}/files/rename", post(connect::sftp_rename))
        .route("/api/connect/hosts/{id}/files/mkdir", post(connect::sftp_mkdir))
        .route("/api/connect/scripts/{id}/runs", get(connect::get_script_runs))
        .route("/api/connect/scripts/{id}/runs/{run_id}", get(connect::get_script_run))
        .route("/api/connect/recordings", get(connect::list_recordings))
        .route(
            "/api/connect/recordings/{filename}",
            get(connect::get_recording).delete(connect::delete_recording),
        )
        .route("/api/home", get(home::get_home))
        .route("/api/home/server", put(home::put_server))
        .route("/api/home/portals", post(home::create_portal))
        .route(
            "/api/home/portals/{id}",
            put(home::update_portal).delete(home::delete_portal),
        )
        .route("/api/home/status", get(home::get_status))
        .route("/api/home/icons", get(home::get_icons))
        .route("/api/home/suggestions", get(home::get_suggestions))
        .route("/api/home/portals/{id}/designer", get(home::designer))
        .route("/api/home/glass.js", get(home::glass_script))
        .route("/api/home/fonts/{name}", get(home::get_font))
        .route("/api/classify", get(classify))
        .route("/api/lists", get(get_lists))
        .route(
            "/api/lists/allow",
            post(add_allow).delete(remove_allow).put(set_allow_note),
        )
        .route(
            "/api/lists/block",
            post(add_block).delete(remove_block).put(set_block_note),
        )
        .route("/api/lists/allow/enabled", put(set_allow_entry_enabled))
        .route("/api/lists/block/enabled", put(set_block_entry_enabled))
        .route("/api/lists/subscriptions", post(add_subscription))
        .route(
            "/api/lists/subscriptions/{id}",
            put(set_subscription_enabled).patch(update_subscription).delete(remove_subscription),
        )
        .route("/api/lists/presets/{key}", put(set_preset))
        .route("/api/lists/custom", post(create_custom_list))
        .route("/api/lists/custom/import", post(import_custom_list))
        .route(
            "/api/lists/custom/{id}",
            put(update_custom_list).delete(delete_custom_list),
        )
        .route("/api/lists/custom/{id}/enabled", put(set_custom_list_enabled))
        .route(
            "/api/lists/custom/{id}/entry",
            post(add_custom_list_entry).delete(remove_custom_list_entry),
        )
        .route("/api/lists/custom/{id}/entry/enabled", put(set_custom_list_entry_enabled))
        .route("/api/lists/custom/{id}/entry/note", put(set_custom_list_entry_note))
        .route("/api/lists/custom/{id}/export", get(export_custom_list))
        .route("/api/lists/custom/{id}/refresh", post(refresh_custom_list))
        .route("/api/lists/custom/subscribe", post(subscribe_custom_list))
        .route("/api/lists/migration/dismiss", post(dismiss_migration_notice))
        .route("/api/lists/refresh", post(refresh_lists))
        .route("/api/lists/simulate", post(simulate_list))
        .route("/api/lists/hits", get(clock::lists_hits))
        .route("/api/services", get(get_services))
        .route("/api/services/{id}", put(set_service))
        .route(
            "/api/rewrites",
            get(get_rewrites)
                .post(set_rewrite)
                .put(edit_rewrite)
                .delete(remove_rewrite),
        )
        .route("/api/rewrites/enabled", put(set_rewrite_enabled))
        .route(
            "/api/aliases",
            post(set_alias).put(edit_alias).delete(remove_alias),
        )
        .route(
            "/api/clients",
            get(get_clients)
                .post(set_client)
                .put(edit_client)
                .delete(remove_client),
        )
        .route(
            "/api/clients/allow",
            post(allow_for_client).delete(remove_client_allow),
        )
        .route("/api/clients/share", get(clock::clients_share))
        .route(
            "/api/groups",
            get(get_groups)
                .post(add_group)
                .put(edit_group)
                .delete(remove_group),
        )
        .route(
            "/api/schedules",
            get(get_schedules)
                .post(add_schedule)
                .put(edit_schedule)
                .delete(remove_schedule),
        )
        .route("/api/notifications/test", post(notifications_test))
        .route("/api/notifications/mail/providers", get(mail_providers))
        .route("/api/tls", get(get_tls).put(put_tls))
        .route("/api/tls/profile/ios", get(download_ios_profile))
        .route("/api/certs", get(list_certs).post(create_cert))
        .route("/api/certs/{id}", delete(delete_cert))
        .route("/api/certs/{id}/renew", post(renew_cert))
        .route("/api/certs/{id}/ca", get(download_cert_ca))
        .route("/api/cache/clear", post(clear_cache))
        .route(
            "/api/blocking/pause",
            get(blocking_pause_state).post(blocking_pause),
        )
        .route("/api/blocking/resume", post(blocking_resume))
        .route("/api/backup", post(export_backup))
        .route("/api/backup/restore", post(restore_backup))
        // Scheduled off-box backup to an SMB/NFS share (admin). Read/update the
        // config, test the connection, or run a backup on demand.
        .route(
            "/api/backup/sync",
            get(get_backup_sync).put(put_backup_sync),
        )
        .route("/api/backup/sync/test", post(test_backup_sync))
        .route("/api/backup/sync/run", post(run_backup_sync))
        // Self-service: a signed-in user manages their own password and MFA.
        .route("/api/account", get(get_account))
        .route("/api/account/password", put(change_own_password))
        .route("/api/account/mfa/begin", post(account_mfa_begin))
        .route("/api/account/mfa/confirm", post(account_mfa_confirm))
        .route("/api/account/mfa/disable", post(account_mfa_disable))
        .route(
            "/api/account/mfa/recovery",
            post(account_mfa_regenerate_recovery),
        )
        .route(
            "/api/account/tokens",
            get(api_tokens::list_own).post(api_tokens::create_own),
        )
        .route("/api/account/tokens/{id}", delete(api_tokens::revoke_own))
        // Administration: the account list and the audit trail (Admin only).
        .route("/api/users", get(get_users).post(add_user))
        .route("/api/users/{username}", delete(delete_user))
        .route("/api/users/{username}/role", put(set_user_role))
        .route("/api/users/{username}/password", put(reset_user_password))
        .route(
            "/api/users/{username}/mfa-required",
            put(set_user_mfa_required),
        )
        .route("/api/users/{username}/mfa", delete(reset_user_mfa))
        .route(
            "/api/users/{username}/tokens",
            get(api_tokens::list_for_user),
        )
        .route(
            "/api/users/{username}/tokens/{id}",
            delete(api_tokens::revoke_for_user),
        )
        .route("/api/auth/oidc/admin/providers", get(oidc_web::oidc_admin_list).put(oidc_web::oidc_admin_set))
        .route("/api/auth/oidc/admin/providers/{id}", delete(oidc_web::oidc_admin_remove))
        .route("/api/audit", get(get_audit))
        .route("/api/audit/csv", get(get_audit_csv))
        // System diagnostics: the operational log ring and the runtime snapshot.
        .route("/api/logs/system", get(system_logs))
        // Raise or lower the live log verbosity (temporary; not persisted).
        .route("/api/logs/level", get(get_log_level).put(set_log_level))
        .route("/api/diag", get(diag))
        .route("/api/support/bundle", get(support::api::download))
        .route("/api/support/status", get(support::api::status))
        .route(PROBLEM_ACK_PATH, post(support::api::acknowledge))
        .route("/api/support/journal", get(support::api::journal_events))
        .route(
            REPRODUCE_PATH,
            get(support::reproduce::get)
                .post(support::reproduce::start)
                .delete(support::reproduce::stop),
        )
        .route(CLIENT_ERRORS_PATH, post(support::client_errors::report))
        // Seitenanalyse: one device, max two minutes, memory only.
        .route(
            "/api/diag/page-capture",
            get(page_capture::get)
                .post(page_capture::start)
                .delete(page_capture::stop),
        )
        // In-app update: check GitHub, trigger a one-click update via the sidecar,
        // and poll progress. The sidecar prunes old images on its own (it keeps
        // the new version and its predecessor), so there is no cleanup endpoint.
        .route("/api/restart", get(restart::info).post(restart::start))
        .route("/api/update", get(get_update).post(start_update))
        .route("/api/update/check", post(check_update))
        .route("/api/update/channel", put(set_update_channel))
        .route("/api/update/status", get(update_status))
        // High-availability management (admin). The peer-to-peer endpoints
        // (`/api/ha/hello`, `/api/ha/snapshot`) carry their own key auth and live
        // in the public router instead.
        .route("/api/ha/status", get(ha_status))
        .route("/api/ha/enable", post(ha_enable))
        .route("/api/ha/key", put(ha_set_key))
        .route("/api/ha/key/generate", post(ha_generate_key))
        .route("/api/ha/key/reveal", post(ha_reveal_key))
        .route("/api/ha/address", put(ha_set_address))
        .route("/api/ha/peers", post(ha_connect).delete(ha_disconnect))
        .route("/api/ha/sync", post(ha_sync_now))
        // Verlauf, Ausfallschutz, Werkzeuge.
        .route("/api/ha/insights", get(ha_tools::insights))
        .route("/api/ha/coverage", get(ha_tools::coverage))
        .route(
            "/api/ha/drill",
            post(ha_tools::drill_start).delete(ha_tools::drill_stop),
        )
        // Designate (or take over as) the primary managing node.
        .route("/api/ha/primary", post(ha_set_primary))
        .route("/api/ha/vip", get(ha_vip_status).put(ha_vip_set))
        .route("/api/ha/vip/node", put(ha_vip_node_set))
        // Read or set a node's own identity fields (name, DoT/DoH hostname,
        // certificate selection, module server addresses) from the managing node — for the
        // local node directly, or a peer over the key-authed channel.
        .route(
            "/api/ha/nodes/{node_id}/config",
            get(ha_node_config_fetch).put(ha_node_config_put),
        )
        // Trigger a one-click update on a node from the managing node.
        .route("/api/ha/nodes/{node_id}/update", post(ha_node_update))
        // Update the whole cluster in order from the primary: followers first (one at
        // a time, each confirmed healthy on the new version), the primary itself last.
        .route(
            "/api/ha/cluster-update",
            post(cluster_update_start).get(cluster_update_status),
        )
        // Scheduled summary reports (admin): list, view, generate now, download.
        .route("/api/reports", get(reports_list))
        .route("/api/reports/run", post(reports_run))
        .route("/api/reports/{id}", get(reports_get))
        .route("/api/reports/{id}/download", get(reports_download))
        .layer(from_fn_with_state(state.clone(), require_auth));

    let public = Router::new()
        // A lightweight, unauthenticated liveness probe for Docker / monitoring.
        .route("/api/health", get(health))
        // Prometheus scrape endpoint. It carries its own bearer-token check (a
        // scraper cannot hold a login session), so it stays outside the auth
        // guard; with no token configured it answers 404.
        .route("/metrics", get(metrics))
        // Machine-to-machine HA endpoints. They authenticate with the shared sync
        // key (a peer holds no login session), so they sit outside the auth guard;
        // they answer 404 until HA is enabled and paired.
        .route("/api/ha/hello", get(ha_hello))
        .route("/api/ha/snapshot", get(ha_snapshot))
        .route("/api/ha/depart", post(ha_depart))
        .route("/api/ha/queries", get(ha_queries))
        .route("/api/ha/queries/purge", post(log_purge::peer_purge))
        .route("/api/ha/audit", get(ha_audit_snapshot))
        // Key-authed peer side of remote node management: the managing node reads
        // or sets this node's identity fields, or triggers its update. Sealed under
        // the shared key, like the snapshot.
        .route(
            "/api/ha/node-config",
            get(ha_node_config_local).post(ha_node_config_apply),
        )
        .route("/api/ha/update", post(ha_remote_update))
        .route("/api/ha/update-check", get(ha_update_check))
        .route("/api/ha/drain", post(ha_tools::peer_drain))
        .route("/api/ha/restart", post(restart::peer_restart))
        .route("/api/ha/peer-support", get(support::api::peer_support))
        .route("/api/auth/state", get(auth_state))
        .route("/api/auth/setup", post(auth_setup))
        .route("/api/auth/login", post(auth_login))
        .route("/api/auth/logout", post(auth_logout))
        // Second step of a login that needs a factor beyond the password.
        .route("/api/auth/mfa", post(auth_mfa))
        .route("/api/auth/enroll/begin", post(auth_enroll_begin))
        .route("/api/auth/enroll/confirm", post(auth_enroll_confirm))
        .route("/api/auth/oidc/providers", get(oidc_web::oidc_providers))
        .route("/api/auth/oidc/{id}/login", get(oidc_web::oidc_login))
        .route("/api/auth/oidc/{id}/callback", get(oidc_web::oidc_callback))
        .fallback(static_handler);

    protected
        .merge(public)
        .layer(from_fn_with_state(state.clone(), web_https::redirect))
        .layer(from_fn(security_headers))
        .with_state(state)
}

/// Who the current request is made by, injected by [`require_auth`] into the
/// request so handlers (and the audit log) can name the actor and check finer
/// permissions. Only ever present on a request that passed the guard.
#[derive(Clone)]
struct Identity {
    username: String,
    role: Role,
}

/// Name des API-Tokens bei Lese-Anfragen per Token, fuer eigene Audit-Eintraege.
#[derive(Clone)]
struct ViaToken(String);

impl<S: Send + Sync> FromRequestParts<S> for Identity {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Identity>()
            .cloned()
            // The guard always inserts this, so its absence is a wiring bug, not
            // an unauthenticated request.
            .ok_or(StatusCode::INTERNAL_SERVER_ERROR)
    }
}

/// The minimum role an endpoint requires, from its method and path. Reads are
/// open to any signed-in user; content changes need Editor; settings, TLS,
/// backups, user management and the audit trail need Admin. Self-service account
/// endpoints are open to the holder (Viewer) and authorise the target inside the
/// handler.
fn required_role(method: &Method, path: &str) -> Role {
    // A user's own account: any signed-in user may reach it; it only ever acts
    // on the caller themselves.
    if path == "/api/account" || path.starts_with("/api/account/") {
        return Role::Viewer;
    }
    // The forwarding test only reads; viewers may run it (rate-limited).
    if path == FORWARD_TEST_PATH || path == CLIENT_ERRORS_PATH {
        return Role::Viewer;
    }
    // JustConnect checks host and folder rights itself.
    if path == "/api/connect" || path.starts_with("/api/connect/") {
        return Role::Viewer;
    }
    // Administration surfaces.
    if path == "/api/users"
        || path.starts_with("/api/users/")
        || path == "/api/audit"
        || path.starts_with("/api/backup")
        || path.starts_with("/api/logs/")
        || path == "/api/diag"
        || path.starts_with("/api/diag/")
        || path.starts_with("/api/update")
        || path.starts_with("/api/restart")
        || path.starts_with("/api/ha")
        || path.starts_with("/api/reports")
        || path.starts_with("/api/certs")
        || path == "/api/acme"
        || path.starts_with("/api/acme/")
        || path.starts_with("/api/notifications")
        || path.starts_with("/api/support")
        || path == "/api/cluster/health"
    {
        return Role::Admin;
    }
    // JustHome decides who may open which portal: an administrator's job.
    let is_write = !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS);
    if path.starts_with("/api/home") && (is_write || path.ends_with("/designer")) {
        return Role::Admin;
    }
    // JustPort names point the network at chosen targets.
    if path.starts_with("/api/justport") && is_write {
        return Role::Admin;
    }
    // Certificate picker of the rewrite and zone dialogs.
    if path == "/api/cert-options" {
        return Role::Editor;
    }
    // JustZone answers names network-wide, CNAME targets unfiltered.
    if path.starts_with("/api/justzone") && is_write {
        return Role::Admin;
    }
    // Uebernahme aus einer Fremdquelle: schreibt Listen und Geraete und spricht
    // eine vom Nutzer genannte Adresse an.
    if path.starts_with("/api/import") {
        return Role::Admin;
    }
    // Server-wide configuration and TLS: reading is fine for anyone, changing is
    // an administrator's job.
    if (path == "/api/settings"
        || path.starts_with("/api/tls")
        || path.starts_with("/api/services")
        // Pausing all blocking disables protection network-wide, so arming or
        // clearing it is an administrator's call; reading the state stays open so
        // the countdown shows for any signed-in user.
        || path.starts_with("/api/blocking"))
        && is_write
    {
        return Role::Admin;
    }
    // Any other change (lists, rewrites, devices, groups, schedules, cache) is an
    // editor's job; anything read-only is open to viewers.
    if is_write { Role::Editor } else { Role::Viewer }
}

/// Guard the data API. A request passes only when its session cookie names a
/// live, fully authenticated session **and** the user's role meets the
/// endpoint's [`required_role`]. A missing or pending session answers 401 (the
/// UI redirects to login); an authenticated user without the role answers 403.
/// The resolved [`Identity`] is attached to the request for the handlers.
async fn require_auth(
    State(state): State<AppState>,
    jar: CookieJar,
    mut request: Request,
    next: Next,
) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let bearer = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.get(..7)
                .filter(|scheme| scheme.eq_ignore_ascii_case("bearer "))
                .map(|_| v[7..].trim().to_owned())
        });
    let mut via_token: Option<String> = None;
    let (username, role) = if let Some(secret) = bearer {
        // API token: session-free, throttled per address on failure.
        let ip = request
            .extensions()
            .get::<axum::extract::connect_info::ConnectInfo<SocketAddr>>()
            .map(|info| info.0.ip());
        let key = format!("token:{}", ip.map(|i| i.to_string()).unwrap_or_default());
        // Valid tokens always pass; only failures count (a stale token on the
        // same host must not lock out the working one).
        let Some(auth) = state.users.authenticate_token(&secret) else {
            if let Reserve::Locked { first } = state.token_throttle.try_reserve(&key) {
                if first {
                    record(
                        &state,
                        AuditEntry::failure("system", "token.auth_failed")
                            .detail(ip.map(|i| i.to_string()).unwrap_or_default()),
                    );
                }
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    "too many failed token attempts",
                )
                    .into_response();
            }
            return StatusCode::UNAUTHORIZED.into_response();
        };
        if api_tokens::blocked_for_token(&method, &path) {
            return (
                StatusCode::FORBIDDEN,
                "account and user management need a signed-in session, not an API token",
            )
                .into_response();
        }
        state.token_seen.touch(&auth.token_id);
        via_token = Some(auth.token_name);
        (auth.username, auth.role)
    } else {
        let Some(username) = jar
            .get(SESSION_COOKIE)
            .and_then(|cookie| state.sessions.username_for(cookie.value()))
        else {
            return StatusCode::UNAUTHORIZED.into_response();
        };
        // The account must still exist (it may have been deleted mid-session).
        let Some(role) = state.users.role_of(&username) else {
            return StatusCode::UNAUTHORIZED.into_response();
        };
        (username, role)
    };

    let needed = required_role(&method, &path);
    if !role.at_least(needed) {
        return StatusCode::FORBIDDEN.into_response();
    }

    // Read-only follower gate: when this node is a read-only follower of the
    // designated primary, refuse writes so the cluster is managed from one place.
    // Only the cluster control plane (`/api/ha`) stays writable, so a follower can
    // still be repaired or take over a dead primary. Account writes are NOT exempt:
    // the authoritative sync replaces the whole user store from the primary every
    // cycle, so a password or MFA change made on a follower would be silently
    // reverted seconds later (and could lock the user out of the credential they
    // just set). Account changes must be made on the primary; reads are never
    // blocked — a follower is a full, viewable dashboard.
    let is_write = !matches!(method, Method::GET | Method::HEAD | Method::OPTIONS);
    let exempt = path == "/api/ha"
        || path.starts_with("/api/ha/")
        || path == "/api/restart"
        || path == FORWARD_TEST_PATH
        || path == PAGE_CAPTURE_PATH
        || path == CONNECT_SESSIONS_PATH
        || path == CONNECT_PROBE_PATH
        || path == CONNECT_UNLOCK_PATH
        || path == CLIENT_ERRORS_PATH
        || path == REPRODUCE_PATH
        || path == PROBLEM_ACK_PATH;
    if is_write && !exempt {
        let role = cluster_role(&state);
        if !role.is_primary {
            let hint = role
                .primary_url
                .map(|url| format!(" Manage the cluster at {url}."))
                .unwrap_or_default();
            return (
                StatusCode::FORBIDDEN,
                format!("this node is a read-only follower of the primary node.{hint}"),
            )
                .into_response();
        }
    }

    let audited = if is_write {
        write_audit::action(&method, &path)
    } else {
        None
    };
    let Some((action, path_target)) = audited else {
        if let Some(name) = via_token {
            request.extensions_mut().insert(ViaToken(name));
        }
        request.extensions_mut().insert(Identity { username, role });
        return next.run(request).await;
    };
    let (mut request, body_target) = match write_audit::peek_target(request).await {
        Ok(peeked) => peeked,
        Err(response) => return response,
    };
    request.extensions_mut().insert(Identity {
        username: username.clone(),
        role,
    });
    let response = next.run(request).await;
    let token_note = via_token.map(|name| format!("API token \"{name}\""));
    let entry = match (write_audit::failure_note(response.status()), token_note) {
        (None, None) => AuditEntry::success(&username, action),
        (None, Some(token)) => AuditEntry::success(&username, action).detail(token),
        (Some(note), None) => AuditEntry::failure(&username, action).detail(note),
        (Some(note), Some(token)) => {
            AuditEntry::failure(&username, action).detail(format!("{note}; {token}"))
        }
    };
    let entry = match path_target.or(body_target) {
        Some(target) => entry.target(target),
        None => entry,
    };
    record(&state, entry);
    response
}

/// `true` when the request reached us over HTTPS, either directly or through a
/// reverse proxy that sets X-Forwarded-Proto.
fn is_https(https: &Option<axum::Extension<web_https::ViaHttps>>, headers: &HeaderMap) -> bool {
    https.is_some()
        || headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("https"))
}

/// Build the session cookie carrying `token`. Short-lived cookies are session
/// cookies in the browser; the server-side expiry is what really bounds a login.
fn session_cookie(token: String, secure: bool) -> Cookie<'static> {
    let mut cookie = Cookie::new(SESSION_COOKIE, token);
    cookie.set_http_only(true);
    cookie.set_same_site(SameSite::Strict);
    cookie.set_path("/");
    // Only set for installs that serve the dashboard over HTTPS; over plain
    // HTTP a Secure cookie would be silently dropped by the browser.
    if secure {
        cookie.set_secure(true);
    }
    cookie
}

/// Build the remember-me cookie (30 days, persistent).
fn remember_cookie(token: String, secure: bool) -> Cookie<'static> {
    let mut cookie = Cookie::new(REMEMBER_COOKIE, token);
    cookie.set_http_only(true);
    cookie.set_same_site(SameSite::Strict);
    cookie.set_path("/");
    cookie.set_max_age(time::Duration::seconds(
        justdns_auth::remember::REMEMBER_TTL_SECS as i64,
    ));
    if secure {
        cookie.set_secure(true);
    }
    cookie
}

/// Loeschhinweis fuer ein Cookie. Pfad und Flags muessen zum gesetzten Cookie
/// passen, sonst behaelt der Browser es.
fn forget_cookie(name: &'static str, secure: bool) -> Cookie<'static> {
    let mut cookie = Cookie::new(name, "");
    cookie.set_http_only(true);
    cookie.set_same_site(SameSite::Strict);
    cookie.set_path("/");
    cookie.set_max_age(time::Duration::ZERO);
    if secure {
        cookie.set_secure(true);
    }
    cookie
}

/// Loeschhinweise je Name doppelt: mit und ohne Secure.
fn forget_cookie_headers(
    names: &[&'static str],
) -> axum::response::AppendHeaders<Vec<(header::HeaderName, String)>> {
    let mut lines = Vec::with_capacity(names.len() * 2);
    for name in names {
        for secure in [true, false] {
            lines.push((header::SET_COOKIE, forget_cookie(name, secure).to_string()));
        }
    }
    axum::response::AppendHeaders(lines)
}

/// Whether the box has an admin yet, and who (if anyone) the caller is logged in
/// as. The UI reads this on load to choose between first-run setup, the login
/// screen and the dashboard.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthState {
    configured: bool,
    authenticated: bool,
    username: Option<String>,
    /// The signed-in user's role, so the UI can hide what they cannot use.
    /// `None` when not signed in.
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<Role>,
    /// `true` when this node may be edited (it is the primary, or no primary is
    /// designated). `false` on a read-only follower, so the whole UI can switch to
    /// read-only in one place.
    is_primary: bool,
    /// Where to manage the cluster — the primary node's URL — shown to a follower.
    #[serde(skip_serializing_if = "Option::is_none")]
    primary_url: Option<String>,
}

async fn auth_state(
    State(state): State<AppState>,
    https: Option<axum::Extension<web_https::ViaHttps>>,
    headers: HeaderMap,
    jar: CookieJar,
) -> impl IntoResponse {
    let secure = state.cookie_secure || is_https(&https, &headers);
    let mut forget: &[&'static str] = &[];
    let mut username = jar
        .get(SESSION_COOKIE)
        .and_then(|cookie| state.sessions.username_for(cookie.value()));

    // Kein aktive Session, aber Remember-Cookie: Token pruefen, neue Session.
    let mut jar = jar;
    if username.is_none() {
        if let Some(cookie) = jar.get(REMEMBER_COOKIE) {
            let users = state.users.clone();
            if let Some(name) = state.remember_key.verify(cookie.value(), |u| {
                users.password_hash_of(u)
            }) {
                // Portal-Konten nicht automatisch einloggen.
                if state.users.role_of(&name) != Some(Role::Portal) {
                    let token = state.sessions.create(&name);
                    jar = jar.add(session_cookie(token, secure));
                    username = Some(name);
                }
            } else {
                // Ungueltiges Remember-Cookie beim Browser entfernen.
                forget = &[REMEMBER_COOKIE];
            }
        }
    }

    let role = username
        .as_deref()
        .and_then(|name| state.users.role_of(name));
    let cluster = cluster_role(&state);
    let authenticated = username.is_some();
    (
        jar,
        forget_cookie_headers(forget),
        Json(AuthState {
            configured: state.users.is_configured(),
            authenticated,
            username,
            role,
            is_primary: cluster.is_primary,
            primary_url: if authenticated {
                cluster.primary_url
            } else {
                None
            },
        }),
    )
}

#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
    #[serde(default)]
    remember: bool,
}

/// Where a login stands after a step. `authenticated` means done; `mfa` means
/// the user must post a code to `/api/auth/mfa`; `enroll` means MFA is required
/// for them and they must set it up via `/api/auth/enroll/*` before access.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum LoginStatus {
    Authenticated,
    Mfa,
    Enroll,
}

/// What a login step returns: who, and whether another step is needed.
#[derive(Serialize)]
struct LoginResponse {
    username: String,
    status: LoginStatus,
}

/// A body carrying a single code (a TOTP or a recovery code).
#[derive(Deserialize)]
struct CodeBody {
    code: String,
}

/// The one-time secret material shown to the user while enrolling in MFA. The
/// recovery codes and the secret are shown only here, once; only hashes and the
/// secret-for-verification are kept server-side.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MfaSetupPayload {
    secret: String,
    otpauth_uri: String,
    qr_svg: String,
    recovery_codes: Vec<String>,
}

/// Settings paths that differ between `before` and `after`, one level deep
/// (`phishing.enabled`). A changed boolean carries its new value; other values
/// are left out, since some fields are secrets. Runtime status of the
/// auto-backup is skipped.
fn changed_settings_fields(before: &Settings, after: &Settings) -> Vec<String> {
    let (Ok(serde_json::Value::Object(old)), Ok(serde_json::Value::Object(new))) =
        (serde_json::to_value(before), serde_json::to_value(after))
    else {
        return Vec::new();
    };
    let describe = |path: String, value: &serde_json::Value| match value {
        serde_json::Value::Bool(on) => format!("{path}={on}"),
        _ => path,
    };
    let mut changed = Vec::new();
    for (key, value) in &new {
        let previous = old.get(key);
        if previous == Some(value) {
            continue;
        }
        match (previous, value) {
            (Some(serde_json::Value::Object(a)), serde_json::Value::Object(b)) => {
                for (sub, sub_value) in b {
                    if key == "backupSync" && sub.starts_with("last") {
                        continue;
                    }
                    if a.get(sub) != Some(sub_value) {
                        changed.push(describe(format!("{key}.{sub}"), sub_value));
                    }
                }
                for sub in a.keys().filter(|sub| !b.contains_key(*sub)) {
                    changed.push(format!("{key}.{sub}"));
                }
            }
            _ => changed.push(describe(key.clone(), value)),
        }
    }
    changed
}

/// The changed field list for an audit detail, shortened to fit the field limit.
fn audit_fields(changed: &[String]) -> String {
    let limit = justdns_audit::MAX_FIELD_CHARS;
    let mut out = String::new();
    for (index, field) in changed.iter().enumerate() {
        let rest = changed.len() - index;
        let sep = if out.is_empty() { "" } else { ", " };
        let suffix = if rest > 1 {
            format!(" +{}", rest - 1)
        } else {
            String::new()
        };
        if out.chars().count() + sep.len() + field.chars().count() + suffix.len() > limit {
            out.push_str(&format!(" +{rest}"));
            return out;
        }
        out.push_str(sep);
        out.push_str(field);
    }
    out
}

/// Record an audit entry, ignoring a disk-write failure (the running instance
/// stays consistent; a lost line is not worth failing the request over).
fn record(state: &AppState, entry: AuditEntry) {
    let entry = stamp_node_id(state, entry);
    journal_audit(&entry);
    let _ = state.audit.record(entry);
}

fn stamp_node_id(state: &AppState, mut entry: AuditEntry) -> AuditEntry {
    if entry.node_id.is_none() {
        let name = state.config.get().instance_name.clone();
        if !name.is_empty() {
            entry.node_id = Some(name);
        }
    }
    entry
}

fn request_ip(headers: &HeaderMap, addr: Option<IpAddr>) -> Option<String> {
    if let Some(fwd) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        let first = fwd.split(',').next().unwrap_or("").trim();
        if !first.is_empty() {
            return Some(first.to_owned());
        }
    }
    if let Some(real) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
        let trimmed = real.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    addr.map(|ip| ip.to_string())
}

fn request_ua(headers: &HeaderMap) -> Option<String> {
    headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .map(|s| {
            let s = s.trim();
            if s.len() > 128 { s[..128].to_owned() } else { s.to_owned() }
        })
        .filter(|s| !s.is_empty())
}

/// Failure audit for a handler error; success is recorded by the handler.
fn audit_failure<T>(
    state: &AppState,
    actor: &str,
    action: &str,
    target: Option<&str>,
    result: Result<T, (StatusCode, String)>,
) -> Result<T, (StatusCode, String)> {
    if let Err((status, message)) = &result {
        let mut entry = AuditEntry::failure(actor, action)
            .detail(format!("HTTP {}: {message}", status.as_u16()));
        if let Some(target) = target {
            entry = entry.target(target);
        }
        record(state, entry);
    }
    result
}

/// Journal area for an audit action; `None` = area journals itself.
fn audit_area(action: &str) -> Option<justdns_journal::Area> {
    use justdns_journal::Area;
    let head = action.split('.').next().unwrap_or(action);
    Some(match head {
        "login" | "logout" | "mfa" | "account" | "user" | "setup" | "token" => Area::Auth,
        "settings" | "services" | "logs" | "blocking" => Area::Settings,
        "forwarding" | "clients" | "groups" | "aliases" => Area::Devices,
        "schedules" => Area::Schedules,
        "rewrites" => Area::Policy,
        "lists" => Area::Lists,
        "tls" | "certs" => Area::Tls,
        "diag" => Area::Analysis,
        _ => return None,
    })
}

/// Audit entry mirrored into the journal: success/failure share action+key
/// so a later success clears the problem. Logins and device writes go in
/// without target (typed user names, deleted device names); 4xx = info.
fn journal_audit(entry: &AuditEntry) {
    let Some(area) = audit_area(&entry.action) else {
        return;
    };
    let action = entry
        .action
        .strip_suffix(".success")
        .or_else(|| entry.action.strip_suffix(".failure"))
        .or_else(|| entry.action.strip_suffix(".throttled"))
        .unwrap_or(&entry.action);
    // One problem for all cert creations, cleared by any success.
    // Drosselung eigene Aktion: Fehlversuch/Erfolg raeumt sie nicht ab.
    let action = match action {
        "certs.upload" | "certs.generate" => "certs.create",
        "login" if entry.action.ends_with(".throttled") => "login.throttle",
        other => other,
    };
    let failed = matches!(entry.outcome, justdns_audit::Outcome::Failure)
        || entry.action.ends_with(".failure")
        || entry.action.ends_with(".throttled");
    // Fehleingaben (Passwort, Code, ungueltige Eingabe): nur Audit, kein Problem.
    let user_input = matches!(action, "mfa.enable" | "account.password" | "login");
    let client_error = user_input
        || entry
            .detail
            .as_deref()
            .is_some_and(|d| d.starts_with("HTTP 4"));
    let keyless = matches!(
        action,
        "login" | "login.throttle" | "certs.create" | "token.create"
    ) || area == justdns_journal::Area::Devices;
    let mut detail = if action.starts_with("login") {
        let what = if entry.action.ends_with(".throttled") {
            "login throttled"
        } else if failed {
            "login failed"
        } else {
            "login succeeded"
        };
        what.to_string()
    } else {
        format!("{} by {}", entry.action, entry.actor)
    };
    if !keyless && let Some(target) = &entry.target {
        detail.push_str(&format!(", target {target}"));
    }
    if !action.starts_with("login")
        && let Some(note) = &entry.detail
    {
        detail.push_str(&format!(": {note}"));
    }
    let event = if failed && !client_error {
        justdns_journal::warn(area, action)
    } else {
        justdns_journal::info(area, action)
    };
    let event = match (&entry.target, keyless) {
        (Some(target), false) => event.key(target.clone()),
        _ => event,
    };
    event.detail(detail).record();
}

/// The session token from the cookie jar, if present.
fn cookie_token(jar: &CookieJar) -> Option<String> {
    jar.get(SESSION_COOKIE)
        .map(|cookie| cookie.value().to_owned())
}

/// The user and state of the session the cookie names, pending sessions
/// included — for the second-step login endpoints.
fn current_pending(state: &AppState, jar: &CookieJar) -> Option<(String, SessionState)> {
    state.sessions.lookup(&cookie_token(jar)?)
}

/// Whether MFA is required for `username` right now: the server-wide switch, or
/// the user's own flag.
fn effective_require_mfa(state: &AppState, username: &str) -> bool {
    state.config.get().require_mfa || state.users.mfa_required_flag(username)
}

/// The issuer label authenticator apps show for this box: the instance name, or
/// `JustDNS` if it is blank.
fn mfa_issuer(state: &AppState) -> String {
    let name = state.config.get().instance_name;
    if name.trim().is_empty() {
        "JustDNS".to_owned()
    } else {
        name
    }
}

/// Mint a fresh secret and recovery codes for `username`, store them unconfirmed,
/// and return the material to show the user once.
fn begin_enrollment(
    state: &AppState,
    username: &str,
    session_id: Option<&str>,
) -> Result<MfaSetupPayload, (StatusCode, String)> {
    let secret = justdns_auth::mfa::generate_secret();
    let otpauth_uri =
        justdns_auth::mfa::otpauth_uri(&secret, &mfa_issuer(state), username).map_err(internal)?;
    let qr_svg = justdns_auth::mfa::qr_svg(&otpauth_uri).map_err(internal)?;
    let recovery_codes = justdns_auth::mfa::generate_recovery_codes();
    state
        .users
        .begin_mfa(username, &secret, &recovery_codes, session_id)
        .map_err(auth_error)?;
    Ok(MfaSetupPayload {
        secret,
        otpauth_uri,
        qr_svg,
        recovery_codes,
    })
}

/// Map an [`AuthError`] to an HTTP status and message.
fn auth_error(error: AuthError) -> (StatusCode, String) {
    let status = match &error {
        AuthError::AlreadyConfigured | AuthError::Duplicate(_) | AuthError::LastAdmin => {
            StatusCode::CONFLICT
        }
        AuthError::Invalid(_) => StatusCode::BAD_REQUEST,
        AuthError::Unknown(_) => StatusCode::NOT_FOUND,
        AuthError::Hash(_)
        | AuthError::Io { .. }
        | AuthError::Parse { .. }
        | AuthError::Decrypt { .. }
        | AuthError::PlaintextRefused { .. } => {
            // Paths and env names go to the log, not the client.
            warn!(%error, "account store error");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal error, see the server log".to_owned(),
            );
        }
    };
    (status, error.to_string())
}

/// Wrap an error as a 500.
fn internal(message: String) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, message)
}

/// Run a CPU-heavy secret operation (an Argon2 hash or a password-keyed backup
/// seal) on the blocking pool. Each such call costs tens of milliseconds and
/// tens of megabytes; running it on an async worker would let a handful of
/// parallel requests stall every other connection on the box. A panic in the
/// task surfaces as a 500 rather than taking the handler down.
///
/// A global gate caps how many run at once (each Argon2 run holds ~19 MiB), so
/// a flood of unauthenticated logins cannot exhaust memory. The permit moves
/// into the task, so a dropped request does not free its slot early. A caller
/// that waits too long gets 503.
async fn blocking<T, F>(task: F) -> Result<T, (StatusCode, String)>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let gate = ARGON_GATE
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(ARGON_PERMITS)))
        .clone();
    let permit = tokio::time::timeout(ARGON_WAIT, gate.acquire_owned())
        .await
        .map_err(|_| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "server busy, try again shortly".to_owned(),
            )
        })?
        .map_err(|_| internal("hashing gate closed".to_owned()))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        task()
    })
    .await
    .map_err(|error| internal(format!("background task failed: {error}")))
}

/// Concurrent Argon2 runs allowed (see [`blocking`]).
const ARGON_PERMITS: usize = 3;
/// Longest wait for an Argon2 slot before answering 503.
const ARGON_WAIT: Duration = Duration::from_secs(15);
static ARGON_GATE: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();

/// The calling socket's address, when the server was built with connection
/// info. Extracting softly (rather than via [`axum::extract::ConnectInfo`])
/// keeps the router usable without it — the test suite drives handlers
/// directly — and `None` simply opts a caller out of the per-address budget.
struct ClientAddr(Option<IpAddr>);

impl<S: Send + Sync> FromRequestParts<S> for ClientAddr {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let ip = parts
            .extensions
            .get::<axum::extract::connect_info::ConnectInfo<SocketAddr>>()
            .map(|info| info.0.ip());
        Ok(ClientAddr(ip))
    }
}

/// Whether `ip` belongs to a local or private network: loopback, RFC 1918, a
/// IPv6 unique-local or link-local address. First-run setup is restricted to
/// these, so a fresh instance exposed to the internet cannot be claimed by a
/// stranger who happens to reach it first. A reverse proxy on the same LAN
/// presents its own private address and stays allowed.
fn is_private_source(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

/// Env switch allowing first-run setup through a reverse proxy.
const TRUST_PROXY_SETUP_ENV: &str = "JUSTDNS_TRUST_PROXY_SETUP";

/// Whether a request came through a proxy that announced itself.
fn has_forwarding_headers(headers: &HeaderMap) -> bool {
    ["x-forwarded-for", "forwarded", "x-real-ip"]
        .iter()
        .any(|name| headers.contains_key(*name))
}

/// Read a boolean environment switch: present and anything but `0`, `false` or
/// empty counts as on.
fn env_flag(name: &str) -> bool {
    std::env::var(name)
        .map(|value| !matches!(value.trim(), "" | "0" | "false"))
        .unwrap_or(false)
}

/// Create the first administrator on an unconfigured box and log them straight
/// in. Refused once an admin exists, so this cannot be used to take over. The
/// claim is also restricted to local/private source addresses: a fresh instance
/// that reaches the internet before its admin does cannot be claimed by a
/// stranger who gets there first.
///
/// Behind a reverse proxy the socket address is the proxy's own (private), so
/// the check above would pass for anyone on the internet. A request carrying
/// forwarding headers is therefore refused, unless the operator sets
/// `JUSTDNS_TRUST_PROXY_SETUP=true` (proxy only reachable from the LAN, or setup
/// done on purpose through it).
async fn auth_setup(
    State(state): State<AppState>,
    jar: CookieJar,
    ClientAddr(addr): ClientAddr,
    https: Option<axum::Extension<web_https::ViaHttps>>,
    headers: HeaderMap,
    Json(creds): Json<Credentials>,
) -> Result<(CookieJar, Json<LoginResponse>), (StatusCode, String)> {
    let secure = state.cookie_secure || is_https(&https, &headers);
    if addr.is_some_and(|ip| !is_private_source(ip)) {
        return Err((
            StatusCode::FORBIDDEN,
            "first-run setup is only available from the local network".into(),
        ));
    }
    if has_forwarding_headers(&headers) && !env_flag(TRUST_PROXY_SETUP_ENV) {
        return Err((
            StatusCode::FORBIDDEN,
            "first-run setup through a reverse proxy is disabled; open the dashboard \
             directly from the local network (or set JUSTDNS_TRUST_PROXY_SETUP=true)"
                .into(),
        ));
    }
    if creds.username.len() > MAX_USERNAME_BYTES || creds.password.len() > MAX_PASSWORD_BYTES {
        return Err((
            StatusCode::BAD_REQUEST,
            "username or password is too long".into(),
        ));
    }
    let users = state.users.clone();
    let username = creds.username.clone();
    let password = creds.password.clone();
    blocking(move || users.create_admin(&username, &password).map_err(auth_error)).await??;
    let token = state.sessions.create(&creds.username);
    record(
        &state,
        AuditEntry::success(&creds.username, "setup.admin").target(&creds.username),
    );
    Ok((
        jar.add(session_cookie(token, secure)),
        Json(LoginResponse {
            username: creds.username,
            status: LoginStatus::Authenticated,
        }),
    ))
}

/// Reserve one login/second-factor attempt: the per-address budget first, then
/// the (username, address) pair. A lock is audited once per window, as `system`.
fn reserve_login_attempt(
    state: &AppState,
    ip_key: Option<&str>,
    pair_key: &str,
    username: &str,
) -> Result<(), (StatusCode, String)> {
    if let Some(key) = ip_key {
        if let Reserve::Locked { first } = state.ip_throttle.try_reserve(key) {
            if first {
                record(
                    state,
                    AuditEntry::failure("system", "login.throttled")
                        .target(username)
                        .detail("address"),
                );
            }
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                "too many attempts from this address, try again in a few minutes".into(),
            ));
        }
    }
    if let Reserve::Locked { first } = state.throttle.try_reserve(pair_key) {
        if let Some(key) = ip_key {
            state.ip_throttle.refund(key);
        }
        if first {
            record(
                state,
                AuditEntry::failure("system", "login.throttled").target(username),
            );
        }
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            "too many attempts, try again in a few minutes".into(),
        ));
    }
    Ok(())
}

/// Give back an attempt reserved by [`reserve_login_attempt`].
fn refund_login_attempt(state: &AppState, ip_key: Option<&str>, pair_key: &str) {
    if let Some(key) = ip_key {
        state.ip_throttle.refund(key);
    }
    state.throttle.refund(pair_key);
}

/// Step one of signing in: check the username and password. On success the
/// response says whether the login is finished or a second factor is still
/// needed (a code, or first setting MFA up). Repeated failures are throttled
/// per (username, source address) pair and per source address; the attempt is
/// reserved before hashing and refunded when the password is right.
async fn auth_login(
    State(state): State<AppState>,
    jar: CookieJar,
    ClientAddr(addr): ClientAddr,
    https: Option<axum::Extension<web_https::ViaHttps>>,
    headers: HeaderMap,
    Json(creds): Json<Credentials>,
) -> Result<(CookieJar, Json<LoginResponse>), (StatusCode, String)> {
    let secure = state.cookie_secure || is_https(&https, &headers);
    // Oversized input is refused before it costs anything.
    if creds.username.len() > MAX_USERNAME_BYTES || creds.password.len() > MAX_PASSWORD_BYTES {
        return Err((
            StatusCode::BAD_REQUEST,
            "username or password is too long".into(),
        ));
    }
    let ip_key = addr.map(|ip| format!("ip:{ip}"));
    let pair_key = login_key(&creds.username, addr);
    reserve_login_attempt(&state, ip_key.as_deref(), &pair_key, &creds.username)?;

    // The Argon2 verification is deliberately off the async runtime (see
    // `blocking`), so a flood of login requests cannot stall the box.
    let users = state.users.clone();
    let username = creds.username.clone();
    let password = creds.password.clone();
    let verified = match blocking(move || users.verify(&username, &password)).await {
        Ok(verified) => verified,
        Err(error) => {
            // Not a guess (busy or failed task): give the attempt back.
            refund_login_attempt(&state, ip_key.as_deref(), &pair_key);
            return Err(error);
        }
    };
    let Some(username) = verified else {
        // The attempt was already counted by the reservation above.
        record(
            &state,
            AuditEntry::failure("system", "login.failure")
                .target(&creds.username)
                .detail("password")
                .request_context(request_ip(&headers, addr), request_ua(&headers)),
        );
        return Err((
            StatusCode::UNAUTHORIZED,
            "invalid username or password".into(),
        ));
    };
    refund_login_attempt(&state, ip_key.as_deref(), &pair_key);

    // JustHome-only accounts never reach the dashboard.
    if state.users.role_of(&username) == Some(Role::Portal) {
        return Err((
            StatusCode::FORBIDDEN,
            "portal account: this account may only open JustHome portals".into(),
        ));
    }

    // The password was right. Does this user still need a second factor?
    if state.users.mfa_enabled(&username) {
        let token = state
            .sessions
            .create_pending(&username, SessionState::PendingMfa);
        return Ok((
            jar.add(session_cookie(token, secure)),
            Json(LoginResponse {
                username,
                status: LoginStatus::Mfa,
            }),
        ));
    }
    if effective_require_mfa(&state, &username) {
        let token = state
            .sessions
            .create_pending(&username, SessionState::PendingEnroll);
        return Ok((
            jar.add(session_cookie(token, secure)),
            Json(LoginResponse {
                username,
                status: LoginStatus::Enroll,
            }),
        ));
    }

    // No second factor needed — finish here.
    state.throttle.clear(&pair_key);
    let token = state.sessions.create(&username);
    record(
        &state,
        AuditEntry::success(&username, "login.success")
            .target(&username)
            .request_context(request_ip(&headers, addr), request_ua(&headers)),
    );
    let mut jar = jar.add(session_cookie(token, secure));
    if creds.remember {
        if let Some(hash) = state.users.password_hash_of(&username) {
            let rt = state.remember_key.mint(&username, &hash);
            jar = jar.add(remember_cookie(rt, secure));
        }
    }
    Ok((
        jar,
        Json(LoginResponse {
            username,
            status: LoginStatus::Authenticated,
        }),
    ))
}

/// Step two of a login for a user with MFA enabled: accept a TOTP code or a
/// one-time recovery code, and on success promote the pending session.
async fn auth_mfa(
    State(state): State<AppState>,
    jar: CookieJar,
    ClientAddr(addr): ClientAddr,
    headers: HeaderMap,
    Json(body): Json<CodeBody>,
) -> Result<(CookieJar, Json<LoginResponse>), (StatusCode, String)> {
    let Some((username, SessionState::PendingMfa)) = current_pending(&state, &jar) else {
        return Err((StatusCode::UNAUTHORIZED, "no pending login".into()));
    };
    // Recovery codes are short; anything longer is junk.
    if body.code.len() > 64 {
        return Err((StatusCode::BAD_REQUEST, "invalid code".into()));
    }
    let ip_key = addr.map(|ip| format!("ip:{ip}"));
    let pair_key = login_key(&username, addr);
    reserve_login_attempt(&state, ip_key.as_deref(), &pair_key, &username)?;

    // Checking a recovery code hashes it against every stored code hash, so the
    // attempt runs on the blocking pool like the password check.
    let code = body.code.trim().to_owned();
    let users = state.users.clone();
    let for_task = username.clone();
    let method = match blocking(move || {
        if users.verify_totp(&for_task, &code) {
            Some("mfa")
        } else if users.consume_recovery(&for_task, &code) {
            Some("recovery")
        } else {
            None
        }
    })
    .await
    {
        Ok(method) => method,
        Err(error) => {
            refund_login_attempt(&state, ip_key.as_deref(), &pair_key);
            return Err(error);
        }
    };
    let Some(method) = method else {
        record(
            &state,
            AuditEntry::failure("system", "login.failure")
                .target(&username)
                .detail("mfa")
                .request_context(request_ip(&headers, addr), request_ua(&headers)),
        );
        return Err((StatusCode::UNAUTHORIZED, "invalid code".into()));
    };

    let token = cookie_token(&jar).expect("pending session had a cookie");
    state.sessions.promote(&token);
    refund_login_attempt(&state, ip_key.as_deref(), &pair_key);
    state.throttle.clear(&pair_key);
    record(
        &state,
        AuditEntry::success(&username, "login.success")
            .target(&username)
            .detail(method)
            .request_context(request_ip(&headers, addr), request_ua(&headers)),
    );
    Ok((
        jar,
        Json(LoginResponse {
            username,
            status: LoginStatus::Authenticated,
        }),
    ))
}

/// Begin enrolling the pending user in MFA (when MFA is required but not yet set
/// up). Returns the secret, QR and recovery codes to show once.
async fn auth_enroll_begin(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Json<MfaSetupPayload>, (StatusCode, String)> {
    let Some((username, SessionState::PendingEnroll)) = current_pending(&state, &jar) else {
        return Err((StatusCode::UNAUTHORIZED, "no pending enrolment".into()));
    };
    // M13: reject if the user already has confirmed MFA — a stale PendingEnroll
    // session must not overwrite an active factor.
    if state.users.mfa_enabled(&username) {
        return Err((
            StatusCode::CONFLICT,
            "MFA is already active, use the account endpoint to re-enrol".into(),
        ));
    }
    let token = cookie_token(&jar);
    let for_task = state.clone();
    let name = username.clone();
    let payload =
        blocking(move || begin_enrollment(&for_task, &name, token.as_deref())).await??;
    Ok(Json(payload))
}

/// Finish the pending user's enrolment: verify a code against the fresh secret,
/// confirm MFA and promote the session.
async fn auth_enroll_confirm(
    State(state): State<AppState>,
    jar: CookieJar,
    Json(body): Json<CodeBody>,
) -> Result<(CookieJar, Json<LoginResponse>), (StatusCode, String)> {
    let Some((username, SessionState::PendingEnroll)) = current_pending(&state, &jar) else {
        return Err((StatusCode::UNAUTHORIZED, "no pending enrolment".into()));
    };
    let token = cookie_token(&jar).expect("pending session had a cookie");
    if !state
        .users
        .confirm_enrollment(&username, body.code.trim(), Some(&token))
        .map_err(auth_error)?
    {
        record(
            &state,
            AuditEntry::failure(&username, "mfa.enable").target(&username),
        );
        return Err((StatusCode::UNAUTHORIZED, "invalid code".into()));
    }
    // M13: invalidate all other sessions + tokens on MFA activation.
    state.sessions.remove_user_except(&username, &token);
    let _ = state.users.clear_tokens(&username);
    state.sessions.promote(&token);
    record(
        &state,
        AuditEntry::success(&username, "mfa.enable").target(&username),
    );
    record(
        &state,
        AuditEntry::success(&username, "login.success")
            .target(&username)
            .detail("enroll"),
    );
    Ok((
        jar,
        Json(LoginResponse {
            username,
            status: LoginStatus::Authenticated,
        }),
    ))
}

/// End the current session and clear the cookie. Always succeeds, even without a
/// valid session, so a stale cookie can always be cleared.
async fn auth_logout(State(state): State<AppState>, jar: CookieJar) -> impl IntoResponse {
    if let Some(token) = cookie_token(&jar) {
        if let Some(username) = state.sessions.username_for(&token) {
            record(
                &state,
                AuditEntry::success(&username, "logout").target(&username),
            );
        }
        state.sessions.remove(&token);
    }
    (
        StatusCode::NO_CONTENT,
        forget_cookie_headers(&[SESSION_COOKIE, REMEMBER_COOKIE]),
    )
}

// ---- Account self-service -------------------------------------------------

/// The signed-in user's own account summary.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountInfo {
    username: String,
    role: Role,
    mfa_enabled: bool,
    /// Whether MFA is required for this user (server-wide or individually), so
    /// the UI can tell them they may not turn it off.
    mfa_required: bool,
    /// Own API tokens held.
    token_count: usize,
}

/// A freshly minted set of recovery codes, shown once.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecoveryCodes {
    recovery_codes: Vec<String>,
}

async fn get_account(State(state): State<AppState>, identity: Identity) -> Json<AccountInfo> {
    Json(AccountInfo {
        mfa_enabled: state.users.mfa_enabled(&identity.username),
        mfa_required: effective_require_mfa(&state, &identity.username),
        token_count: state.users.list_tokens(&identity.username).len(),
        username: identity.username,
        role: identity.role,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangePasswordBody {
    current_password: String,
    new_password: String,
}

/// Change one's own password after proving the current one. Both the verify
/// and the new hash are Argon2 work, so the pair runs on the blocking pool;
/// every other session of this account is ended (the current one is kept, so
/// the change does not log its author out).
async fn change_own_password(
    State(state): State<AppState>,
    identity: Identity,
    jar: CookieJar,
    Json(body): Json<ChangePasswordBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let users = state.users.clone();
    let username = identity.username.clone();
    let current = body.current_password.clone();
    let new = body.new_password.clone();
    let outcome = blocking(move || -> Result<(), (StatusCode, String)> {
        if !users.verify_password(&username, &current) {
            return Err((
                StatusCode::UNAUTHORIZED,
                "current password is incorrect".into(),
            ));
        }
        users.set_password(&username, &new).map_err(auth_error)
    })
    .await?;
    // Keep the audit trail for a wrong password (as before), without holding
    // the closure to it.
    if matches!(&outcome, Err((StatusCode::UNAUTHORIZED, _))) {
        record(
            &state,
            AuditEntry::failure(&identity.username, "account.password").target(&identity.username),
        );
    }
    outcome?;
    state
        .sessions
        .remove_user_except(&identity.username, &cookie_token(&jar).unwrap_or_default());
    record(
        &state,
        AuditEntry::success(&identity.username, "account.password").target(&identity.username),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// What a sensitive action asks of an already signed-in user.
#[derive(Clone, Copy)]
enum ReauthNeeds {
    /// The password, or a current TOTP code.
    PasswordOrCode,
    /// The password, plus a current TOTP code when MFA is active.
    PasswordAndCode,
}

/// Re-check a signed-in user before a sensitive action. Failures count against a
/// per-user budget so a hijacked session cannot guess the password at line rate.
/// Refusal is 403 (not 401), so the UI does not treat it as a lost session.
async fn reauthenticate(
    state: &AppState,
    username: &str,
    password: Option<String>,
    code: Option<String>,
    needs: ReauthNeeds,
) -> Result<(), (StatusCode, String)> {
    let key = format!("reauth:{username}");
    if state.throttle.is_locked(&key) {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            "too many attempts, try again in a few minutes".into(),
        ));
    }
    let code = code.map(|c| c.trim().to_owned()).filter(|c| !c.is_empty());
    let password = password.filter(|p| !p.is_empty());
    let mfa_on = state.users.mfa_enabled(username);
    let ok = match needs {
        ReauthNeeds::PasswordOrCode => {
            let code_ok = mfa_on
                && code
                    .as_deref()
                    .is_some_and(|c| state.users.verify_second_factor(username, c));
            code_ok || verify_password_gated(state, username, password).await?
        }
        ReauthNeeds::PasswordAndCode => {
            let password_ok = verify_password_gated(state, username, password).await?;
            password_ok
                && (!mfa_on
                    || code
                        .as_deref()
                        .is_some_and(|c| state.users.verify_second_factor(username, c)))
        }
    };
    if ok {
        return Ok(());
    }
    state.throttle.note_failure(&key);
    Err((
        StatusCode::FORBIDDEN,
        if mfa_on {
            "password or code is incorrect".into()
        } else {
            "password is incorrect".into()
        },
    ))
}

/// Verify `password` for `username` on the gated Argon2 pool; a missing
/// password is simply wrong.
async fn verify_password_gated(
    state: &AppState,
    username: &str,
    password: Option<String>,
) -> Result<bool, (StatusCode, String)> {
    let Some(password) = password else {
        return Ok(false);
    };
    if password.len() > MAX_PASSWORD_BYTES {
        return Ok(false);
    }
    let users = state.users.clone();
    let username = username.to_owned();
    blocking(move || users.verify_password(&username, &password)).await
}

/// Optional re-authentication for starting a new MFA enrolment while MFA is
/// already active: the current password or a current code.
#[derive(Deserialize, Default)]
struct MfaBeginBody {
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    code: Option<String>,
}

/// Begin enrolling oneself in MFA voluntarily. Returns the secret, QR and
/// recovery codes to show once; MFA is not active until confirmed. With MFA
/// already active, the request must carry the current password or a valid code,
/// and the active factor stays in force until the new one is confirmed. The
/// recovery-code hashing runs on the blocking pool.
async fn account_mfa_begin(
    State(state): State<AppState>,
    identity: Identity,
    jar: CookieJar,
    body: axum::body::Bytes,
) -> Result<Json<MfaSetupPayload>, (StatusCode, String)> {
    if state.users.mfa_enabled(&identity.username) {
        // H4: re-enrolment requires both password and current TOTP/recovery code.
        let body: MfaBeginBody = if body.iter().all(u8::is_ascii_whitespace) {
            MfaBeginBody::default()
        } else {
            serde_json::from_slice(&body)
                .map_err(|_| (StatusCode::BAD_REQUEST, "invalid request body".to_owned()))?
        };
        if let Err(error) = reauthenticate(
            &state,
            &identity.username,
            body.password,
            body.code,
            ReauthNeeds::PasswordAndCode,
        )
        .await
        {
            record(
                &state,
                AuditEntry::failure(&identity.username, "mfa.enable").target(&identity.username),
            );
            return Err(error);
        }
    }
    let token = cookie_token(&jar);
    let for_task = state.clone();
    let name = identity.username.clone();
    let payload =
        blocking(move || begin_enrollment(&for_task, &name, token.as_deref())).await??;
    Ok(Json(payload))
}

/// Confirm one's own enrolment with a code, turning MFA on.
async fn account_mfa_confirm(
    State(state): State<AppState>,
    identity: Identity,
    jar: CookieJar,
    Json(body): Json<CodeBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let token = cookie_token(&jar).unwrap_or_default();
    if !state
        .users
        .confirm_enrollment(&identity.username, body.code.trim(), Some(&token))
        .map_err(auth_error)?
    {
        return Err((StatusCode::UNAUTHORIZED, "invalid code".into()));
    }
    // M12: invalidate all other sessions and revoke all API tokens.
    state
        .sessions
        .remove_user_except(&identity.username, &token);
    let _ = state.users.clear_tokens(&identity.username);
    record(
        &state,
        AuditEntry::success(&identity.username, "mfa.enable").target(&identity.username),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// A body carrying just a password, to re-authorise a sensitive self-service
/// action.
#[derive(Deserialize)]
struct PasswordBody {
    password: String,
}

/// Body for disabling MFA: password + current TOTP or recovery code.
#[derive(Deserialize)]
struct MfaDisableBody {
    password: String,
    #[serde(default)]
    code: Option<String>,
}

/// Turn one's own MFA off, unless it is required for the account. Other
/// sessions of the account are ended (the current one is kept); the password
/// and a current TOTP or recovery code are both required.
async fn account_mfa_disable(
    State(state): State<AppState>,
    identity: Identity,
    jar: CookieJar,
    Json(body): Json<MfaDisableBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    if effective_require_mfa(&state, &identity.username) {
        return Err((
            StatusCode::CONFLICT,
            "MFA is required for your account and cannot be turned off".into(),
        ));
    }
    // M12: require password AND current TOTP/recovery code.
    if let Err(error) = reauthenticate(
        &state,
        &identity.username,
        Some(body.password),
        body.code,
        ReauthNeeds::PasswordAndCode,
    )
    .await
    {
        record(
            &state,
            AuditEntry::failure(&identity.username, "mfa.disable").target(&identity.username),
        );
        return Err(error);
    }
    state
        .users
        .clear_mfa(&identity.username)
        .map_err(auth_error)?;
    state
        .sessions
        .remove_user_except(&identity.username, &cookie_token(&jar).unwrap_or_default());
    record(
        &state,
        AuditEntry::success(&identity.username, "mfa.disable").target(&identity.username),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Replace one's own recovery codes, after proving the password. Both the
/// verify and the batch of fresh code hashes are Argon2 work, so the pair
/// runs on the blocking pool.
async fn account_mfa_regenerate_recovery(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<PasswordBody>,
) -> Result<Json<RecoveryCodes>, (StatusCode, String)> {
    if !state.users.mfa_enabled(&identity.username) {
        return Err((StatusCode::CONFLICT, "MFA is not set up".into()));
    }
    let users = state.users.clone();
    let username = identity.username.clone();
    let password = body.password.clone();
    let recovery_codes = blocking(move || -> Result<Vec<String>, (StatusCode, String)> {
        if !users.verify_password(&username, &password) {
            return Err((StatusCode::UNAUTHORIZED, "password is incorrect".into()));
        }
        let codes = justdns_auth::mfa::generate_recovery_codes();
        users
            .replace_recovery(&username, &codes)
            .map_err(auth_error)?;
        Ok(codes)
    })
    .await??;
    record(
        &state,
        AuditEntry::success(&identity.username, "mfa.recovery").target(&identity.username),
    );
    Ok(Json(RecoveryCodes { recovery_codes }))
}

// ---- Administration: users -------------------------------------------------

/// The account list for the admin's user-management view (no secrets).
async fn get_users(State(state): State<AppState>) -> Json<Vec<justdns_auth::UserInfo>> {
    Json(state.users.list())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewUserBody {
    username: String,
    password: String,
    role: Role,
    #[serde(default)]
    mfa_required: bool,
}

/// Create a new account with a role and an initial password.
async fn add_user(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<NewUserBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let users = state.users.clone();
    let username = body.username.clone();
    let password = body.password.clone();
    let role = body.role;
    let mfa_required = body.mfa_required;
    blocking(move || {
        users
            .add_user(&username, &password, role, mfa_required)
            .map_err(auth_error)
    })
    .await??;
    record(
        &state,
        AuditEntry::success(&identity.username, "user.create")
            .target(&body.username)
            .detail(format!("role={}", body.role.as_str())),
    );
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct RoleBody {
    role: Role,
}

/// Change a user's role (the store refuses to demote the last admin).
async fn set_user_role(
    State(state): State<AppState>,
    identity: Identity,
    Path(username): Path<String>,
    Json(body): Json<RoleBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    state
        .users
        .set_role(&username, body.role)
        .map_err(auth_error)?;
    record(
        &state,
        AuditEntry::success(&identity.username, "user.role")
            .target(&username)
            .detail(format!("role={}", body.role.as_str())),
    );
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewPasswordBody {
    new_password: String,
}

/// Reset a user's password (an admin action; the user is not asked for the old
/// one). Every session of that account is ended, so a reset in response to a
/// compromised login actually kicks the attacker out.
async fn reset_user_password(
    State(state): State<AppState>,
    identity: Identity,
    Path(username): Path<String>,
    Json(body): Json<NewPasswordBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let users = state.users.clone();
    let target = username.clone();
    let new_password = body.new_password.clone();
    blocking(move || {
        users
            .set_password(&target, &new_password)
            .map_err(auth_error)
    })
    .await??;
    state.sessions.remove_user(&username);
    state.port.end_sessions(&username);
    // M11: revoke all API tokens — a password reset must not leave old tokens.
    let _ = state.users.clear_tokens(&username);
    record(
        &state,
        AuditEntry::success(&identity.username, "user.password").target(&username),
    );
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct MfaRequiredBody {
    required: bool,
}

/// Require (or stop requiring) MFA for a single user.
async fn set_user_mfa_required(
    State(state): State<AppState>,
    identity: Identity,
    Path(username): Path<String>,
    Json(body): Json<MfaRequiredBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    state
        .users
        .set_mfa_required(&username, body.required)
        .map_err(auth_error)?;
    record(
        &state,
        AuditEntry::success(&identity.username, "user.mfaRequired")
            .target(&username)
            .detail(if body.required { "on" } else { "off" }),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Clear a user's MFA (an admin reset after a lost device). If MFA is still
/// required for them, they must enrol again at next login. Their other
/// sessions are ended — a device the second factor protected is re-proven
/// against the password alone from here on.
async fn reset_user_mfa(
    State(state): State<AppState>,
    identity: Identity,
    Path(username): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    state.users.clear_mfa(&username).map_err(auth_error)?;
    state.sessions.remove_user(&username);
    state.port.end_sessions(&username);
    // M11: revoke all API tokens — MFA reset must not leave old tokens.
    let _ = state.users.clear_tokens(&username);
    record(
        &state,
        AuditEntry::success(&identity.username, "user.mfaReset").target(&username),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Delete an account. You cannot delete your own, and the store refuses to
/// remove the last administrator.
async fn delete_user(
    State(state): State<AppState>,
    identity: Identity,
    Path(username): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    if username == identity.username {
        return Err((
            StatusCode::CONFLICT,
            "you cannot delete your own account".into(),
        ));
    }
    state.users.remove_user(&username).map_err(auth_error)?;
    state.sessions.remove_user(&username);
    state.port.end_sessions(&username);
    state.connect.remove_user(&username);
    record(
        &state,
        AuditEntry::success(&identity.username, "user.delete").target(&username),
    );
    Ok(StatusCode::NO_CONTENT)
}

// ---- Administration: audit log ---------------------------------------------

#[derive(Deserialize)]
struct AuditParams {
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    actor: Option<String>,
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    outcome: Option<String>,
}

/// Audit entries with optional filter by actor, action prefix and outcome.
async fn get_audit(
    State(state): State<AppState>,
    Query(params): Query<AuditParams>,
) -> Json<Vec<AuditEntry>> {
    let limit = params.limit.unwrap_or(200).min(justdns_audit::MAX_ENTRIES);
    let offset = params.offset.unwrap_or(0);
    let actor = params.actor.as_deref().filter(|s| !s.is_empty());
    let action = params.action.as_deref().filter(|s| !s.is_empty());
    let outcome_filter = params.outcome.as_deref().and_then(|s| match s {
        "success" => Some(justdns_audit::Outcome::Success),
        "failure" => Some(justdns_audit::Outcome::Failure),
        _ => None,
    });
    if actor.is_some() || action.is_some() || outcome_filter.is_some() {
        let (entries, _total) = state.audit.query(actor, action, outcome_filter, offset, limit);
        Json(entries)
    } else {
        let all = state.audit.recent(justdns_audit::MAX_ENTRIES);
        Json(all.into_iter().skip(offset).take(limit).collect())
    }
}

/// CSV export of the full audit log.
async fn get_audit_csv(State(state): State<AppState>) -> axum::response::Response {
    let entries = state.audit.recent(justdns_audit::MAX_ENTRIES);
    let mut csv = String::from("time,actor,action,target,outcome,detail,ip,user_agent,node_id\n");
    for e in &entries {
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            e.time,
            csv_field(&e.actor),
            csv_field(&e.action),
            csv_field(e.target.as_deref().unwrap_or("")),
            csv_field(match e.outcome { justdns_audit::Outcome::Success => "success", justdns_audit::Outcome::Failure => "failure" }),
            csv_field(e.detail.as_deref().unwrap_or("")),
            csv_field(e.ip.as_deref().unwrap_or("")),
            csv_field(e.user_agent.as_deref().unwrap_or("")),
            csv_field(e.node_id.as_deref().unwrap_or("")),
        ));
    }
    (
        [
            (axum::http::header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                axum::http::header::CONTENT_DISPOSITION,
                "attachment; filename=\"audit-log.csv\"",
            ),
        ],
        csv,
    )
        .into_response()
}

fn csv_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

/// Explain why a name is on a block list: the broad category (`"custom"`), the
/// rule that matched, and the display name of the exact list that caught it (the
/// user's own list or a subscribed feed). Returns `null` when the name is on no
/// list. Used
/// by the log's detail view to show why an entry was blocked.
#[derive(Serialize)]
struct ClassifyResponse {
    list: &'static str,
    rule: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Deserialize)]
struct ClassifyParams {
    name: String,
}

async fn classify(
    State(blocker): State<Arc<Blocker>>,
    Query(params): Query<ClassifyParams>,
) -> Json<Option<ClassifyResponse>> {
    Json(blocker.explain(&params.name).map(|hit| ClassifyResponse {
        list: hit.category.as_str(),
        rule: hit.rule,
        name: hit.list,
    }))
}

/// Translate a list-store error into an HTTP status and message.
fn subscription_url_is_private(url: &str) -> bool {
    use std::net::ToSocketAddrs;
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").to_owned()
    } else {
        authority.rsplit_once(':').map_or(authority, |(h, _)| h).to_owned()
    };
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return justdns_lists::is_ssrf_target(ip);
    }
    match (host.as_str(), 0u16).to_socket_addrs() {
        Ok(addrs) => addrs.map(|a| a.ip()).any(justdns_lists::is_ssrf_target),
        Err(_) => false,
    }
}

fn list_error(error: ListError) -> (StatusCode, String) {
    let status = match &error {
        ListError::InvalidDomain(_) | ListError::InvalidUrl(_) | ListError::EmptyName | ListError::InvalidJustList(_) => StatusCode::BAD_REQUEST,
        ListError::UnknownSubscription(_) | ListError::UnknownPreset(_) | ListError::ListNotFound(_) | ListError::NotSubscribed(_) => StatusCode::NOT_FOUND,
        ListError::TooManyLists(_) | ListError::TooManyEntries(_) => StatusCode::CONFLICT,
        ListError::Fetch(_) => StatusCode::BAD_GATEWAY,
        ListError::Io { .. } | ListError::Parse { .. } => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, error.to_string())
}

/// How many `(client, name)` rows the dry-run pulls from the query log. Ordered
/// by frequency, so the cap keeps the busy names that dominate the verdict; a
/// scan that hits it is reported as truncated.
const SIMULATE_SCAN_LIMIT: usize = 50_000;
/// How many devices and domains the dry-run returns, busiest first.
const SIMULATE_TOP_DEVICES: usize = 12;
const SIMULATE_TOP_DOMAINS: usize = 15;

/// Which catalogue preset or existing subscription to measure, and over how long.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SimulateBody {
    /// `"preset"` (match `key` against the catalogue) or `"subscription"` (match
    /// `key` against a subscription id).
    kind: String,
    /// The preset key or the subscription id.
    key: String,
    /// Window to measure over, in hours. Anything but a week (168) is read as a
    /// day, so the UI's two choices are the only ones that reach the scan.
    #[serde(default)]
    window_hours: u32,
}

/// One device's share of the queries the candidate list would newly block.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SimDevice {
    /// The device's catalogue name, or `None` for an unnamed client.
    name: Option<String>,
    /// The raw client address, so the UI can show it when there is no name.
    client: String,
    /// Queries from this device the candidate would newly block.
    queries: u64,
}

/// One domain the candidate list would newly block, with the rule that caught it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SimDomain {
    /// The queried name, without its trailing dot.
    name: String,
    /// How many times it was looked up in the window (and would be blocked).
    count: u64,
    /// The stored rule that matches it — the name itself or the parent domain.
    rule: String,
}

/// The dry-run's verdict: what the candidate list would have done to the
/// recorded window, had it been active, without changing anything.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SimulateResponse {
    /// The window actually measured (24 or 168), echoed back.
    window_hours: u32,
    /// Distinct domains on the candidate list.
    rule_count: usize,
    /// Total queries seen in the window (every source).
    scanned_queries: u64,
    /// Queries that got through today and the candidate would newly block.
    would_block_queries: u64,
    /// Distinct domains among those newly blocked.
    affected_domains: usize,
    /// Distinct devices among those newly blocked.
    affected_devices: usize,
    /// Whether the scan hit its row cap, so the figures are a lower bound.
    truncated: bool,
    /// Per-device breakdown of the newly-blocked queries, busiest first.
    per_device: Vec<SimDevice>,
    /// The most-blocked domains, busiest first.
    top_domains: Vec<SimDomain>,
    /// Newly-blocked domains that are on the user's own allow list — the
    /// collateral the dry-run exists to surface, since an allow entry means the
    /// user wanted these answered.
    collateral: Vec<SimDomain>,
}

fn simulate_error(error: ListError) -> (StatusCode, String) {
    let status = match &error {
        ListError::UnknownPreset(_) | ListError::UnknownSubscription(_) => StatusCode::NOT_FOUND,
        ListError::Fetch(_) => StatusCode::BAD_GATEWAY,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, error.to_string())
}

/// Measure a catalogue preset or an existing subscription against the recorded
/// query log, without activating it: how many queries it would newly block, by
/// device and domain, and which explicitly-allowed names it would catch. Reads
/// only; nothing is switched on.
async fn simulate_list(
    State(store): State<Store>,
    State(lists): State<ListStore>,
    State(clients): State<ClientStore>,
    Json(body): Json<SimulateBody>,
) -> Result<Json<SimulateResponse>, (StatusCode, String)> {
    let window_hours: u32 = if body.window_hours == 168 { 168 } else { 24 };
    let span_ms = i64::from(window_hours) * 3_600_000;
    let to_ms = now_ms() as i64;
    let from_ms = to_ms - span_ms;

    // Build the candidate matcher off-thread: it may read a cached feed or, for a
    // preset not yet switched on, fetch it. An unknown target or a failed fetch
    // maps to a 404/502 the UI can show.
    let kind = body.kind.clone();
    let key = body.key.clone();
    let lists_for_set = lists.clone();
    let built = tokio::task::spawn_blocking(move || match kind.as_str() {
        "subscription" => lists_for_set.candidate_subscription(&key),
        _ => lists_for_set.candidate_preset(&key),
    })
    .await;
    let (candidate, rule_count) = match built {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => return Err(simulate_error(error)),
        Err(error) => {
            warn!(%error, "dry-run candidate task panicked");
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "the list could not be prepared".to_owned(),
            ));
        }
    };

    // The user's own allow set, so we can flag collateral (names they chose to
    // allow that the candidate would nonetheless block).
    let lists_for_allow = lists.clone();
    let allow = tokio::task::spawn_blocking(move || lists_for_allow.resolved().allow)
        .await
        .unwrap_or_default();

    // The recorded window as per-client, per-name counts. A blocking DuckDB read.
    let store_for_scan = store.clone();
    let rows = match tokio::task::spawn_blocking(move || {
        store_for_scan.tracker_scan(from_ms, to_ms, SIMULATE_SCAN_LIMIT)
    })
    .await
    {
        Ok(Ok(rows)) => rows,
        Ok(Err(error)) => {
            warn!(%error, "dry-run log scan failed");
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "the query log could not be read".to_owned(),
            ));
        }
        Err(error) => {
            warn!(%error, "dry-run log scan task panicked");
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "the query log could not be read".to_owned(),
            ));
        }
    };
    let truncated = rows.len() >= SIMULATE_SCAN_LIMIT;
    let resolver = ClientResolver::new(clients.view());
    Ok(Json(aggregate_simulation(
        &rows,
        &candidate,
        &allow,
        &resolver,
        window_hours,
        rule_count,
        truncated,
    )))
}

/// The dry-run's pure core: fold the recorded rows against the candidate list
/// and the allow set into the verdict. Split out from the handler so it can be
/// tested without a live store. A row already blocked today is skipped (it is no
/// change); a row the candidate matches is counted as newly blocked, rolled up
/// per device and per domain, and, when the user explicitly allows that name,
/// also recorded as collateral.
fn aggregate_simulation(
    rows: &[justdns_store::TrackerScanRow],
    candidate: &justdns_filter::DomainSet,
    allow: &justdns_filter::DomainSet,
    resolver: &ClientResolver,
    window_hours: u32,
    rule_count: usize,
    truncated: bool,
) -> SimulateResponse {
    let mut scanned_queries = 0u64;
    let mut would_block_queries = 0u64;
    // client -> (device name, newly-blocked query count)
    let mut per_device: std::collections::HashMap<String, (Option<String>, u64)> =
        std::collections::HashMap::new();
    // display name -> (rule, count)
    let mut per_domain: std::collections::HashMap<String, (String, u64)> =
        std::collections::HashMap::new();
    let mut collateral: std::collections::HashMap<String, (String, u64)> =
        std::collections::HashMap::new();

    for row in rows {
        scanned_queries += row.count;
        if row.blocked {
            continue;
        }
        let Some(rule) = candidate.matching(&row.name) else {
            continue;
        };

        let display = row.name.trim_end_matches('.').to_ascii_lowercase();
        if allow.blocks(&row.name) {
            collateral.entry(display).or_insert((rule, 0)).1 += row.count;
            continue;
        }

        would_block_queries += row.count;

        let name = row
            .client
            .parse::<std::net::IpAddr>()
            .ok()
            .and_then(|ip| resolver.name_for(ip).map(str::to_owned));
        per_device.entry(row.client.clone()).or_insert((name, 0)).1 += row.count;

        per_domain
            .entry(display)
            .or_insert((rule, 0))
            .1 += row.count;
    }

    let affected_domains = per_domain.len();
    let affected_devices = per_device.len();

    let mut per_device: Vec<SimDevice> = per_device
        .into_iter()
        .map(|(client, (name, queries))| SimDevice {
            name,
            client,
            queries,
        })
        .collect();
    per_device.sort_by(|a, b| {
        b.queries
            .cmp(&a.queries)
            .then_with(|| a.client.cmp(&b.client))
    });
    per_device.truncate(SIMULATE_TOP_DEVICES);

    let to_domains = |map: std::collections::HashMap<String, (String, u64)>| {
        let mut domains: Vec<SimDomain> = map
            .into_iter()
            .map(|(name, (rule, count))| SimDomain { name, count, rule })
            .collect();
        domains.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        domains.truncate(SIMULATE_TOP_DOMAINS);
        domains
    };

    SimulateResponse {
        window_hours,
        rule_count,
        scanned_queries,
        would_block_queries,
        affected_domains,
        affected_devices,
        truncated,
        per_device,
        top_domains: to_domains(per_domain),
        collateral: to_domains(collateral),
    }
}

/// Everything the dashboard's "Listen" view needs: the user's own allow and
/// block entries, their feed subscriptions, and the curated catalogue.
async fn get_lists(State(lists): State<ListStore>) -> Json<ListsView> {
    Json(lists.view())
}

/// A single domain, as the allow/block editors and the log buttons send it. The
/// optional note rides along on an add (POST) or a note edit (PUT); the log
/// buttons and the delete path simply omit it.
#[derive(Deserialize)]
struct DomainBody {
    domain: String,
    #[serde(default)]
    note: Option<String>,
}

/// Mutations return the fresh view so the UI can replace its state in one step.
async fn add_allow(
    State(lists): State<ListStore>,
    Json(body): Json<DomainBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .add_allow(&body.domain, body.note.as_deref())
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn remove_allow(
    State(lists): State<ListStore>,
    Json(body): Json<DomainBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists.remove_allow(&body.domain).map_err(list_error)?;
    Ok(Json(lists.view()))
}

/// Set or clear the note on an existing allow entry.
async fn set_allow_note(
    State(lists): State<ListStore>,
    Json(body): Json<DomainBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .set_allow_note(&body.domain, body.note.as_deref())
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn add_block(
    State(lists): State<ListStore>,
    Json(body): Json<DomainBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .add_block(&body.domain, body.note.as_deref())
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn remove_block(
    State(lists): State<ListStore>,
    Json(body): Json<DomainBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists.remove_block(&body.domain).map_err(list_error)?;
    Ok(Json(lists.view()))
}

/// Set or clear the note on an existing block entry.
async fn set_block_note(
    State(lists): State<ListStore>,
    Json(body): Json<DomainBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .set_block_note(&body.domain, body.note.as_deref())
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

/// One entry plus the wanted state of its switch.
#[derive(Deserialize)]
struct EntryEnabledBody {
    domain: String,
    enabled: bool,
}

/// Switch an existing allow entry on or off. A switched-off entry stays stored
/// and listed, but is out of the live allow set.
async fn set_allow_entry_enabled(
    State(lists): State<ListStore>,
    Json(body): Json<EntryEnabledBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .set_allow_enabled(&body.domain, body.enabled)
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

/// Switch an existing block entry on or off.
async fn set_block_entry_enabled(
    State(lists): State<ListStore>,
    Json(body): Json<EntryEnabledBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .set_block_enabled(&body.domain, body.enabled)
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

/// Subscribe to an external feed by URL.
#[derive(Deserialize)]
struct SubscriptionBody {
    name: String,
    url: String,
    kind: ListKind,
}

/// Download a just-enabled feed in the background, so it takes effect at once
/// instead of waiting for the twelve-hour scheduled refresh. Fire-and-forget: the
/// handler returns immediately, and the blocker and phishing detector pick the
/// feed up when the download lands.
fn fetch_feed_in_background(lists: &ListStore, id: String) {
    let lists = lists.clone();
    tokio::task::spawn_blocking(move || {
        let _ = lists.refresh_subscription(&id);
    });
}

async fn add_subscription(
    State(lists): State<ListStore>,
    identity: Identity,
    Json(body): Json<SubscriptionBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    // Name ist Pflicht, auch per API.
    if body.name.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "a name is required".to_owned()));
    }
    if !identity.role.at_least(justdns_auth::Role::Admin)
        && subscription_url_is_private(&body.url)
    {
        return Err((
            StatusCode::FORBIDDEN,
            "subscription URL targets a private/loopback address; admin rights required"
                .to_owned(),
        ));
    }
    let id = lists
        .add_subscription(&body.name, &body.url, body.kind)
        .map_err(list_error)?;
    fetch_feed_in_background(&lists, id);
    Ok(Json(lists.view()))
}

/// Pause or resume a subscription (a preset or a hand-added feed).
#[derive(Deserialize)]
struct EnabledBody {
    enabled: bool,
}

async fn set_subscription_enabled(
    State(lists): State<ListStore>,
    Path(id): Path<String>,
    Json(body): Json<EnabledBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .set_subscription_enabled(&id, body.enabled)
        .map_err(list_error)?;
    if body.enabled {
        fetch_feed_in_background(&lists, id);
    }
    Ok(Json(lists.view()))
}

async fn update_subscription(
    State(lists): State<ListStore>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<SubscriptionBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    if body.name.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "a name is required".to_owned()));
    }
    if !identity.role.at_least(justdns_auth::Role::Admin)
        && subscription_url_is_private(&body.url)
    {
        return Err((
            StatusCode::FORBIDDEN,
            "subscription URL targets a private/loopback address; admin rights required"
                .to_owned(),
        ));
    }
    let url_changed = {
        let view = lists.view();
        view.subscriptions
            .iter()
            .find(|sub| sub.id == id)
            .map(|sub| sub.url != body.url)
            .unwrap_or(false)
    };
    lists
        .update_subscription(&id, &body.name, &body.url, body.kind)
        .map_err(list_error)?;
    if url_changed {
        fetch_feed_in_background(&lists, id);
    }
    Ok(Json(lists.view()))
}

async fn remove_subscription(
    State(lists): State<ListStore>,
    Path(id): Path<String>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists.remove_subscription(&id).map_err(list_error)?;
    Ok(Json(lists.view()))
}

/// Switch a curated preset on or off.
#[derive(Deserialize)]
struct PresetBody {
    on: bool,
}

async fn set_preset(
    State(lists): State<ListStore>,
    Path(key): Path<String>,
    Json(body): Json<PresetBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    // set_preset persists and rebuilds the blocker (CPU + disk), so it runs on the
    // blocking pool to keep the async runtime responsive. The large feed download
    // is a separate background task; the flag flip returns at once.
    let worker = lists.clone();
    let key_for_task = key.clone();
    let on = body.on;
    tokio::task::spawn_blocking(move || worker.set_preset(&key_for_task, on))
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?
        .map_err(list_error)?;
    if body.on {
        fetch_feed_in_background(&lists, format!("preset-{key}"));
    }
    Ok(Json(lists.view()))
}

// ── Custom List API ─────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateCustomListBody {
    name: String,
    kind: ListKind,
    #[serde(default)]
    description: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    color: String,
    #[serde(default)]
    emoji: String,
}

async fn create_custom_list(
    State(lists): State<ListStore>,
    Json(body): Json<CreateCustomListBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .add_custom_list(&body.name, body.kind, &body.description, &body.author, &body.color, &body.emoji)
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn delete_custom_list(
    State(lists): State<ListStore>,
    Path(id): Path<String>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists.remove_custom_list(&id).map_err(list_error)?;
    Ok(Json(lists.view()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateCustomListBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    emoji: Option<String>,
}

async fn update_custom_list(
    State(lists): State<ListStore>,
    Path(id): Path<String>,
    Json(body): Json<UpdateCustomListBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .update_custom_list(
            &id,
            body.name.as_deref(),
            body.description.as_deref(),
            body.color.as_deref(),
            body.emoji.as_deref(),
        )
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn set_custom_list_enabled(
    State(lists): State<ListStore>,
    Path(id): Path<String>,
    Json(body): Json<EnabledBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .set_custom_list_enabled(&id, body.enabled)
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn add_custom_list_entry(
    State(lists): State<ListStore>,
    Path(id): Path<String>,
    Json(body): Json<DomainBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .add_custom_list_entry(&id, &body.domain, body.note.as_deref())
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn remove_custom_list_entry(
    State(lists): State<ListStore>,
    Path(id): Path<String>,
    Json(body): Json<DomainBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .remove_custom_list_entry(&id, &body.domain)
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn set_custom_list_entry_enabled(
    State(lists): State<ListStore>,
    Path(id): Path<String>,
    Json(body): Json<EntryEnabledBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .set_custom_list_entry_enabled(&id, &body.domain, body.enabled)
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn set_custom_list_entry_note(
    State(lists): State<ListStore>,
    Path(id): Path<String>,
    Json(body): Json<DomainBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .set_custom_list_entry_note(&id, &body.domain, body.note.as_deref())
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn export_custom_list(
    State(lists): State<ListStore>,
    Path(id): Path<String>,
) -> Result<([(axum::http::header::HeaderName, String); 1], Json<justdns_lists::JustListFile>), (StatusCode, String)> {
    let file = lists.export_custom_list(&id).map_err(list_error)?;
    let slug: String = file.name.chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
    let filename = if slug.is_empty() { "list.justlist".to_owned() } else { format!("{slug}.justlist") };
    Ok(([
        (axum::http::header::CONTENT_DISPOSITION, format!("attachment; filename=\"{filename}\"")),
    ], Json(file)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportCustomListBody {
    #[serde(flatten)]
    file: justdns_lists::JustListFile,
    #[serde(default)]
    source_url: Option<String>,
}

async fn import_custom_list(
    State(lists): State<ListStore>,
    Json(body): Json<ImportCustomListBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    lists
        .import_custom_list(&body.file, body.source_url.as_deref())
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscribeBody {
    url: String,
}

async fn dismiss_migration_notice(
    State(lists): State<ListStore>,
) -> Result<Json<justdns_lists::ListsView>, (StatusCode, String)> {
    lists.dismiss_migration_notice().map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn subscribe_custom_list(
    State(lists): State<ListStore>,
    Json(body): Json<SubscribeBody>,
) -> Result<Json<ListsView>, (StatusCode, String)> {
    let worker = lists.clone();
    let url = body.url.clone();
    tokio::task::spawn_blocking(move || worker.subscribe_custom_list(&url))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(list_error)?;
    Ok(Json(lists.view()))
}

async fn refresh_custom_list(
    State(lists): State<ListStore>,
    Path(id): Path<String>,
) -> Result<Json<CustomListRefreshResponse>, (StatusCode, String)> {
    let worker = lists.clone();
    let refresh_id = id.clone();
    let result = tokio::task::spawn_blocking(move || worker.refresh_custom_list(&refresh_id))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(list_error)?;
    Ok(Json(CustomListRefreshResponse {
        result,
        lists: lists.view(),
    }))
}

#[derive(Serialize)]
struct CustomListRefreshResponse {
    result: justdns_lists::CustomListRefreshResult,
    lists: ListsView,
}

/// What a manual refresh returns: the per-feed outcomes and the fresh view.
#[derive(Serialize)]
struct RefreshResponse {
    outcomes: Vec<RefreshOutcome>,
    lists: ListsView,
}

/// Re-download every enabled feed now. The fetch is blocking, so it runs on the
/// blocking pool to keep the async runtime free.
async fn refresh_lists(
    State(lists): State<ListStore>,
) -> Result<Json<RefreshResponse>, (StatusCode, String)> {
    let worker = lists.clone();
    let outcomes = tokio::task::spawn_blocking(move || worker.refresh_all())
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    Ok(Json(RefreshResponse {
        outcomes,
        lists: lists.view(),
    }))
}

/// Translate a rewrite-store error into an HTTP status and message.
fn rewrite_error(error: RewriteError) -> (StatusCode, String) {
    let status = match &error {
        RewriteError::InvalidName(_)
        | RewriteError::InvalidIp(_)
        | RewriteError::NoIps
        | RewriteError::InvalidAliasName(_)
        | RewriteError::InvalidCert
        | RewriteError::UnknownAlias(_) => StatusCode::BAD_REQUEST,
        RewriteError::Unknown(_) => StatusCode::NOT_FOUND,
        // The object is still referenced, so the delete conflicts with live state;
        // the message names every rewrite that still points at it.
        RewriteError::AliasInUse { .. } => StatusCode::CONFLICT,
        RewriteError::Io { .. } | RewriteError::Parse { .. } => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, error.to_string())
}

/// Every local DNS rewrite the dashboard shows.
async fn get_rewrites(State(rewrites): State<RewriteStore>) -> Json<RewritesView> {
    Json(rewrites.view())
}

/// Add one or more rewrites that share the same addresses. A single name is just
/// a list of one, so the add form and the "same IP for several names" case use
/// one endpoint.
#[derive(Deserialize)]
struct RewriteBody {
    names: Vec<String>,
    #[serde(default)]
    ips: Vec<String>,
    /// Names of the address objects the rewrite points at. Optional, so an
    /// address-only rewrite posts just `ips`.
    #[serde(default)]
    aliases: Vec<String>,
    /// Absent = keep, empty object = none.
    #[serde(default)]
    cert: Option<CertLink>,
}

/// Stored links of `names`, allowed to dangle on a re-save.
fn kept_rewrite_links(rewrites: &RewriteStore, names: &[String]) -> Vec<CertLink> {
    let names: Vec<String> = names
        .iter()
        .map(|n| justdns_rewrite::normalise(n))
        .collect();
    rewrites
        .snapshot()
        .into_iter()
        .filter(|r| names.contains(&r.name))
        .map(|r| r.cert)
        .collect()
}

async fn set_rewrite(
    State(state): State<AppState>,
    Json(body): Json<RewriteBody>,
) -> Result<Json<RewritesView>, (StatusCode, String)> {
    let rewrites = &state.rewrites;
    let cert = match &body.cert {
        Some(link) => {
            let kept = kept_rewrite_links(rewrites, &body.names);
            Some(check_cert_link(&state, link, &kept)?)
        }
        None => None,
    };
    rewrites
        .set_many_with(&body.names, &body.ips, &body.aliases, cert.as_ref())
        .map_err(rewrite_error)?;
    Ok(Json(rewrites.view()))
}

/// Rename a rewrite and replace its addresses and object references, keeping its
/// enabled state.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RewriteEditBody {
    old_name: String,
    name: String,
    #[serde(default)]
    ips: Vec<String>,
    #[serde(default)]
    aliases: Vec<String>,
    /// Absent = keep, empty object = none.
    #[serde(default)]
    cert: Option<CertLink>,
}

async fn edit_rewrite(
    State(state): State<AppState>,
    Json(body): Json<RewriteEditBody>,
) -> Result<Json<RewritesView>, (StatusCode, String)> {
    let rewrites = &state.rewrites;
    let cert = match &body.cert {
        Some(link) => {
            let kept = kept_rewrite_links(rewrites, std::slice::from_ref(&body.old_name));
            Some(check_cert_link(&state, link, &kept)?)
        }
        None => None,
    };
    rewrites
        .edit_with(
            &body.old_name,
            &body.name,
            &body.ips,
            &body.aliases,
            cert.as_ref(),
        )
        .map_err(rewrite_error)?;
    Ok(Json(rewrites.view()))
}

/// Add an address object, or replace the addresses of one that already exists.
#[derive(Deserialize)]
struct AliasBody {
    name: String,
    ips: Vec<String>,
}

async fn set_alias(
    State(rewrites): State<RewriteStore>,
    Json(body): Json<AliasBody>,
) -> Result<Json<RewritesView>, (StatusCode, String)> {
    rewrites
        .set_alias(&body.name, &body.ips)
        .map_err(rewrite_error)?;
    Ok(Json(rewrites.view()))
}

/// Rename an address object and replace its addresses; references on every
/// rewrite that points at it follow to the new name.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AliasEditBody {
    old_name: String,
    name: String,
    ips: Vec<String>,
}

async fn edit_alias(
    State(state): State<AppState>,
    Json(body): Json<AliasEditBody>,
) -> Result<Json<RewritesView>, (StatusCode, String)> {
    let rewrites = &state.rewrites;
    let old_ips = rewrites
        .alias_snapshot()
        .into_iter()
        .find(|alias| alias.name == justdns_rewrite::normalise(&body.old_name))
        .map(|alias| {
            alias
                .ips
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    // JustZone entries follow the rename; undone if they cannot be written.
    state.zones.rename_alias(
        &body.old_name,
        &body.name,
        || {
            rewrites
                .edit_alias(&body.old_name, &body.name, &body.ips)
                .map_err(rewrite_error)
        },
        || {
            let _ = rewrites.edit_alias(&body.name, &body.old_name, &old_ips);
        },
    )?;
    Ok(Json(rewrites.view()))
}

/// Remove an address object by name. Refused with 409 while a rewrite still
/// points at it.
#[derive(Deserialize)]
struct AliasNameBody {
    name: String,
}

async fn remove_alias(
    State(state): State<AppState>,
    Json(body): Json<AliasNameBody>,
) -> Result<Json<RewritesView>, (StatusCode, String)> {
    let rewrites = &state.rewrites;
    state.zones.remove_alias_unused(&body.name, || {
        rewrites.remove_alias(&body.name).map_err(rewrite_error)
    })?;
    Ok(Json(rewrites.view()))
}

/// Translate a client-store error into an HTTP status and message.
fn client_error(error: ClientError) -> (StatusCode, String) {
    let status = match &error {
        ClientError::InvalidTarget(_)
        | ClientError::InvalidName
        | ClientError::InvalidGroupName
        | ClientError::UnknownGroup(_) => StatusCode::BAD_REQUEST,
        ClientError::Unknown(_) => StatusCode::NOT_FOUND,
        ClientError::Io { .. } | ClientError::Parse { .. } => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, error.to_string())
}

/// One row of the devices view: a named device or a seen-but-unnamed client,
/// with its recent footprint. For a named device, `target` is its address or
/// range and `name`/`note`/`kind` describe it; for an unnamed client, `target`
/// is the bare address it was seen from and `name` is absent. `known` tells the
/// two apart so the UI offers "edit" for one and "name this" for the other.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientRow {
    target: String,
    is_range: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    kind: DeviceKind,
    known: bool,
    count: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_seen_ms: Option<i64>,
    active: bool,
    /// The id of the group this device belongs to, if any. Absent for unnamed
    /// clients and ungrouped devices.
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    /// This device's own filtering delta. Always present for a named device (empty
    /// when it has none), so the editor can read and write it uniformly.
    #[serde(skip_serializing_if = "Option::is_none")]
    policy: Option<PolicyDelta>,
}

/// One entry in the list catalogue the policy editor offers: a switchable block
/// object, with whether it is on in the global default. Covers every block feed
/// subscription.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListObjectRow {
    id: String,
    label: String,
    /// Whether this object is on in the global default (so a scope that neither
    /// adds nor disables it inherits this state).
    global_on: bool,
}

/// One blockable service in the catalogue the dashboard offers, with whether it
/// is on in the global default. The `id` is the list-object id (`svc:<id>`), so
/// a group or device toggles it through the same policy delta as any list.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ServiceRow {
    /// Bare machine id (`tiktok`); the path param of `PUT /api/services/{id}`.
    id: String,
    /// List-object id (`svc:tiktok`) to write into a `PolicyDelta` for per-scope
    /// (group / device / schedule) toggles.
    list_id: String,
    name: String,
    category: String,
    global_on: bool,
}

/// The whole blockable-services catalogue, each entry marked with its global
/// default state (from `settings.blocked_services`).
fn service_catalog(config: &ConfigStore) -> Vec<ServiceRow> {
    let on = config.get().blocked_services;
    justdns_filter::services()
        .iter()
        .map(|service| ServiceRow {
            id: service.id.to_owned(),
            list_id: service.object_id(),
            name: service.name.to_owned(),
            category: service.category.to_owned(),
            global_on: on.iter().any(|bare| bare == service.id),
        })
        .collect()
}

/// The blockable-services catalogue with each service's global-default state.
async fn get_services(State(config): State<ConfigStore>) -> Json<Vec<ServiceRow>> {
    Json(service_catalog(&config))
}

/// The most custom phishing brands one instance keeps. A generous ceiling that
/// still bounds the detector rebuild, which folds every brand to a skeleton on
/// each config change.
const MAX_PHISHING_BRANDS: usize = 200;

/// Clean the phishing settings a client sent before they are stored: the custom
/// brands are trimmed, lower-cased, de-duplicated and capped, and the disabled
/// built-in ids are kept only when they name a real catalogue brand. The UI
/// already does this, so this guards a direct API client (or a synced peer) from
/// storing blank, duplicate or unbounded lists the detector would rebuild over.
fn sanitize_phishing(phishing: &mut justdns_config::Phishing) {
    let mut seen = std::collections::HashSet::new();
    phishing.brands = phishing
        .brands
        .iter()
        .map(|brand| brand.trim().to_lowercase())
        .filter(|brand| !brand.is_empty() && seen.insert(brand.clone()))
        .take(MAX_PHISHING_BRANDS)
        .collect();

    let mut seen_ids = std::collections::HashSet::new();
    phishing.disabled_builtin_brands = phishing
        .disabled_builtin_brands
        .iter()
        .filter(|id| {
            justdns_filter::BRANDS
                .iter()
                .any(|brand| brand.id == id.as_str())
        })
        .filter(|id| seen_ids.insert((*id).clone()))
        .cloned()
        .collect();
}

/// One shipped phishing brand, as the dashboard shows it: a stable id, a display
/// name, and the group it is listed under (tech-mail, banks-at, banks-de).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BrandRow {
    id: String,
    name: String,
    group: String,
}

/// The compiled-in phishing brand catalogue, grouped-ready, so the dashboard can
/// render the shipped brands and let the user switch individual ones off. Static
/// read-only data: no settings, open to any viewer.
async fn phishing_brands() -> Json<Vec<BrandRow>> {
    Json(
        justdns_filter::BRANDS
            .iter()
            .map(|brand| BrandRow {
                id: brand.id.to_owned(),
                name: brand.name.to_owned(),
                group: brand.group.as_str().to_owned(),
            })
            .collect(),
    )
}

/// Turn a service on or off in the global default.
#[derive(Deserialize)]
struct ServiceToggle {
    on: bool,
}

/// Switch a blockable service on or off in the global default (Admin). The path
/// id is the bare catalogue id (`tiktok`); a group or device can still override
/// it for itself. Returns the fresh catalogue.
async fn set_service(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<ServiceToggle>,
) -> Result<Json<Vec<ServiceRow>>, (StatusCode, String)> {
    if justdns_filter::service(&id).is_none() {
        return Err((StatusCode::NOT_FOUND, format!("unbekannter Dienst {id}")));
    }
    let mut settings = state.config.get();
    let present = settings.blocked_services.iter().any(|bare| bare == &id);
    if body.on && !present {
        settings.blocked_services.push(id.clone());
    } else if !body.on {
        settings.blocked_services.retain(|bare| bare != &id);
    }
    state
        .config
        .set(settings)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    record(
        &state,
        AuditEntry::success(&identity.username, "services.update").target(&id),
    );
    Ok(Json(service_catalog(&state.config)))
}

/// Everything the devices view needs: the rows (named devices plus recently seen
/// unnamed clients), the group definitions, the list catalogue the policy editor
/// draws from, and the active-window the UI shows and the rows were aged by.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientsView {
    clients: Vec<ClientRow>,
    groups: Vec<Group>,
    lists: Vec<ListObjectRow>,
    /// The blockable-services catalogue, so the per-device/group editor can show
    /// a service grid toggled through the same policy delta as the lists.
    services: Vec<ServiceRow>,
    active_window_secs: u32,
}

/// Build the devices view: start a row for every stored device, fold each
/// recently seen client's count and last-seen into the device that names it (or
/// into its own unnamed row), then mark as active anything seen within the
/// window. Rows are ordered most-recently-seen first, with never-seen named
/// devices after, so the list reads like "what's on the network now".
fn clients_view(
    store: &Store,
    clients: &ClientStore,
    config: &ConfigStore,
    lists: &ListStore,
) -> ClientsView {
    let devices = clients.view();
    let resolver = ClientResolver::new(devices.clone());
    let settings = config.get();
    let active_window_secs = settings.active_window_secs;
    let cutoff = now_ms() as i64 - i64::from(active_window_secs) * 1000;

    // The list catalogue the policy editor draws from: every block feed with its
    // global-default state so the UI can show what an untouched scope inherits.
    // Only the feed metadata is needed here, so take the cheap catalogue rather
    // than resolving (and parsing) every feed's domains.
    let list_catalog: Vec<ListObjectRow> = lists
        .block_feed_catalog()
        .into_iter()
        .map(|feed| ListObjectRow {
            id: feed.id,
            label: feed.label,
            global_on: feed.enabled,
        })
        .collect();

    let mut rows: Vec<ClientRow> = Vec::new();
    // A stored device's row, by target, and a seen unnamed client's row, by the
    // address text — so repeated sightings fold into one row each.
    let mut device_index: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut unnamed_index: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();

    for device in &devices {
        let is_range = parse_target(&device.target).is_some_and(|m| m.is_range());
        device_index.insert(device.target.clone(), rows.len());
        rows.push(ClientRow {
            target: device.target.clone(),
            is_range,
            name: Some(device.name.clone()),
            note: device.note.clone(),
            kind: device.kind,
            known: true,
            count: 0,
            last_seen_ms: None,
            active: false,
            group: device.group.clone(),
            policy: Some(device.policy.clone()),
        });
    }

    for activity in store.client_activity() {
        match resolver.resolve(activity.client) {
            Some(device) => {
                let row = &mut rows[device_index[&device.target]];
                row.count += activity.count;
                row.last_seen_ms = Some(row.last_seen_ms.map_or(activity.last_seen_ms, |seen| {
                    seen.max(activity.last_seen_ms)
                }));
            }
            None => {
                let key = activity.client.to_string();
                match unnamed_index.get(&key) {
                    Some(&pos) => {
                        let row = &mut rows[pos];
                        row.count += activity.count;
                        row.last_seen_ms =
                            Some(row.last_seen_ms.map_or(activity.last_seen_ms, |seen| {
                                seen.max(activity.last_seen_ms)
                            }));
                    }
                    None => {
                        unnamed_index.insert(key.clone(), rows.len());
                        rows.push(ClientRow {
                            target: key,
                            is_range: false,
                            name: None,
                            note: None,
                            kind: DeviceKind::Other,
                            known: false,
                            count: activity.count,
                            last_seen_ms: Some(activity.last_seen_ms),
                            active: false,
                            group: None,
                            policy: None,
                        });
                    }
                }
            }
        }
    }

    for row in &mut rows {
        row.active = row.last_seen_ms.is_some_and(|seen| seen >= cutoff);
    }
    // Most recently seen first (never-seen named devices, last_seen None, sort to
    // the end); ties broken by target for a stable order.
    rows.sort_by(|a, b| {
        b.last_seen_ms
            .unwrap_or(i64::MIN)
            .cmp(&a.last_seen_ms.unwrap_or(i64::MIN))
            .then_with(|| a.target.cmp(&b.target))
    });

    ClientsView {
        clients: rows,
        groups: clients.groups(),
        lists: list_catalog,
        services: service_catalog(config),
        active_window_secs,
    }
}

/// The devices view: named devices and recently seen unnamed clients.
async fn get_clients(
    State(store): State<Store>,
    State(clients): State<ClientStore>,
    State(config): State<ConfigStore>,
    State(lists): State<ListStore>,
) -> Json<ClientsView> {
    Json(clients_view(&store, &clients, &config, &lists))
}

/// The policy part of a device write: its group and its own delta. Optional on
/// the body — when omitted, a device's existing group and delta are left
/// untouched (so an older UI that only renames a device keeps its policy).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DevicePolicyInput {
    /// The group to put the device in, or `null`/absent for ungrouped.
    #[serde(default)]
    group: Option<String>,
    /// The device's own delta, layered on its group and the global default.
    #[serde(flatten)]
    delta: PolicyDelta,
}

/// Add a device, or replace the name/note/kind of one that already matches the
/// same target. When `policy` is present, its group and delta are applied too.
#[derive(Deserialize)]
struct ClientBody {
    target: String,
    name: String,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    kind: DeviceKind,
    #[serde(default)]
    policy: Option<DevicePolicyInput>,
}

async fn set_client(
    State(store): State<Store>,
    State(clients): State<ClientStore>,
    State(config): State<ConfigStore>,
    State(lists): State<ListStore>,
    Json(body): Json<ClientBody>,
) -> Result<Json<ClientsView>, (StatusCode, String)> {
    clients
        .set(&body.target, &body.name, body.note.as_deref(), body.kind)
        .map_err(client_error)?;
    if let Some(mut policy) = body.policy {
        normalise_allows(&mut policy.delta.allow);
        clients
            .set_device_policy(&body.target, policy.group.as_deref(), policy.delta)
            .map_err(client_error)?;
    }
    Ok(Json(clients_view(&store, &clients, &config, &lists)))
}

/// Re-point a device at a new target and replace its name/note/kind, keyed by
/// its old target. When `policy` is present, its group and delta are applied to
/// the device at its new target.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClientEditBody {
    old_target: String,
    target: String,
    name: String,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    kind: DeviceKind,
    #[serde(default)]
    policy: Option<DevicePolicyInput>,
}

async fn edit_client(
    State(store): State<Store>,
    State(clients): State<ClientStore>,
    State(config): State<ConfigStore>,
    State(lists): State<ListStore>,
    Json(body): Json<ClientEditBody>,
) -> Result<Json<ClientsView>, (StatusCode, String)> {
    clients
        .edit(
            &body.old_target,
            &body.target,
            &body.name,
            body.note.as_deref(),
            body.kind,
        )
        .map_err(client_error)?;
    if let Some(mut policy) = body.policy {
        normalise_allows(&mut policy.delta.allow);
        clients
            .set_device_policy(&body.target, policy.group.as_deref(), policy.delta)
            .map_err(client_error)?;
    }
    Ok(Json(clients_view(&store, &clients, &config, &lists)))
}

/// Remove a device by its target.
#[derive(Deserialize)]
struct ClientTargetBody {
    target: String,
}

async fn remove_client(
    State(store): State<Store>,
    State(clients): State<ClientStore>,
    State(config): State<ConfigStore>,
    State(lists): State<ListStore>,
    Json(body): Json<ClientTargetBody>,
) -> Result<Json<ClientsView>, (StatusCode, String)> {
    clients.remove(&body.target).map_err(client_error)?;
    Ok(Json(clients_view(&store, &clients, &config, &lists)))
}

/// The devices/groups view, groups alone — returned by the group endpoints so the
/// UI refreshes the whole picture after a group change.
async fn get_groups(
    State(store): State<Store>,
    State(clients): State<ClientStore>,
    State(config): State<ConfigStore>,
    State(lists): State<ListStore>,
) -> Json<ClientsView> {
    Json(clients_view(&store, &clients, &config, &lists))
}

/// Create a group with the given name and delta.
#[derive(Deserialize)]
struct GroupBody {
    name: String,
    #[serde(flatten)]
    policy: PolicyDelta,
}

async fn add_group(
    State(store): State<Store>,
    State(clients): State<ClientStore>,
    State(config): State<ConfigStore>,
    State(lists): State<ListStore>,
    Json(mut body): Json<GroupBody>,
) -> Result<Json<ClientsView>, (StatusCode, String)> {
    normalise_allows(&mut body.policy.allow);
    clients
        .add_group(&body.name, body.policy)
        .map_err(client_error)?;
    Ok(Json(clients_view(&store, &clients, &config, &lists)))
}

/// Freigaben (URL, `@@||x^` ...) auf den Host bringen und entdoppeln, damit
/// jeder Node, auch ein aelterer im Cluster, sie gleich liest. Nicht lesbare
/// Eintraege bleiben wie eingegeben.
fn normalise_allows(allow: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    let entries = std::mem::take(allow);
    for entry in entries {
        let entry = justdns_filter::parse_allow_rule(&entry).unwrap_or(entry);
        if seen.insert(entry.clone()) {
            allow.push(entry);
        }
    }
}

/// Rename a group and replace its delta, keyed by its id.
#[derive(Deserialize)]
struct GroupEditBody {
    id: String,
    name: String,
    #[serde(flatten)]
    policy: PolicyDelta,
}

async fn edit_group(
    State(store): State<Store>,
    State(clients): State<ClientStore>,
    State(config): State<ConfigStore>,
    State(lists): State<ListStore>,
    Json(mut body): Json<GroupEditBody>,
) -> Result<Json<ClientsView>, (StatusCode, String)> {
    normalise_allows(&mut body.policy.allow);
    clients
        .edit_group(&body.id, &body.name, body.policy)
        .map_err(client_error)?;
    Ok(Json(clients_view(&store, &clients, &config, &lists)))
}

/// Delete a group by id; devices that referenced it become ungrouped.
#[derive(Deserialize)]
struct GroupIdBody {
    id: String,
}

async fn remove_group(
    State(store): State<Store>,
    State(clients): State<ClientStore>,
    State(config): State<ConfigStore>,
    State(lists): State<ListStore>,
    Json(body): Json<GroupIdBody>,
) -> Result<Json<ClientsView>, (StatusCode, String)> {
    clients.remove_group(&body.id).map_err(client_error)?;
    Ok(Json(clients_view(&store, &clients, &config, &lists)))
}

/// Everything the schedules view shows: just the list of schedules. The target
/// group/device catalogue the editor needs is the devices view (`/api/clients`).
#[derive(Serialize)]
struct SchedulesView {
    schedules: Vec<Schedule>,
}

/// List every schedule.
async fn get_schedules(State(schedules): State<ScheduleStore>) -> Json<SchedulesView> {
    Json(SchedulesView {
        schedules: schedules.view(),
    })
}

/// Create a schedule from a draft (no id — the store assigns one).
async fn add_schedule(
    State(schedules): State<ScheduleStore>,
    State(clients): State<ClientStore>,
    Json(mut draft): Json<ScheduleDraft>,
) -> Result<Json<SchedulesView>, (StatusCode, String)> {
    validate_schedule_target(&draft.target, &clients)?;
    normalise_allows(&mut draft.effect.delta.allow);
    schedules.add(draft).map_err(schedule_error)?;
    Ok(Json(SchedulesView {
        schedules: schedules.view(),
    }))
}

/// Replace a schedule, keyed by its id.
async fn edit_schedule(
    State(schedules): State<ScheduleStore>,
    State(clients): State<ClientStore>,
    Json(mut body): Json<Schedule>,
) -> Result<Json<SchedulesView>, (StatusCode, String)> {
    validate_schedule_target(&body.target, &clients)?;
    normalise_allows(&mut body.effect.delta.allow);
    let id = body.id.clone();
    schedules
        .edit(&id, ScheduleDraft::from(body))
        .map_err(schedule_error)?;
    Ok(Json(SchedulesView {
        schedules: schedules.view(),
    }))
}

/// Delete a schedule by id.
#[derive(Deserialize)]
struct ScheduleIdBody {
    id: String,
}

async fn remove_schedule(
    State(schedules): State<ScheduleStore>,
    Json(body): Json<ScheduleIdBody>,
) -> Result<Json<SchedulesView>, (StatusCode, String)> {
    schedules.remove(&body.id).map_err(schedule_error)?;
    Ok(Json(SchedulesView {
        schedules: schedules.view(),
    }))
}

/// A group-scoped schedule must name a group that exists; a device target's form
/// is validated by the store. Keeps a schedule from pointing at a missing group.
fn validate_schedule_target(
    target: &ScheduleTarget,
    clients: &ClientStore,
) -> Result<(), (StatusCode, String)> {
    if target.scope == TargetScope::Group {
        if let Some(id) = &target.id {
            if !clients.groups().iter().any(|group| &group.id == id) {
                return Err((StatusCode::BAD_REQUEST, format!("no group with id '{id}'")));
            }
        }
    }
    Ok(())
}

/// Map a schedule-store error to an HTTP status: not-found for an unknown id,
/// server error for IO/parse trouble, bad-request for a rejected draft.
fn schedule_error(error: ScheduleError) -> (StatusCode, String) {
    match error {
        ScheduleError::Unknown(_) => (StatusCode::NOT_FOUND, error.to_string()),
        ScheduleError::Io { .. } | ScheduleError::Parse { .. } => {
            (StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
        _ => (StatusCode::BAD_REQUEST, error.to_string()),
    }
}

/// Switch a rewrite on or off by name.
#[derive(Deserialize)]
struct RewriteEnabledBody {
    name: String,
    enabled: bool,
}

async fn set_rewrite_enabled(
    State(rewrites): State<RewriteStore>,
    Json(body): Json<RewriteEnabledBody>,
) -> Result<Json<RewritesView>, (StatusCode, String)> {
    rewrites
        .set_enabled(&body.name, body.enabled)
        .map_err(rewrite_error)?;
    Ok(Json(rewrites.view()))
}

/// Remove a rewrite by name.
#[derive(Deserialize)]
struct RewriteNameBody {
    name: String,
}

async fn remove_rewrite(
    State(rewrites): State<RewriteStore>,
    Json(body): Json<RewriteNameBody>,
) -> Result<Json<RewritesView>, (StatusCode, String)> {
    rewrites.remove(&body.name).map_err(rewrite_error)?;
    Ok(Json(rewrites.view()))
}

/// Drop every entry in the DNS response cache. Returns 204 on success.
async fn clear_cache(
    State(state): State<AppState>,
    identity: Identity,
) -> StatusCode {
    state.cache.clear();
    record(
        &state,
        AuditEntry::success(&identity.username, "cache.clear"),
    );
    StatusCode::NO_CONTENT
}

/// The troubleshooting blocking-pause state: the deadline in Unix milliseconds
/// while a pause is in force, or `null` when blocking is active. An expired
/// deadline reports as active, so the UI never shows a stale countdown.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BlockingState {
    paused_until_ms: Option<u64>,
}

/// Read the current blocking-pause state. Open to any signed-in user so the
/// paused banner and countdown show for everyone, not just admins.
async fn blocking_pause_state(State(config): State<ConfigStore>) -> Json<BlockingState> {
    Json(BlockingState {
        paused_until_ms: config.blocking_pause_until_ms(),
    })
}

/// How long to pause all blocking, in seconds.
#[derive(Deserialize)]
struct PauseRequest {
    seconds: u64,
}

/// Pause all blocking (lists, phishing and CNAME uncloaking) for the requested
/// span. Admin only and audited. The span is capped so a typo cannot leave the
/// network unprotected for weeks; the pause also expires on its own and is
/// cleared by a restart.
async fn blocking_pause(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<PauseRequest>,
) -> Result<Json<BlockingState>, (StatusCode, String)> {
    // A full day is plenty for troubleshooting and bounds the blast radius of a
    // mistaken custom duration. Zero is rejected — resume clears a pause.
    const MAX_PAUSE_SECS: u64 = 24 * 60 * 60;
    if body.seconds == 0 || body.seconds > MAX_PAUSE_SECS {
        return Err((
            StatusCode::BAD_REQUEST,
            "pause duration must be between 1 second and 24 hours".into(),
        ));
    }
    let until = state.config.pause_blocking(body.seconds);
    // Flush the DNS cache so a name that was being answered from a stale or
    // negative cache entry (for example a blocked domain that had a cached empty
    // answer) resolves fresh on the very next query, instead of serving the old
    // cached answer until its TTL runs out. Without this, "turn protection off"
    // appears not to work for anything already in the cache.
    state.cache.clear();
    record(
        &state,
        AuditEntry::success(&identity.username, "blocking.pause")
            .detail(format!("{}s", body.seconds)),
    );
    Ok(Json(BlockingState {
        paused_until_ms: Some(until),
    }))
}

/// Clear a blocking pause at once, so protection resumes. Admin only and audited.
async fn blocking_resume(State(state): State<AppState>, identity: Identity) -> Json<BlockingState> {
    state.config.resume_blocking();
    record(
        &state,
        AuditEntry::success(&identity.username, "blocking.resume"),
    );
    Json(BlockingState {
        paused_until_ms: None,
    })
}

/// The state of the encrypted client-DNS endpoints, for the settings view.
/// `available` is false when TLS could not be prepared, which disables the
/// section in the UI. The certificates themselves live in the certificate store
/// (`/api/certs`); here DoT and DoH only record which one each selects.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TlsStatus {
    available: bool,
    dot_enabled: bool,
    doh_enabled: bool,
    hostname: String,
    /// The certificate id DoT serves (empty string = the store default).
    dot_cert_id: String,
    /// The certificate id DoH serves (empty string = the store default).
    doh_cert_id: String,
    dot_port: u16,
    doh_port: u16,
    /// Dashboard over HTTPS (same on every node).
    web_https_enabled: bool,
    web_https_cert_id: String,
    web_https_redirect: bool,
    web_https_port: u16,
    web_port: u16,
    web_https_running: bool,
    /// Ob diese Node schon einmal selbst ueber HTTPS erreicht wurde. Falsch
    /// heisst meist: der Port ist nach aussen nicht veroeffentlicht.
    web_https_reachable: bool,
    web_https_error: Option<String>,
}

/// Build the encrypted-DNS status from the live settings.
fn tls_status(state: &AppState) -> TlsStatus {
    let all = state.config.get();
    let settings = all.encrypted_dns;
    let web = all.web_https;
    let live = state.web_https.status();
    TlsStatus {
        web_https_enabled: web.enabled,
        web_https_cert_id: web.cert_id.unwrap_or_default(),
        web_https_redirect: web.redirect_http,
        web_https_port: state.web_https.port(),
        web_port: state.web_port,
        web_https_running: live.running,
        web_https_reachable: state.web_https.reachable(),
        web_https_error: live.error,
        available: state.certs.is_some(),
        dot_enabled: settings.dot_enabled,
        doh_enabled: settings.doh_enabled,
        hostname: settings.hostname,
        dot_cert_id: settings.dot_cert_id.unwrap_or_default(),
        doh_cert_id: settings.doh_cert_id.unwrap_or_default(),
        dot_port: state.dot_port,
        doh_port: state.doh_port,
    }
}

/// The current encrypted-DNS status for the settings view.
async fn get_tls(State(state): State<AppState>) -> Json<TlsStatus> {
    Json(tls_status(&state))
}

/// Set which endpoints are on, the hostname and which stored certificate each
/// serves. Persisted and applied live by the binary's supervisor (start/stop the
/// listeners, swap the served certificate).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TlsSettingsBody {
    dot_enabled: bool,
    doh_enabled: bool,
    hostname: String,
    #[serde(default)]
    dot_cert_id: Option<String>,
    #[serde(default)]
    doh_cert_id: Option<String>,
    /// Absent = keep.
    #[serde(default)]
    web_https_enabled: Option<bool>,
    #[serde(default)]
    web_https_cert_id: Option<String>,
    #[serde(default)]
    web_https_redirect: Option<bool>,
}

async fn put_tls(
    State(state): State<AppState>,
    identity: Identity,
    https: Option<axum::Extension<web_https::ViaHttps>>,
    Json(body): Json<TlsSettingsBody>,
) -> Result<Json<TlsStatus>, (StatusCode, String)> {
    let Some(store) = state.certs.as_ref() else {
        return Err(certs_unavailable());
    };
    let mut settings = state.config.get();
    settings.encrypted_dns.dot_enabled = body.dot_enabled;
    settings.encrypted_dns.doh_enabled = body.doh_enabled;
    settings.encrypted_dns.hostname = body.hostname.trim().to_owned();
    settings.encrypted_dns.dot_cert_id = blank_to_none(body.dot_cert_id);
    settings.encrypted_dns.doh_cert_id = blank_to_none(body.doh_cert_id);
    if let Some(enabled) = body.web_https_enabled {
        settings.web_https.enabled = enabled;
    }
    if let Some(cert_id) = body.web_https_cert_id {
        let cert_id = blank_to_none(Some(cert_id));
        if cert_id.as_deref().is_some_and(|id| !store.exists(id)) {
            return Err((StatusCode::BAD_REQUEST, "unknown certificate".into()));
        }
        settings.web_https.cert_id = cert_id;
    }
    if let Some(redirect) = body.web_https_redirect {
        // Switching it on over HTTPS proves the port is reachable.
        if redirect && !settings.web_https.redirect_http && https.is_none() {
            return Err((
                StatusCode::CONFLICT,
                "open the dashboard over HTTPS first, then switch on the redirect".into(),
            ));
        }
        settings.web_https.redirect_http = redirect;
    }
    let web = &settings.web_https;
    let detail = format!(
        "dot={} doh={} webHttps={} redirect={}",
        body.dot_enabled, body.doh_enabled, web.enabled, web.redirect_http
    );
    state
        .config
        .set(settings)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    record(
        &state,
        AuditEntry::success(&identity.username, "tls.update").detail(detail),
    );
    Ok(Json(tls_status(&state)))
}

/// Build and download an Apple configuration profile (`.mobileconfig`) that points
/// iOS/iPadOS at this server's DNS-over-TLS endpoint. iOS has no "Private DNS"
/// switch like Android; encrypted client DNS is set up through a profile carrying a
/// managed DNS-settings payload (`DNSProtocol = TLS`, `ServerName` = the DoT
/// hostname). The profile is unsigned, so iOS shows a one-time "not verified" note
/// on install, which is expected for a self-hosted profile. Readable like the rest
/// of `/api/tls` (it carries a hostname, not a secret).
async fn download_ios_profile(
    State(state): State<AppState>,
) -> Result<Response, (StatusCode, String)> {
    if state.certs.is_none() {
        return Err(certs_unavailable());
    }
    let hostname = state.config.get().encrypted_dns.hostname.trim().to_owned();
    if hostname.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "set a hostname under Encryption before downloading the iOS profile".to_owned(),
        ));
    }
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/x-apple-aspen-config".to_owned(),
            ),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"justdns-dot.mobileconfig\"".to_owned(),
            ),
        ],
        ios_dot_profile(&hostname),
    )
        .into_response())
}

/// Render the DNS-over-TLS `.mobileconfig` for `hostname`. Pure (no I/O), so it is
/// unit-tested directly. The payload UUIDs are derived from the hostname so a
/// re-download keeps the same identifiers and iOS replaces the installed profile in
/// place instead of stacking duplicates.
fn ios_dot_profile(hostname: &str) -> String {
    let host_xml = xml_escape(hostname);
    let top_uuid = stable_uuid(&format!("justdns-dot-top:{hostname}"));
    let dns_uuid = stable_uuid(&format!("justdns-dot-dns:{hostname}"));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>PayloadContent</key>
	<array>
		<dict>
			<key>DNSSettings</key>
			<dict>
				<key>DNSProtocol</key>
				<string>TLS</string>
				<key>ServerName</key>
				<string>{host_xml}</string>
			</dict>
			<key>PayloadDescription</key>
			<string>DNS-over-TLS via JustDNS ({host_xml})</string>
			<key>PayloadDisplayName</key>
			<string>JustDNS (DNS-over-TLS)</string>
			<key>PayloadIdentifier</key>
			<string>at.justfuture.justdns.dot</string>
			<key>PayloadType</key>
			<string>com.apple.dnsSettings.managed</string>
			<key>PayloadUUID</key>
			<string>{dns_uuid}</string>
			<key>PayloadVersion</key>
			<integer>1</integer>
		</dict>
	</array>
	<key>PayloadDescription</key>
	<string>Richtet JustDNS als verschluesselten DNS-over-TLS-Resolver ein.</string>
	<key>PayloadDisplayName</key>
	<string>JustDNS verschluesseltes DNS ({host_xml})</string>
	<key>PayloadIdentifier</key>
	<string>at.justfuture.justdns</string>
	<key>PayloadType</key>
	<string>Configuration</string>
	<key>PayloadUUID</key>
	<string>{top_uuid}</string>
	<key>PayloadVersion</key>
	<integer>1</integer>
</dict>
</plist>
"#
    )
}

/// A deterministic, dependency-free UUID-shaped identifier for `seed`. Not a real
/// v4/v5 UUID, but a well-formed UUID string: two FNV-1a passes over the seed give
/// 128 bits, formatted 8-4-4-4-12. Stable for a given seed, so the profile keeps
/// the same UUIDs across downloads.
fn stable_uuid(seed: &str) -> String {
    fn fnv1a(bytes: &[u8], mut hash: u64) -> u64 {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }
    let hi = fnv1a(seed.as_bytes(), 0xcbf2_9ce4_8422_2325);
    let lo = fnv1a(seed.as_bytes(), 0x8422_2325_cbf2_9ce4);
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&hi.to_be_bytes());
    b[8..].copy_from_slice(&lo.to_be_bytes());
    format!(
        "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

/// Minimal XML text escaping for values placed into the profile.
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A stored certificate as the dashboard sees it: the store's derived facts plus
/// which features currently select it (so the UI can mark it "in use" and warn
/// before a delete).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CertListItem {
    #[serde(flatten)]
    info: CertInfo,
    /// Feature ids that select this certificate: `dot`, `doh`, `portal`.
    used_by: Vec<String>,
}

/// A PEM chain + key body, for an upload or a renewal.
#[derive(Deserialize)]
struct CertKeyBody {
    cert: String,
    key: String,
}

/// Create a certificate: upload a chain + key (both PEM) when `cert` and `key`
/// are given, otherwise mint a self-signed one for `hostname` (falling back to
/// the encrypted-DNS hostname). The certificate is named `name`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateCertBody {
    name: String,
    #[serde(default)]
    cert: Option<String>,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    hostname: Option<String>,
}

/// The error returned when TLS could not be prepared on this instance.
fn certs_unavailable() -> (StatusCode, String) {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "encrypted DNS is unavailable on this instance".to_owned(),
    )
}

/// Treat an empty selection as "no selection" (the store default).
fn blank_to_none(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty())
}

/// Which features select the certificate `id`, accounting for an empty selection
/// meaning the store default.
fn cert_usage(settings: &Settings, id: &str, default_id: Option<&str>) -> Vec<String> {
    let selects = |choice: &Option<String>| match choice.as_deref() {
        Some(chosen) if !chosen.is_empty() => chosen == id,
        _ => default_id == Some(id),
    };
    let mut used = Vec::new();
    if selects(&settings.encrypted_dns.dot_cert_id) {
        used.push("dot".to_owned());
    }
    if selects(&settings.encrypted_dns.doh_cert_id) {
        used.push("doh".to_owned());
    }
    if selects(&settings.portal.cert_id) {
        used.push("portal".to_owned());
    }
    if settings.web_https.enabled && selects(&settings.web_https.cert_id) {
        used.push("webUi".to_owned());
    }
    used
}

/// Certificate links of rewrites and zone entries: kind, name, link.
pub(crate) fn cert_links(state: &AppState) -> Vec<(&'static str, String, CertLink)> {
    let mut out = Vec::new();
    for rewrite in state.rewrites.snapshot() {
        if !rewrite.cert.is_empty() {
            out.push(("rewrite", rewrite.name, rewrite.cert));
        }
    }
    for zone in state.zones.snapshot() {
        for entry in zone.records {
            if !entry.cert.is_empty() {
                let name = justdns_zone::full_name(&zone.name, &entry.label);
                out.push(("zone", name, entry.cert));
            }
        }
    }
    for entry in state.port.snapshot() {
        if !entry.cert.is_empty() {
            out.push(("port", justport::host_of(&entry.name), entry.cert));
        }
    }
    out
}

/// `rewrite` / `zone` when such entries link the stored certificate `id`.
fn cert_link_kinds(links: &[(&'static str, String, CertLink)], id: &str) -> Vec<String> {
    let mut kinds: Vec<String> = Vec::new();
    for (kind, _, link) in links {
        if link.cert_id.as_deref() == Some(id) && !kinds.iter().any(|k| k == kind) {
            kinds.push((*kind).to_owned());
        }
    }
    kinds
}

/// Rewrites and zone entries whose link matches, for refusal messages.
pub(crate) fn cert_link_users(
    state: &AppState,
    matches: impl Fn(&CertLink) -> bool,
) -> Vec<String> {
    cert_links(state)
        .into_iter()
        .filter(|(_, _, link)| matches(link))
        .map(|(kind, name, _)| match kind {
            "rewrite" => format!("rewrite {name}"),
            "port" => format!("JustPort {name}"),
            _ => format!("zone entry {name}"),
        })
        .collect()
}

/// A new link must point at a stored certificate or an existing order; one in
/// `kept` (already stored) may dangle.
pub(crate) fn check_cert_link(
    state: &AppState,
    link: &CertLink,
    kept: &[CertLink],
) -> Result<CertLink, (StatusCode, String)> {
    let link = link.cleaned().ok_or((
        StatusCode::BAD_REQUEST,
        "invalid certificate link".to_owned(),
    ))?;
    if link.is_empty() || kept.contains(&link) {
        return Ok(link);
    }
    if let Some(id) = &link.cert_id {
        if !state.certs.as_ref().is_some_and(|store| store.exists(id)) {
            return Err((StatusCode::BAD_REQUEST, "unknown certificate".to_owned()));
        }
    }
    if let Some(id) = &link.acme_order_id {
        if !justacme::has_order(&state.acme, id) {
            return Err((
                StatusCode::BAD_REQUEST,
                "unknown JustACME certificate".to_owned(),
            ));
        }
    }
    Ok(link)
}

/// The full catalogue with usage, for the certificates page and the selectors.
pub(crate) fn cert_list(state: &AppState) -> Result<Vec<CertListItem>, (StatusCode, String)> {
    let store = state.certs.clone().ok_or_else(certs_unavailable)?;
    let settings = state.config.get();
    let default_id = store.default_id();
    let managed = justacme::managed_cert_ids(&state.acme);
    let links = cert_links(state);
    Ok(store
        .list()
        .into_iter()
        .map(|info| {
            let mut used_by = cert_usage(&settings, &info.id, default_id.as_deref());
            if managed.iter().any(|(id, _)| *id == info.id) {
                used_by.push("acme".to_owned());
            }
            used_by.extend(cert_link_kinds(&links, &info.id));
            CertListItem { info, used_by }
        })
        .collect())
}

/// List the stored certificates.
async fn list_certs(
    State(state): State<AppState>,
) -> Result<Json<Vec<CertListItem>>, (StatusCode, String)> {
    Ok(Json(cert_list(&state)?))
}

/// Create a certificate (upload or mint) and return the refreshed catalogue.
async fn create_cert(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<CreateCertBody>,
) -> Result<Json<Vec<CertListItem>>, (StatusCode, String)> {
    let user = identity.username.clone();
    let name = body.name.trim().to_owned();
    let result = create_cert_inner(&state, identity, body).await;
    audit_failure(&state, &user, "certs.create", Some(&name), result)
}

async fn create_cert_inner(
    state: &AppState,
    identity: Identity,
    body: CreateCertBody,
) -> Result<Json<Vec<CertListItem>>, (StatusCode, String)> {
    let state = state.clone();
    let store = state.certs.clone().ok_or_else(certs_unavailable)?;
    let name = body.name.trim();
    if name.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "a name is required".to_owned()));
    }
    let (id, action) = match (body.cert, body.key) {
        (Some(cert), Some(key)) => {
            let id = store
                .upload(name, &cert, &key)
                .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?;
            (id, "certs.upload")
        }
        _ => {
            let hostname = body.hostname.unwrap_or_default();
            let hostname = if hostname.trim().is_empty() {
                state.config.get().encrypted_dns.hostname
            } else {
                hostname
            };
            let id = store
                .generate(name, hostname.trim(), &[])
                .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
            (id, "certs.generate")
        }
    };
    // Issued names in the audit: the CA is trusted for any name.
    let names = store
        .info(&id)
        .map(|info| info.sans.join(", "))
        .unwrap_or_default();
    record(
        &state,
        AuditEntry::success(&identity.username, action)
            .target(&id)
            .detail(names),
    );
    Ok(Json(cert_list(&state)?))
}

/// Replace a certificate in place with an uploaded, currently-valid chain + key.
async fn renew_cert(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<CertKeyBody>,
) -> Result<Json<Vec<CertListItem>>, (StatusCode, String)> {
    let store = state.certs.clone().ok_or_else(certs_unavailable)?;
    let renewed = store
        .renew(&id, &body.cert, &body.key)
        .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()));
    audit_failure(
        &state,
        &identity.username,
        "certs.renew",
        Some(&id),
        renewed,
    )?;
    // A renewed certificate must be served live by whatever selected it.
    if let Some(reload) = &state.cert_reload {
        reload();
    }
    record(
        &state,
        AuditEntry::success(&identity.username, "certs.renew").target(&id),
    );
    Ok(Json(cert_list(&state)?))
}

/// Remove a certificate. Refused while any feature still selects it. A
/// JustACME certificate is revoked at its CA first (`force`: delete anyway).
async fn delete_cert(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Query(query): Query<justacme::DeleteQuery>,
) -> Result<Json<Vec<CertListItem>>, (StatusCode, String)> {
    let store = state.certs.clone().ok_or_else(certs_unavailable)?;
    let settings = state.config.get();
    let mut used_by = cert_usage(&settings, &id, store.default_id().as_deref());
    used_by.extend(
        justacme::managed_cert_ids(&state.acme)
            .into_iter()
            .filter(|(cert, _)| *cert == id)
            .map(|(_, name)| format!("JustACME \"{name}\"")),
    );
    used_by.extend(cert_link_users(&state, |link| {
        link.cert_id.as_deref() == Some(id.as_str())
    }));
    let mut revoked = None;
    // Last certificate: delete refuses it, so never revoke it either.
    if used_by.is_empty()
        && store.list().len() > 1
        && let Some(info) = store.info(&id).filter(|i| i.kind == CertKind::Acme && !i.expired)
    {
        let pair = store.pair(&info.id);
        let outcome = tokio::task::spawn_blocking(move || {
            let (cert_pem, key_pem) = pair.ok_or("certificate unreadable")?;
            let key_pem = zeroize::Zeroizing::new(key_pem);
            let ca = justdns_acme::ca_of(&cert_pem).ok_or("issuing CA unknown")?;
            justdns_acme::revoke(ca, &cert_pem, &key_pem).map_err(|e| e.to_string())
        })
        .await
        .unwrap_or_else(|_| Err("revocation task failed".to_owned()));
        revoked = Some(match outcome {
            Ok(()) => "revoked",
            Err(message) if query.force() => {
                warn!(%id, %message, "certificate deleted without revocation");
                "not revoked"
            }
            Err(message) => {
                return Err((
                    StatusCode::BAD_GATEWAY,
                    format!("revocation failed: {message}"),
                ));
            }
        });
    }
    let deleted = if used_by.is_empty() {
        store
            .delete(&id)
            .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))
    } else {
        Err((
            StatusCode::CONFLICT,
            format!("certificate is in use by {}", used_by.join(", ")),
        ))
    };
    audit_failure(
        &state,
        &identity.username,
        "certs.delete",
        Some(&id),
        deleted,
    )?;
    if let Some(reload) = &state.cert_reload {
        reload();
    }
    let mut entry = AuditEntry::success(&identity.username, "certs.delete").target(&id);
    if let Some(revoked) = revoked {
        entry = entry.detail(revoked);
    }
    record(&state, entry);
    Ok(Json(cert_list(&state)?))
}

/// Download a minted certificate's local CA (PEM) so clients can trust it. An
/// uploaded certificate has no CA and returns 404.
async fn download_cert_ca(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, (StatusCode, String)> {
    let store = state.certs.clone().ok_or_else(certs_unavailable)?;
    match store
        .ca_pem(&id)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?
    {
        Some(pem) => Ok((
            [
                (header::CONTENT_TYPE, "application/x-pem-file".to_owned()),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"justdns-ca.pem\"".to_owned(),
                ),
            ],
            pem,
        )
            .into_response()),
        None => Err((
            StatusCode::NOT_FOUND,
            "no local CA, the certificate was uploaded".to_owned(),
        )),
    }
}

/// The marker a backup file carries so a restore can tell it is ours.
const BACKUP_APP: &str = "justdns";
/// The file kind, in case JustDNS ever exports something else one day.
const BACKUP_KIND: &str = "backup";
/// The backup format version. Bumped only on a breaking shape change, so a
/// restore can refuse a file it does not understand.
const BACKUP_VERSION: u32 = 1;

/// A full configuration backup: everything the user sets in the UI that lives
/// on the data volume — their settings, lists and rewrites — in one versioned
/// envelope. The query log and the feed caches are left out: they are history
/// and regenerable, not setup. Accounts (hash, role, MFA, tokens) and
/// JustConnect keys and passwords are in it, so a restore brings logins and
/// connections back; the file is therefore always sealed (password or node key).
/// `app`/`kind`/`version` let a restore reject a foreign or future-format file
/// before it touches anything.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Backup {
    app: String,
    kind: String,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created_at_ms: Option<u64>,
    settings: Settings,
    lists: UserLists,
    rewrites: Vec<Rewrite>,
    /// Reusable address objects the rewrites can reference. Defaults to empty so
    /// a backup written by an older build (version 1 without this field) still
    /// restores.
    #[serde(default)]
    aliases: Vec<Alias>,
    /// Named clients (devices). Defaults to empty so a backup written by an older
    /// build (version 1 without this field) still restores.
    #[serde(default)]
    clients: Vec<Device>,
    /// Device groups and their policy deltas. Defaults to empty so a backup
    /// written before groups existed (version 1 without this field) still
    /// restores; devices in it simply resolve to the global default.
    #[serde(default)]
    groups: Vec<Group>,
    /// Schedules (recurring time windows). Defaults to empty so a backup written
    /// before schedules existed (version 1 without this field) still restores.
    #[serde(default)]
    schedules: Vec<Schedule>,
    /// JustPort short names. Defaults to empty for older backups.
    #[serde(default)]
    justport: Vec<justport::PortEntry>,
    /// JustZone zones. Absent in older backups: zones stay as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    zones: Option<Vec<justdns_zone::Zone>>,
    /// Accounts. Empty in older backups: restore keeps the current ones.
    #[serde(default)]
    users: Vec<User>,
    /// JustConnect incl. secrets. Missing in older backups: left as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    justconnect: Option<connect::ConnectBackup>,
    /// JustACME incl. secrets. Missing in older backups: left as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    justacme: Option<justacme::AcmeBackup>,
}

/// The download-backup request body: the password the file is encrypted with.
/// Required — a backup leaves the server and must never be readable in the clear.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportRequest {
    password: String,
}

/// Export the whole UI-set configuration as one **password-encrypted** download.
/// The password is mandatory: a downloaded backup may be stored anywhere, so it is
/// sealed (Argon2id + ChaCha20-Poly1305) and is useless without the password. The
/// `Content-Disposition` header makes the browser save it.
async fn export_backup(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<ExportRequest>,
) -> Result<Response, (StatusCode, String)> {
    let result = export_backup_inner(&state, request).await;
    if result.is_ok() {
        record(
            &state,
            AuditEntry::success(&identity.username, "backup.export"),
        );
    }
    audit_failure(&state, &identity.username, "backup.export", None, result)
}

async fn export_backup_inner(
    state: &AppState,
    request: ExportRequest,
) -> Result<Response, (StatusCode, String)> {
    if request.password.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "a backup password is required".to_owned(),
        ));
    }
    let mut backup =
        build_backup(state).map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error))?;
    // The write-only webhook credential is stripped even though the file is
    // encrypted, so the password alone never reveals it; the admin re-enters it
    // after a restore. (The on-disk pre-update backup keeps it.)
    redact_settings_secrets(&mut backup.settings);
    let json = serde_json::to_vec_pretty(&backup)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    // Sealing derives its key from the password with Argon2id — a deliberate
    // tens-of-milliseconds cost — so it runs on the blocking pool.
    let password = request.password.clone();
    let sealed = blocking(move || justdns_secret::seal_backup(&password, &json)).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"justdns-backup.jdbak\"".to_owned(),
            ),
        ],
        sealed,
    )
        .into_response())
}

/// Restore a backup produced by [`export_backup`]. The envelope is checked
/// first, so a foreign or future-format file is refused with 400 before
/// anything is written. The rewrites are applied first because they are
/// validated as they are stored — an invalid entry rejects the restore before
/// the lists or settings are touched. Each piece takes effect live, without a
/// restart; accounts and JustConnect come back too, the query log stays.
/// The restore request: the backup file's raw bytes (base64) and, for an encrypted
/// backup, its password. A legacy plaintext backup restores with no password.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RestoreRequest {
    /// The raw backup file, base64-encoded (it may be encrypted binary).
    file: String,
    #[serde(default)]
    password: Option<String>,
}

async fn restore_backup(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<RestoreRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let user = identity.username.clone();
    let result = restore_backup_inner(state.clone(), identity, request).await;
    audit_failure(&state, &user, "backup.restore", None, result)
}

async fn restore_backup_inner(
    state: AppState,
    identity: Identity,
    request: RestoreRequest,
) -> Result<StatusCode, (StatusCode, String)> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(request.file.trim())
        .map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                "the backup file is unreadable".to_owned(),
            )
        })?;
    // An encrypted backup needs its password; a legacy plaintext backup restores
    // as-is, so old exports keep working. The password-to-key derivation is
    // Argon2id, so the open runs on the blocking pool.
    let json_bytes = if justdns_secret::is_sealed(&raw) {
        // Pre-update backup without password: only this node's key opens it.
        state.sealer.open(UPDATE_BACKUP_PURPOSE, &raw).ok_or((
            StatusCode::BAD_REQUEST,
            "this backup was made by another node and can only be restored there".to_owned(),
        ))?
    } else if justdns_secret::is_backup_encrypted(&raw) {
        let password = request.password.unwrap_or_default();
        if password.is_empty() {
            return Err((
                StatusCode::BAD_REQUEST,
                "this backup is encrypted, enter its password".to_owned(),
            ));
        }
        blocking(move || {
            justdns_secret::open_backup(&password, &raw).map_err(|error| match error {
                justdns_secret::BackupError::WrongPassword => {
                    (StatusCode::BAD_REQUEST, "wrong backup password".to_owned())
                }
                other => (StatusCode::BAD_REQUEST, other.to_string()),
            })
        })
        .await??
    } else {
        raw
    };
    let backup: Backup = serde_json::from_slice(&json_bytes).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            "this is not a JustDNS backup file".to_owned(),
        )
    })?;

    let (config, lists, rewrites, clients, schedules, port, zones) = (
        &state.config,
        &state.lists,
        &state.rewrites,
        &state.clients,
        &state.schedules,
        &state.port,
        &state.zones,
    );
    if backup.app != BACKUP_APP || backup.kind != BACKUP_KIND {
        return Err((
            StatusCode::BAD_REQUEST,
            "this is not a JustDNS backup file".to_owned(),
        ));
    }
    if backup.version != BACKUP_VERSION {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("unsupported backup version {}", backup.version),
        ));
    }

    // Snapshot every store before touching it, so a failure partway through rolls
    // back to the pre-restore state instead of leaving a half-applied mix (e.g. new
    // rewrites and devices but the old lists and settings).
    let prev_rewrites = rewrites.snapshot();
    let prev_aliases = rewrites.alias_snapshot();
    let prev_clients = clients.snapshot();
    let prev_groups = clients.snapshot_groups();
    let prev_schedules = schedules.snapshot();
    let prev_port = state.port.snapshot();
    let prev_zones = state.zones.snapshot();
    let prev_lists = lists.snapshot();
    let prev_settings = config.get();
    let prev_users = state.users.snapshot();
    let prev_connect = state.connect.export().map_err(|error| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("JustConnect: {error}"),
        )
    })?;
    let prev_acme = state.acme.export();
    let (users, connect_store, acme_store) = (&state.users, &state.connect, &state.acme);

    // Exported backups carry the write-only secrets blanked: keep the live value
    // for an empty one instead of wiping it. The auto-backup config is node-side
    // and managed through its own endpoints, so it stays as it is.
    let mut backup = backup;
    let restored = &mut backup.settings;
    // Per method, matched up by id: an empty secret in the backup means the live
    // one stays rather than being wiped.
    for method in &mut restored.notifications.methods {
        let Some(stored) = prev_settings
            .notifications
            .methods
            .iter()
            .find(|m| m.id == method.id)
        else {
            continue;
        };
        if method.webhook.url.is_empty() {
            method.webhook.url = stored.webhook.url.clone();
        }
        if method.mail.password.is_empty() {
            method.mail.password = stored.mail.password.clone();
        }
    }
    if restored.notifications.webhook_url.is_empty() {
        restored.notifications.webhook_url = prev_settings.notifications.webhook_url.clone();
    }
    if restored.metrics_token.is_empty() {
        restored.metrics_token = prev_settings.metrics_token.clone();
    }
    restored.backup_sync = prev_settings.backup_sync.clone();
    // Kept as set; the primary passes it on through the sync.
    restored.web_https = prev_settings.web_https.clone();
    sanitize_phishing(&mut restored.phishing);

    let mut restore_users = std::mem::take(&mut backup.users);
    // The account running the restore keeps its current record (password, MFA,
    // role), so nobody locks themselves out.
    if !restore_users.is_empty() {
        if let Some(me) = prev_users.iter().find(|u| u.username == identity.username) {
            restore_users.retain(|u| u.username != identity.username);
            restore_users.push(me.clone());
        }
    }
    let users_before = prev_users.clone();
    let restore_connect = backup.justconnect.take();
    let restore_acme = backup.justacme.take();
    let applied = (move || -> Result<(), (StatusCode, String)> {
        // Accounts first: a set without admin is refused before anything changes.
        if !restore_users.is_empty() {
            users.replace(restore_users).map_err(|error| match error {
                AuthError::LastAdmin => (
                    StatusCode::BAD_REQUEST,
                    "the backup has no administrator account".to_owned(),
                ),
                other => (StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
            })?;
        }
        if let Some(restore) = restore_connect {
            connect_store
                .import(restore)
                .map_err(|error| (StatusCode::BAD_REQUEST, format!("JustConnect: {error}")))?;
        }
        if let Some(restore) = restore_acme {
            acme_store.import(restore).map_err(|error| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("JustACME: {error}"),
                )
            })?;
        }
        rewrites
            .replace_all(backup.rewrites, backup.aliases)
            .map_err(rewrite_error)?;
        clients
            .replace(backup.clients, backup.groups)
            .map_err(client_error)?;
        schedules
            .replace(backup.schedules)
            .map_err(schedule_error)?;
        port.replace(backup.justport)?;
        if let Some(restored) = backup.zones {
            zones.replace(restored)?;
        }
        lists.replace(backup.lists).map_err(list_error)?;
        config
            .update(|current| *current = backup.settings)
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
        Ok(())
    })();

    if let Err(error) = applied {
        // Best-effort rollback to the snapshots taken above. Any store already
        // swapped is put back; one that never changed is simply re-set to itself.
        let _ = rewrites.replace_all(prev_rewrites, prev_aliases);
        let _ = clients.replace(prev_clients, prev_groups);
        let _ = schedules.replace(prev_schedules);
        let _ = port.replace(prev_port);
        let _ = zones.replace(prev_zones);
        let _ = lists.replace(prev_lists);
        let _ = users.replace(prev_users);
        let _ = connect_store.import(prev_connect);
        let _ = acme_store.import(prev_acme);
        // Keep backup run status written meanwhile, roll back the rest.
        let _ = config.update(|current| {
            let backup_sync = std::mem::take(&mut current.backup_sync);
            *current = prev_settings;
            current.backup_sync.last_run_ms = backup_sync.last_run_ms;
            current.backup_sync.last_ok = backup_sync.last_ok;
            current.backup_sync.last_error = backup_sync.last_error;
        });
        warn!(error = %error.1, "backup restore failed; rolled back");
        return Err(error);
    }
    // Changed or removed accounts sign in again.
    for old in &users_before {
        let now = state
            .users
            .snapshot()
            .into_iter()
            .find(|u| u.username == old.username);
        let changed =
            now.is_none_or(|u| serde_json::to_value(&u).ok() != serde_json::to_value(old).ok());
        if changed && old.username != identity.username {
            state.sessions.remove_user(&old.username);
            state.port.end_sessions(&old.username);
        }
    }
    forget_vanished_users(&state, &users_before);
    record(
        &state,
        AuditEntry::success(&identity.username, "backup.restore"),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Milliseconds since the Unix epoch, for a backup's `createdAtMs` stamp.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

// --- Scheduled summary reports -------------------------------------------------

/// Build a report for `[from_ms, to_ms)`: read the aggregate from the durable log
/// and freeze it, resolving device names from the current catalogue. The DuckDB
/// read is blocking, so callers already off the async executor (the scheduler
/// thread) call it directly; the async handler wraps it in `spawn_blocking`.
/// A failed read stores nothing, so the window stays due and is retried.
fn generate_report(
    state: &AppState,
    period: ReportPeriod,
    from_ms: i64,
    to_ms: i64,
) -> Result<Report, justdns_store::StoreError> {
    let started = std::time::Instant::now();
    let kind = format!("{period:?}").to_ascii_lowercase();
    let window = |ms: i64| {
        chrono::DateTime::from_timestamp_millis(ms)
            .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default()
    };
    let aggregate = match state.store.period_report(from_ms, to_ms, REPORT_TOP_N) {
        Ok(aggregate) => aggregate,
        Err(error) => {
            justdns_journal::fail(justdns_journal::Area::Reports, "generate")
                .key(kind.clone())
                .detail(format!(
                    "{kind} report {} to {} UTC: {error}",
                    window(from_ms),
                    window(to_ms)
                ))
                .took(started)
                .force()
                .record();
            return Err(error);
        }
    };
    let resolver = ClientResolver::new(state.clients.view());
    let summary = ReportSummary::from_period(aggregate, &resolver);
    let report = state
        .reports
        .add(Report::new(period, from_ms, to_ms, summary));
    justdns_journal::ok(justdns_journal::Area::Reports, "generate")
        .key(kind.clone())
        .detail(format!(
            "{kind} report {} to {} UTC",
            window(from_ms),
            window(to_ms)
        ))
        .took(started)
        .record();
    Ok(report)
}

/// Generate any report whose window has come due and is not already stored. Run
/// from the scheduler thread; a no-op when both cadences are off.
fn run_due_reports(state: &AppState) {
    let settings = state.config.get();
    let tz = parse_tz(&settings.timezone);
    let now = now_ms() as i64;
    let reports = &settings.reports;

    if let Some((from, to)) = due_daily(
        reports,
        tz,
        now,
        state.reports.latest_from(ReportPeriod::Daily),
    ) {
        match generate_report(state, ReportPeriod::Daily, from, to) {
            Ok(_) => info!(from, to, "generated daily report"),
            Err(error) => warn!(%error, from, to, "daily report failed; retrying next tick"),
        }
    }
    if let Some((from, to)) = due_weekly(
        reports,
        tz,
        now,
        state.reports.latest_from(ReportPeriod::Weekly),
    ) {
        match generate_report(state, ReportPeriod::Weekly, from, to) {
            Ok(_) => info!(from, to, "generated weekly report"),
            Err(error) => warn!(%error, from, to, "weekly report failed; retrying next tick"),
        }
    }
}

/// One row of the report list: enough to show the list without the full top-tables.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportListItem {
    id: String,
    period: ReportPeriod,
    from_ms: i64,
    to_ms: i64,
    generated_at_ms: i64,
    total: u64,
    blocked: u64,
}

/// List the generated reports, newest first, as compact rows for the index.
async fn reports_list(State(reports): State<ReportStore>) -> Json<Vec<ReportListItem>> {
    let rows = reports
        .list()
        .into_iter()
        .map(|report| ReportListItem {
            id: report.id,
            period: report.period,
            from_ms: report.from_ms,
            to_ms: report.to_ms,
            generated_at_ms: report.generated_at_ms,
            total: report.summary.total,
            blocked: report.summary.blocked,
        })
        .collect();
    Json(rows)
}

/// The full report (headline numbers plus the three top-tables) for the viewer.
async fn reports_get(
    State(reports): State<ReportStore>,
    Path(id): Path<String>,
) -> Result<Json<Report>, StatusCode> {
    reports.get(&id).map(Json).ok_or(StatusCode::NOT_FOUND)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportRunParams {
    period: Option<String>,
}

/// Generate a report on demand for the last full day or week, so the admin need
/// not wait for the schedule. Returns the stored report.
async fn reports_run(
    State(state): State<AppState>,
    identity: Identity,
    Query(params): Query<ReportRunParams>,
) -> Result<Json<Report>, (StatusCode, String)> {
    let period = match params.period.as_deref() {
        Some("weekly") => ReportPeriod::Weekly,
        Some("daily") | None => ReportPeriod::Daily,
        Some(other) => {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("unknown report period '{other}'"),
            ));
        }
    };
    let tz = parse_tz(&state.config.get().timezone);
    let (from, to) = adhoc_window(period, tz, now_ms() as i64).ok_or((
        StatusCode::INTERNAL_SERVER_ERROR,
        "could not compute the report window".to_owned(),
    ))?;
    // The DuckDB aggregate is a blocking read; keep it off the async executor.
    let state_for_gen = state.clone();
    let report =
        tokio::task::spawn_blocking(move || generate_report(&state_for_gen, period, from, to))
            .await
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    record(
        &state,
        AuditEntry::success(&identity.username, "reports.run"),
    );
    Ok(Json(report))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportDownloadParams {
    format: Option<String>,
    lang: Option<String>,
}

/// Download a report as a self-contained HTML document (printable → PDF) or as
/// CSV of its top-lists.
async fn reports_download(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(params): Query<ReportDownloadParams>,
) -> Result<Response, (StatusCode, String)> {
    let report = state
        .reports
        .get(&id)
        .ok_or((StatusCode::NOT_FOUND, "no such report".to_owned()))?;
    let settings = state.config.get();
    let tz = parse_tz(&settings.timezone);
    let lang = RenderLang::parse(params.lang.as_deref());
    let as_csv = matches!(params.format.as_deref(), Some("csv"));
    let (body, content_type, ext) = if as_csv {
        (to_csv(&report, lang), "text/csv; charset=utf-8", "csv")
    } else {
        (
            to_html(&report, &settings.instance_name, tz, lang),
            "text/html; charset=utf-8",
            "html",
        )
    };
    Ok((
        [
            (header::CONTENT_TYPE, content_type.to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"justdns-report-{id}.{ext}\""),
            ),
        ],
        body,
    )
        .into_response())
}

/// The auto-backup configuration and status as the UI reads it: the share target
/// and schedule, the two secrets replaced by a "is one stored" flag (they are
/// write-only), and the last run's status.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BackupSyncView {
    enabled: bool,
    protocol: BackupProtocol,
    host: String,
    share: String,
    path: String,
    username: String,
    domain: String,
    /// Whether a share password is stored (the value itself never leaves the box).
    has_password: bool,
    /// Whether a backup password is stored.
    has_backup_password: bool,
    interval_hours: u32,
    keep: u32,
    last_run_ms: u64,
    last_ok: bool,
    last_error: String,
    /// NFS transport compiled in (missing on arm64).
    nfs_available: bool,
}

impl From<BackupSync> for BackupSyncView {
    fn from(b: BackupSync) -> Self {
        Self {
            enabled: b.enabled,
            protocol: b.protocol,
            host: b.host,
            share: b.share,
            path: b.path,
            username: b.username,
            domain: b.domain,
            has_password: !b.password.is_empty(),
            has_backup_password: !b.backup_password.is_empty(),
            interval_hours: b.interval_hours,
            keep: b.keep,
            last_run_ms: b.last_run_ms,
            last_ok: b.last_ok,
            last_error: b.last_error,
            nfs_available: backup_sync::NFS_AVAILABLE,
        }
    }
}

/// The auto-backup settings a save carries. An empty (or omitted) `password` /
/// `backup_password` leaves the stored secret unchanged, so the UI never has to
/// receive a secret just to echo it back — the write-only pattern the metrics
/// token uses for downloads.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupSyncInput {
    enabled: bool,
    protocol: BackupProtocol,
    #[serde(default)]
    host: String,
    #[serde(default)]
    share: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    backup_password: Option<String>,
    interval_hours: u32,
    keep: u32,
}

/// Read the auto-backup configuration and last-run status (secrets blanked).
async fn get_backup_sync(State(state): State<AppState>) -> Json<BackupSyncView> {
    Json(state.config.get().backup_sync.into())
}

/// Update the auto-backup configuration. Status fields and any secret left blank
/// are preserved. Returns the stored value (secrets blanked).
async fn put_backup_sync(
    State(state): State<AppState>,
    identity: Identity,
    Json(input): Json<BackupSyncInput>,
) -> Result<Json<BackupSyncView>, (StatusCode, String)> {
    if input.protocol == BackupProtocol::Nfs && !backup_sync::NFS_AVAILABLE {
        return Err((
            StatusCode::BAD_REQUEST,
            backup_sync::NFS_UNAVAILABLE.to_owned(),
        ));
    }
    let mut settings = state.config.get();
    {
        let b = &mut settings.backup_sync;
        b.enabled = input.enabled;
        b.protocol = input.protocol;
        b.host = input.host.trim().to_owned();
        b.share = input.share.trim().to_owned();
        b.path = input.path.trim().to_owned();
        b.username = input.username.trim().to_owned();
        b.domain = input.domain.trim().to_owned();
        b.interval_hours = input.interval_hours.clamp(1, 24 * 30);
        b.keep = input.keep.clamp(1, 365);
        // An empty secret means "keep the stored one"; a non-empty one replaces it.
        if let Some(password) = input.password.filter(|value| !value.is_empty()) {
            b.password = password;
        }
        if let Some(backup_password) = input.backup_password.filter(|value| !value.is_empty()) {
            b.backup_password = backup_password;
        }
        // last_run_ms / last_ok / last_error are status the scheduler owns — the
        // snapshot above already carries them, so they are left untouched.
    }
    let view: BackupSyncView = settings.backup_sync.clone().into();
    state
        .config
        .set(settings)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    record(
        &state,
        AuditEntry::success(&identity.username, "backup.sync.update"),
    );
    Ok(Json(view))
}

/// Test the auto-backup share by writing and deleting a probe file.
async fn test_backup_sync(
    State(state): State<AppState>,
    identity: Identity,
) -> Result<StatusCode, (StatusCode, String)> {
    let cfg = state.config.get().backup_sync;
    let result = tokio::task::spawn_blocking(move || backup_sync::test_connection(&cfg))
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    match result {
        Ok(()) => {
            record(
                &state,
                AuditEntry::success(&identity.username, "backup.sync.test"),
            );
            Ok(StatusCode::NO_CONTENT)
        }
        Err(error) => {
            record(
                &state,
                AuditEntry::failure(&identity.username, "backup.sync.test").detail(error.clone()),
            );
            Err((StatusCode::BAD_REQUEST, error))
        }
    }
}

/// Run an auto-backup on demand, recording the outcome as the scheduler would.
async fn run_backup_sync(
    State(state): State<AppState>,
    identity: Identity,
) -> Result<StatusCode, (StatusCode, String)> {
    let worker = state.clone();
    let result = tokio::task::spawn_blocking(move || {
        let outcome = backup_sync::run_once(&worker);
        backup_sync::record_result(
            &worker,
            outcome.is_ok(),
            outcome.clone().err().unwrap_or_default(),
        );
        outcome
    })
    .await
    .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    match result {
        Ok(()) => {
            record(
                &state,
                AuditEntry::success(&identity.username, "backup.sync.run"),
            );
            Ok(StatusCode::NO_CONTENT)
        }
        Err(error) => {
            record(
                &state,
                AuditEntry::failure(&identity.username, "backup.sync.run").detail(error.clone()),
            );
            Err((StatusCode::BAD_REQUEST, error))
        }
    }
}

/// Assemble the full configuration backup from the live stores. Shared by the
/// download endpoint and the pre-update safety backup.
/// Fails when JustConnect keys exist but cannot be read, so no backup goes
/// out silently without them.
fn build_backup(state: &AppState) -> Result<Backup, String> {
    let justconnect = state
        .connect
        .export()
        .map_err(|error| format!("JustConnect secrets could not be read: {error}"))?;
    Ok(Backup {
        app: BACKUP_APP.to_owned(),
        kind: BACKUP_KIND.to_owned(),
        version: BACKUP_VERSION,
        created_at_ms: Some(now_ms()),
        settings: state.config.get(),
        lists: state.lists.snapshot(),
        rewrites: state.rewrites.snapshot(),
        aliases: state.rewrites.alias_snapshot(),
        clients: state.clients.snapshot(),
        groups: state.clients.snapshot_groups(),
        schedules: state.schedules.snapshot(),
        justport: state.port.snapshot(),
        zones: Some(state.zones.snapshot()),
        users: state.users.snapshot(),
        justconnect: Some(justconnect),
        justacme: Some(state.acme.export()),
    })
}

/// Fill the module server IP(s) from this node's own cluster address when the
/// admin has not set one.
///
/// A module name is answered with `server_ipv4` (and `server_ipv6`); inside a
/// container the node cannot discover its own LAN address, so a cluster running
/// JustHome everywhere would leave a second node with a blank IP — and a blank IP
/// answers `0.0.0.0` (`ERR_ADDRESS_INVALID` in a browser). This derives the IP
/// from the node's own advertised HA address
/// (`self_url`, e.g. `http://192.168.20.5:8080`), which is its real LAN address.
///
/// It is node-local (each node fills its own IP from its own address; the field is
/// never synced) and conservative: it only fills a **blank** field, never overrides
/// a value the admin typed, only acts while a module needs the address, and only
/// when the advertised host parses as an IP (a hostname is left for the admin). It
/// persists through the normal config path, so the UI shows the filled value.
fn autofill_portal_ips(state: &AppState) {
    let Some(url) = state.ha.self_url() else {
        return;
    };
    let host = ha::host_label(&url);
    // An IPv6 literal comes back bracketed (`[::1]`); strip the brackets to parse.
    let bare = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(&host);
    let Ok(ip) = bare.parse::<std::net::IpAddr>() else {
        return;
    };

    // JustHome portal names point at the same address.
    let modules = state.config.get().modules;
    let home_on =
        (state.home.available() && modules.just_home.enabled) || modules.just_port.enabled;
    let fill = |portal: &mut PortalServer| -> bool {
        if !home_on {
            return false;
        }
        match ip {
            std::net::IpAddr::V4(_) if portal.server_ipv4.trim().is_empty() => {
                portal.server_ipv4 = ip.to_string();
                true
            }
            std::net::IpAddr::V6(_) if portal.server_ipv6.trim().is_empty() => {
                portal.server_ipv6 = ip.to_string();
                true
            }
            _ => false,
        }
    };
    // Cheap pre-check, so a no-op never takes the write lock or saves.
    if !fill(&mut state.config.get().portal) {
        return;
    }
    let mut changed = false;
    let result = state.config.update(|settings| {
        changed = fill(&mut settings.portal);
    });
    match result {
        Ok(()) if !changed => {}
        Ok(()) => {
            tracing::info!(%ip, "filled the module server IP from the cluster address")
        }
        Err(error) => {
            tracing::warn!(%error, "could not fill the module server IP from the cluster address")
        }
    }
}

// ----------------------------------------------------------------------------
// High-availability sync handlers and the store ⇄ ledger bridge.
//
// `ha.rs` holds the pure merge over opaque-JSON collections; these functions are
// the only place that knows the real store types. They serialise each store into
// the keyed-collection form the merge works on, and deserialise a merged result
// back to apply it — reusing exactly the live `replace`/`set` paths that
// `restore_backup` uses.
// ----------------------------------------------------------------------------

/// The cluster-wide troubleshooting pause, carried as its own HA entry: the
/// absolute Unix-millisecond deadline a pause is in force until. Present only
/// while a pause is active; its absence means blocking is on. Runtime-only, so it
/// is sourced from the live deadline and never from the saved settings.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlockingPauseSync {
    until_ms: u64,
}

/// Serialise this node's live configuration into the keyed collections the HA
/// merge operates on: one entry per entity, keyed by its stable id. The settings
/// are a single entry under `settings/settings`.
fn ha_collections(state: &AppState) -> BTreeMap<String, ha::Collection> {
    let mut collections: BTreeMap<String, ha::Collection> = BTreeMap::new();
    let mut put = |collection: &str, id: &str, value: Result<serde_json::Value, _>| {
        if let Ok(value) = value {
            collections
                .entry(collection.to_owned())
                .or_default()
                .insert(id.to_owned(), value);
        }
    };

    // instance_name, the DoT/DoH hostname, the DoT/DoH certificate selections and
    // the module server address are node identity, not shared config: blank
    // them before they enter the synced snapshot so a node's own display name,
    // certificate host, DoT/DoH certificate ids (each node picks a cert matching
    // its own hostname) and module server address (each node is reached at its own)
    // never travel to — or overwrite — the peer. The module server's chosen
    // certificate id and its reverse-proxy flag are shared; the certificate store
    // itself is synced below, so the id names the same cert on every node.
    let mut settings = state.config.get();
    settings.instance_name = String::new();
    settings.encrypted_dns.hostname = String::new();
    settings.encrypted_dns.dot_cert_id = None;
    settings.encrypted_dns.doh_cert_id = None;
    // Dashboard HTTPS: set on the primary, valid on every node. Own entry, the
    // blob keeps the default (older nodes strip it and keep their own).
    put(
        "webHttps",
        "webHttps",
        serde_json::to_value(std::mem::take(&mut settings.web_https)),
    );
    settings.portal.server_ipv4 = String::new();
    settings.portal.server_ipv6 = String::new();
    // Portal HTTPS travels apart: older nodes drop the unknown field and would
    // spread the stripped portal, a separate collection they pass through.
    for portal in &mut settings.home.portals {
        if std::mem::take(&mut portal.local_tls) {
            put(
                "homeLocalTls",
                &portal.id,
                Ok(serde_json::json!({ "localTls": true })),
            );
        }
    }
    // The module server also travels as its OWN collection entry, with its own
    // last-writer-wins timestamp. It stays inside the settings blob too, so an older
    // peer that only reads the blob still sees it; but a peer that understands the
    // separate entry applies that one (see `ha_apply`), so changing any *other*
    // setting on one node can never flip it on another through the shared blob's
    // single timestamp. This is what keeps the listeners from being switched off
    // cluster-wide by an unrelated settings save.
    // Der Eintrag heisst weiter "blockPage": der Name ist nur eine Collection-Id,
    // und ein aelterer Node liest genau diesen. Ein zweiter Eintrag unter dem neuen
    // Namen wuerde ein alter Node als fremde Collection unveraendert zurueckschicken
    // und damit seine eigenen Aenderungen ueberstimmen. Umbenannt wird eine Version
    // nachdem der alte Name weg ist.
    put(
        "blockPage",
        "blockPage",
        serde_json::to_value(&settings.portal),
    );
    // The cluster's primary (managing) node designation also travels as its OWN
    // collection entry, with its own last-writer-wins timestamp, for the same
    // reason as the module server: it stays inside the settings blob too (an older
    // peer still reads it there), but a peer that understands the separate entry
    // applies that one (see `ha_apply`). Changing any *other* setting on one node
    // therefore can never clear the chosen primary on another through the shared
    // blob's single timestamp — only an explicit primary change (or a node
    // leaving) moves it, so once a primary is set the cluster remembers it.
    put(
        "cluster",
        "cluster",
        serde_json::to_value(&settings.cluster),
    );
    // The troubleshooting blocking pause travels as its own entry so a pause on one
    // node pauses the whole cluster (clients that use more than one node would
    // otherwise keep hitting a node that never paused). It is sourced from the live
    // deadline, never the saved settings, so it stays runtime-only and a restart
    // still clears it. Emitted only while a pause is actually in force; when it ends
    // or expires the entry drops and its tombstone resumes blocking on every node.
    if let Some(until_ms) = state.config.blocking_pause_until_ms() {
        put(
            "blockingPause",
            "blockingPause",
            serde_json::to_value(BlockingPauseSync { until_ms }),
        );
    }
    // Uebergangsweise: aeltere Nodes kennen die entfernten Schalter noch und wuerden
    // sonst auf ihren Standard true zurueckfallen (eingebaute Listen blocken weiter,
    // Blob-Hashes laufen auseinander). Mit false im Blob uebernehmen sie das neue
    // Verhalten und die Hashes stimmen wieder. Eine Version nach v0.57.6 entfernen.
    let mut settings_value = serde_json::to_value(settings);
    if let Ok(serde_json::Value::Object(map)) = &mut settings_value {
        map.insert(
            "blockAdsTrackers".to_owned(),
            serde_json::Value::Bool(false),
        );
        map.insert("blockMalware".to_owned(), serde_json::Value::Bool(false));
    }
    put("settings", "settings", settings_value);

    // The certificate store is shared across the cluster: one entry per stored
    // certificate, keyed by its stable id, carrying the full material (including
    // the private key) so a certificate selected or renewed on one node is present
    // on all of them. The material travels only between the cluster's own nodes.
    if let Some(store) = &state.certs {
        for record in store.export_all() {
            put("cert", &record.id, serde_json::to_value(&record));
        }
    }
    let lists = state.lists.snapshot();
    for entry in &lists.allow {
        put("allow", &entry.domain, serde_json::to_value(entry));
    }
    for entry in &lists.block {
        put("block", &entry.domain, serde_json::to_value(entry));
    }
    for sub in &lists.subscriptions {
        put("subscription", &sub.id, serde_json::to_value(sub));
    }
    for cl in &lists.custom_lists {
        put("custom_list", &cl.id, serde_json::to_value(cl));
    }
    // Cert links travel in "certLink": older nodes drop unknown fields and
    // would spread the stripped entity, a separate collection they pass through.
    for mut rewrite in state.rewrites.snapshot() {
        let cert = std::mem::take(&mut rewrite.cert);
        if !cert.is_empty() {
            put(
                "certLink",
                &ha_cert_key("rewrite", &rewrite.name, None),
                serde_json::to_value(&cert),
            );
        }
        put(
            "rewrite",
            &rewrite.name.clone(),
            serde_json::to_value(rewrite),
        );
    }
    for alias in state.rewrites.alias_snapshot() {
        put("alias", &alias.name.clone(), serde_json::to_value(alias));
    }
    for mut zone in state.zones.snapshot() {
        for record in &mut zone.records {
            let cert = std::mem::take(&mut record.cert);
            if !cert.is_empty() {
                put(
                    "certLink",
                    &ha_cert_key("zone", &zone.name, Some(&record.label)),
                    serde_json::to_value(&cert),
                );
            }
        }
        put("zone", &zone.name.clone(), serde_json::to_value(zone));
    }
    // HTTPS part in "justportCert", proxy settings in "justportProxy"
    // (older nodes pass both through instead of dropping them). HTTPS of a
    // gated entry in "justportGatedCert": older nodes never serve it ungated.
    for mut entry in state.port.snapshot() {
        let gated = justport_proxy::is_gated(entry.proxy.as_ref());
        if let Some(tls) = entry.take_tls() {
            let collection = if gated { "justportGatedCert" } else { "justportCert" };
            put(collection, &entry.name, serde_json::to_value(&tls));
        }
        if let Some(proxy) = entry.proxy.take() {
            put("justportProxy", &entry.name, serde_json::to_value(&proxy));
        }
        if std::mem::take(&mut entry.local_tls) {
            put(
                "justportLocalTls",
                &entry.name,
                Ok(serde_json::json!({ "localTls": true })),
            );
        }
        put("justport", &entry.name.clone(), serde_json::to_value(entry));
    }
    // One local CA per cluster, key included (sealed transport).
    if let Some(record) = state.port.local_ca().and_then(|ca| ca.record()) {
        put("localCa", "ca", serde_json::to_value(&record));
    }
    for device in state.clients.snapshot() {
        put(
            "device",
            &device.target.clone(),
            serde_json::to_value(device),
        );
    }
    for group in state.clients.snapshot_groups() {
        put("group", &group.id.clone(), serde_json::to_value(group));
    }
    for schedule in state.schedules.snapshot() {
        put(
            "schedule",
            &schedule.id.clone(),
            serde_json::to_value(schedule),
        );
    }
    // Tokens sync on their own (key `user/id`): revoke = tombstone, and the user
    // record stays as older builds write it.
    for mut user in state.users.snapshot() {
        for token in std::mem::take(&mut user.tokens) {
            put(
                "apiToken",
                &format!("{}/{}", user.username, token.id),
                serde_json::to_value(TokenSync {
                    owner: user.username.clone(),
                    token,
                }),
            );
        }
        put("user", &user.username.clone(), serde_json::to_value(user));
    }
    for prov in state.users.oidc_providers() {
        put("oidcProvider", &prov.id.clone(), serde_json::to_value(prov));
    }
    // JustConnect per entry; credentials carry their secret (peer channel only).
    let connect = state.connect.export_for_sync();
    for folder in &connect.data.folders {
        put("connectFolder", &folder.id, serde_json::to_value(folder));
    }
    for host in &connect.data.hosts {
        put("connectHost", &host.id, serde_json::to_value(host));
    }
    for credential in &connect.data.credentials {
        put(
            "connectCredential",
            &credential.id,
            serde_json::to_value(ConnectCredentialSync {
                credential: credential.clone(),
                secret: connect.secrets.get(&credential.id).cloned(),
            }),
        );
    }
    // JustACME incl. secrets; settings only once set, so a fresh node never
    // overwrites them with its empty default.
    let acme = state.acme.export();
    if acme.settings != justacme::AcmeSettings::default() {
        put(
            "acmeSettings",
            "acmeSettings",
            serde_json::to_value(&acme.settings),
        );
    }
    for provider in &acme.providers {
        put("acmeProvider", &provider.id, serde_json::to_value(provider));
    }
    for order in &acme.orders {
        put("acmeOrder", &order.id, serde_json::to_value(order));
    }
    // DHCP-Leases: MAC als Entity-Id.
    for lease in state.dhcp.leases_snapshot() {
        put("dhcpLease", &lease.mac.to_string(), serde_json::to_value(&lease));
    }
    // Pass through what this build cannot read, overriding a stale local copy.
    for (name, entities) in state.ha.foreign() {
        collections.entry(name).or_default().extend(entities);
    }
    collections
}

/// Rebuild the local collections and bring the ledger up to date with them
/// (stamping edits and deletions, pruning expired tombstones), persisting the
/// result. Shared by the snapshot endpoint and the sync loop so a served snapshot
/// and a merge both see fresh metadata.
/// Serialises every read-modify-write of the local HA state (refresh, merge and
/// apply, the join restamp). Never held across a peer fetch, so two nodes syncing
/// each other at once cannot wait on each other.
static HA_SYNC_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn ha_sync_guard() -> std::sync::MutexGuard<'static, ()> {
    HA_SYNC_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn ha_refresh(state: &AppState) -> (BTreeMap<String, ha::Collection>, ha::Ledger) {
    let collections = ha_collections(state);
    let now = now_ms();
    let mut ledger = ha::restamp(
        &collections,
        &state.ha.ledger_for_refresh(&collections),
        &state.ha.node_id(),
        now,
    );
    ha::prune_tombstones(&mut ledger, now, ha::TOMBSTONE_RETAIN_MS);
    state.ha.set_ledger(ledger.clone());
    (collections, ledger)
}

/// Accounts gone after a replace (HA, restore): sessions end, private
/// JustConnect data goes, so a reused name never inherits it.
fn forget_vanished_users(state: &AppState, before: &[User]) {
    for old in before {
        if state.users.role_of(&old.username).is_none() {
            state.sessions.remove_user(&old.username);
            state.port.end_sessions(&old.username);
            state.connect.remove_user(&old.username);
        }
    }
}

/// Collections this build knows how to apply.
/// Key of a cert link in "certLink": `rewrite/<name>` or `zone/<zone>/<label>`.
fn ha_cert_key(kind: &str, name: &str, label: Option<&str>) -> String {
    match label {
        Some(label) => format!("{kind}/{name}/{label}"),
        None => format!("{kind}/{name}"),
    }
}

/// Node reached over HTTPS once (redirect allowed).
const WEB_HTTPS_MARKER: &str = "web-https-reachable";

const HA_KNOWN_COLLECTIONS: [&str; 34] = [
    "settings",
    "blockPage",
    // Entferntes Feature: nur noch gelistet, damit Eintraege aelterer Nodes nicht
    // als fremde Collection dauerhaft im Cluster mitreisen.
    "accessRequest",
    "cluster",
    "blockingPause",
    "cert",
    "allow",
    "block",
    "subscription",
    "rewrite",
    "alias",
    "justport",
    "zone",
    "certLink",
    "justportCert",
    "justportGatedCert",
    "justportProxy",
    "justportLocalTls",
    "homeLocalTls",
    "webHttps",
    "localCa",
    "device",
    "group",
    "schedule",
    "user",
    "apiToken",
    "connectFolder",
    "connectHost",
    "connectCredential",
    "acmeSettings",
    "acmeProvider",
    "acmeOrder",
    "dhcpLease",
    "oidcProvider",
];

/// One API token in the HA snapshot, with its account.
#[derive(Serialize, Deserialize)]
struct TokenSync {
    owner: String,
    #[serde(flatten)]
    token: justdns_auth::ApiToken,
}

/// One JustConnect credential in the HA snapshot. No secret = keep the local one.
#[derive(Serialize, Deserialize)]
struct ConnectCredentialSync {
    #[serde(flatten)]
    credential: justdns_connect::Credential,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secret: Option<justdns_connect::Secret>,
}

/// Whether one entity of a known collection parses with this build's types.
fn ha_entity_readable(collection: &str, value: &serde_json::Value) -> bool {
    fn ok<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> bool {
        serde_json::from_value::<T>(value.clone()).is_ok()
    }
    match collection {
        "settings" => ok::<Settings>(value),
        "blockPage" => ok::<PortalServer>(value),
        "accessRequest" => true,
        "cluster" => ok::<Cluster>(value),
        "blockingPause" => ok::<BlockingPauseSync>(value),
        "cert" => ok::<CertRecord>(value),
        "allow" | "block" => ok::<ListEntry>(value),
        "custom_list" => ok::<CustomList>(value),
        "subscription" => serde_json::from_value::<Subscription>(value.clone())
            .is_ok_and(|sub| sub.kind != justdns_lists::ListKind::Unknown),
        "rewrite" => ok::<Rewrite>(value),
        "alias" => ok::<Alias>(value),
        // Invalid here = foreign, kept for newer nodes instead of a tombstone.
        "zone" => serde_json::from_value::<justdns_zone::Zone>(value.clone())
            .is_ok_and(|zone| justzone::readable(&zone)),
        "certLink" => serde_json::from_value::<CertLink>(value.clone())
            .is_ok_and(|link| link.cleaned().is_some()),
        "justport" => serde_json::from_value::<justport::PortEntry>(value.clone())
            .is_ok_and(|entry| justport::normalise_entry(&entry).is_ok()),
        // Only the known complete shape, anything else stays foreign.
        "justportCert" | "justportGatedCert" => {
            value.as_object().is_some_and(|map| {
                map.keys()
                    .all(|k| matches!(k.as_str(), "publicName" | "certId" | "acmeOrderId"))
            }) && serde_json::from_value::<justport::PortTls>(value.clone()).is_ok_and(|tls| {
                tls.cert.cleaned().is_some_and(|c| !c.is_empty())
                    && justport::normalise_public_name(tls.public_name.as_deref())
                        .is_ok_and(|p| p.is_some())
            })
        }
        // Exact round trip only: unknown fields of a newer node stay foreign.
        "justportProxy" => serde_json::from_value::<justport_proxy::ProxySettings>(value.clone())
            .is_ok_and(|proxy| {
                serde_json::to_value(&proxy).is_ok_and(|back| back == *value)
                    && justport_proxy::normalise(&proxy).is_ok_and(|p| p.as_ref() == Some(&proxy))
            }),
        "justportLocalTls" | "homeLocalTls" => *value == serde_json::json!({ "localTls": true }),
        "webHttps" => {
            value.is_object()
                && serde_json::from_value::<justdns_config::WebHttps>(value.clone()).is_ok()
        }
        // Unusable root = foreign: passed on, never answered with our own.
        "localCa" => serde_json::from_value::<justdns_dns::local_ca::LocalCaRecord>(value.clone())
            .is_ok_and(|record| justdns_dns::local_ca::validate(&record).is_ok()),
        "device" => ok::<Device>(value),
        "group" => ok::<Group>(value),
        "schedule" => ok::<Schedule>(value),
        "user" => ok::<User>(value),
        "apiToken" => ok::<TokenSync>(value),
        "connectFolder" => ok::<justdns_connect::Folder>(value),
        "connectHost" => ok::<justdns_connect::Host>(value),
        "connectCredential" => ok::<ConnectCredentialSync>(value),
        "acmeSettings" => ok::<justacme::AcmeSettings>(value),
        "acmeProvider" => ok::<justacme::AcmeProvider>(value),
        "acmeOrder" => ok::<justacme::AcmeOrder>(value),
        "dhcpLease" => ok::<justdns_dhcp::Lease>(value),
        "oidcProvider" => ok::<justdns_auth::oidc::OidcProvider>(value),
        _ => false,
    }
}

/// Split merged collections into what this build can apply and what it must pass
/// through: unknown collections and entities that do not parse (written by a newer
/// release during a rolling update). Dropping those instead would turn them into
/// deletions that spread to the nodes that wrote them.
fn ha_split_foreign(
    collections: &BTreeMap<String, ha::Collection>,
) -> (
    BTreeMap<String, ha::Collection>,
    BTreeMap<String, ha::Collection>,
) {
    let mut readable: BTreeMap<String, ha::Collection> = BTreeMap::new();
    let mut foreign: BTreeMap<String, ha::Collection> = BTreeMap::new();
    for (name, entities) in collections {
        let known = HA_KNOWN_COLLECTIONS.contains(&name.as_str());
        for (id, value) in entities {
            let target = if known && ha_entity_readable(name, value) {
                &mut readable
            } else {
                &mut foreign
            };
            target
                .entry(name.clone())
                .or_default()
                .insert(id.clone(), value.clone());
        }
    }
    (readable, foreign)
}

/// Cert links whose target is foreign go foreign too (passed through, not
/// tombstoned). Links without a target are dropped from the merge.
fn ha_route_cert_links(
    merged: &mut BTreeMap<String, ha::Collection>,
    readable: &mut BTreeMap<String, ha::Collection>,
    foreign: &mut BTreeMap<String, ha::Collection>,
) {
    let Some(links) = readable.remove("certLink") else {
        return;
    };
    let has = |map: &BTreeMap<String, ha::Collection>, collection: &str, id: &str| {
        map.get(collection).is_some_and(|c| c.contains_key(id))
    };
    let mut kept = ha::Collection::new();
    for (key, value) in links {
        let (collection, id, label) = match key.split_once('/') {
            Some(("rewrite", name)) => ("rewrite", name, None),
            Some(("zone", rest)) => match rest.split_once('/') {
                Some((zone, label)) => ("zone", zone, Some(label)),
                None => ("", "", None),
            },
            _ => ("", "", None),
        };
        if !collection.is_empty() && has(foreign, collection, id) {
            foreign
                .entry("certLink".to_owned())
                .or_default()
                .insert(key, value);
            continue;
        }
        let target = readable.get(collection).and_then(|c| c.get(id));
        let present = match (target, label) {
            (Some(_), None) => true,
            (Some(zone), Some(label)) => zone["records"]
                .as_array()
                .is_some_and(|records| records.iter().any(|r| r["label"] == label)),
            _ => false,
        };
        if present {
            kept.insert(key, value);
        } else if let Some(merged_links) = merged.get_mut("certLink") {
            merged_links.remove(&key);
        }
    }
    if merged.get("certLink").is_some_and(|c| c.is_empty()) {
        merged.remove("certLink");
    }
    if !kept.is_empty() {
        readable.insert("certLink".to_owned(), kept);
    }
}

/// JustPort parts (HTTPS, proxy) follow their entry: foreign entry = foreign
/// part, missing entry = dropped from the merge. An entry whose proxy part is
/// foreign goes foreign too, so it is never served without its access rules.
fn ha_route_port_tls(
    merged: &mut BTreeMap<String, ha::Collection>,
    readable: &mut BTreeMap<String, ha::Collection>,
    foreign: &mut BTreeMap<String, ha::Collection>,
) {
    let unreadable: Vec<String> = foreign
        .get("justportProxy")
        .map(|c| c.keys().cloned().collect())
        .unwrap_or_default();
    for name in unreadable {
        if let Some(entry) = readable.get_mut("justport").and_then(|c| c.remove(&name)) {
            foreign
                .entry("justport".to_owned())
                .or_default()
                .insert(name, entry);
        }
    }
    if readable.get("justport").is_some_and(|c| c.is_empty()) {
        readable.remove("justport");
    }
    ha_route_port_part(merged, readable, foreign, "justportCert");
    ha_route_port_part(merged, readable, foreign, "justportGatedCert");
    ha_route_port_part(merged, readable, foreign, "justportProxy");
    ha_route_port_part(merged, readable, foreign, "justportLocalTls");
}

fn ha_route_port_part(
    merged: &mut BTreeMap<String, ha::Collection>,
    readable: &mut BTreeMap<String, ha::Collection>,
    foreign: &mut BTreeMap<String, ha::Collection>,
    collection: &str,
) {
    let Some(parts) = readable.remove(collection) else {
        return;
    };
    let has = |map: &BTreeMap<String, ha::Collection>, name: &str| {
        map.get("justport").is_some_and(|c| c.contains_key(name))
    };
    let mut kept = ha::Collection::new();
    for (name, value) in parts {
        if has(foreign, &name) {
            foreign
                .entry(collection.to_owned())
                .or_default()
                .insert(name, value);
        } else if has(readable, &name) {
            kept.insert(name, value);
        } else if let Some(merged_parts) = merged.get_mut(collection) {
            merged_parts.remove(&name);
        }
    }
    if merged.get(collection).is_some_and(|c| c.is_empty()) {
        merged.remove(collection);
    }
    if !kept.is_empty() {
        readable.insert(collection.to_owned(), kept);
    }
}

/// Deserialise one merged collection back into a `Vec<T>`. An absent collection
/// is an empty vector (everything in it was deleted or there was never any).
fn ha_collect<T: serde::de::DeserializeOwned>(
    collections: &BTreeMap<String, ha::Collection>,
    name: &str,
) -> Result<Vec<T>, String> {
    let Some(entities) = collections.get(name) else {
        return Ok(Vec::new());
    };
    entities
        .values()
        .map(|value| serde_json::from_value(value.clone()).map_err(|error| error.to_string()))
        .collect()
}

/// Keep confirmed MFA across a sync and let it spread. Ordinary last-writer-wins
/// resolves the user record as a whole, so a node whose `admin` happened to carry
/// a later timestamp **without** MFA would strip the second factor from everyone
/// — exactly how an upgrade that first began syncing users could wipe MFA by mere
/// restart order. This closes that: for every synced account, if the local record
/// **or** the peer's record has *confirmed* MFA, the merged record keeps confirmed
/// MFA (and the stricter `mfaRequired`).
///
/// It is deterministic and symmetric — both nodes see the same local/peer pair and
/// pick the same second factor — so the nodes converge on "MFA on" instead of
/// flapping. The one deliberate trade-off is fail-safe: removing MFA no longer
/// propagates, so it must be cleared on each node (documented in the HA guide).
fn ha_reconcile_mfa(
    merged: &mut BTreeMap<String, ha::Collection>,
    local: &BTreeMap<String, ha::Collection>,
    remote: &BTreeMap<String, ha::Collection>,
) {
    let Some(users) = merged.get_mut("user") else {
        return;
    };
    // The record for `username` in a side's collection, if present and parseable.
    let user_in = |side: &BTreeMap<String, ha::Collection>, username: &str| -> Option<User> {
        side.get("user")
            .and_then(|entities| entities.get(username))
            .and_then(|value| serde_json::from_value(value.clone()).ok())
    };
    let confirmed = |user: &User| user.mfa.as_ref().is_some_and(|mfa| mfa.confirmed);

    for (username, value) in users.iter_mut() {
        let Ok(mut record) = serde_json::from_value::<User>(value.clone()) else {
            continue;
        };
        let candidates: [Option<User>; 2] = [user_in(local, username), user_in(remote, username)];

        // A user is required to use MFA if any side says so.
        let required =
            record.mfa_required || candidates.iter().flatten().any(|user| user.mfa_required);

        // If the merged record has no confirmed factor but a side does, adopt it.
        // Checking local first then peer is still symmetric: when only one side is
        // confirmed, both nodes pick that same side's secret.
        if !confirmed(&record) {
            if let Some(source) = candidates.iter().flatten().find(|user| confirmed(user)) {
                record.mfa = source.mfa.clone();
            }
        }
        record.mfa_required = required;

        if let Ok(reconciled) = serde_json::to_value(&record) {
            *value = reconciled;
        }
    }
}

/// The cluster config a snapshot side carries: its dedicated `cluster` entry if
/// present, else the copy inside its settings blob (an older peer carries it only
/// there), else the default (no primary designated).
fn cluster_of(side: &BTreeMap<String, ha::Collection>) -> Cluster {
    if let Some(value) = side
        .get("cluster")
        .and_then(|entities| entities.get("cluster"))
    {
        if let Ok(cluster) = serde_json::from_value::<Cluster>(value.clone()) {
            return cluster;
        }
    }
    side.get("settings")
        .and_then(|entities| entities.get("settings"))
        .and_then(|settings| settings.get("cluster"))
        .and_then(|value| serde_json::from_value::<Cluster>(value.clone()).ok())
        .unwrap_or_default()
}

/// The node id of the designated primary (the "main node") as of this sync. The
/// designation with the newer explicit `primary_set_at_ms` from either side wins, so
/// a follower recognises the primary from the primary's own snapshot on the very
/// first sync, before it has applied the designation locally; on a tie a non-empty id
/// wins, then the larger id, so both nodes agree. Empty when no primary is designated
/// on either side — the cluster then stays writable everywhere and syncs by
/// last-writer-wins, exactly as before a primary is chosen.
///
/// This is the single gate for the authoritative sync: once it names a primary, that
/// node owns the configuration and every other node mirrors it, so no out-of-date
/// node can clear a setting cluster-wide. `primary_set_at_ms` moves only on an
/// explicit primary change (see `ha_set_primary`), never on an ordinary settings
/// save, so an unrelated save can neither move nor clear the designation.
fn effective_primary(local: &ha::SyncSnapshot, remote: &ha::SyncSnapshot) -> String {
    let (l, r) = (
        cluster_of(&local.collections),
        cluster_of(&remote.collections),
    );
    let winner = if remote_designation_wins(&l, &r) {
        r
    } else {
        l
    };
    winner.primary_node_id.trim().to_owned()
}

/// Whether the peer's primary designation beats the local one: newer
/// `primary_set_at_ms` first, on a tie a non-empty id.
fn remote_designation_wins(l: &Cluster, r: &Cluster) -> bool {
    match r.primary_set_at_ms.cmp(&l.primary_set_at_ms) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => {
            (!r.primary_node_id.is_empty(), r.primary_node_id.as_str())
                > (!l.primary_node_id.is_empty(), l.primary_node_id.as_str())
        }
    }
}

/// Carry the winning primary designation into `merged`, whichever side's config
/// it otherwise keeps. Without this a primary that lost its own designation kept
/// its empty one, and the follower mirroring it cleared the primary cluster-wide.
fn adopt_winning_designation(
    merged: &mut ha::Merged,
    local: &ha::SyncSnapshot,
    remote: &ha::SyncSnapshot,
) {
    let (l, r) = (
        cluster_of(&local.collections),
        cluster_of(&remote.collections),
    );
    let source = if remote_designation_wins(&l, &r) {
        remote
    } else {
        local
    };
    let Ok(value) = serde_json::to_value(cluster_of(&source.collections)) else {
        return;
    };
    merged
        .collections
        .entry("cluster".to_owned())
        .or_default()
        .insert("cluster".to_owned(), value);
    let key = ha::entity_key("cluster", "cluster");
    if let Some(entry) = source.ledger.get(&key) {
        merged.ledger.insert(key, entry.clone());
    }
}

/// Resolve one sync cycle's configuration. When a primary (main node) is designated
/// it is authoritative: a follower mirrors the primary's config wholesale and never
/// lets its own — or another follower's — config win. That is what stops an
/// out-of-date node from clearing a setting (a protection toggle, the chosen primary,
/// the privacy module) cluster-wide just by saving something else with a newer stamp.
/// With no primary designated, fall back to the previous bidirectional
/// last-writer-wins so a plain cluster still converges, keeping the reconcile that
/// protects confirmed MFA. Pure over the two snapshots so it is unit-testable.
fn merge_config(local: &ha::SyncSnapshot, remote: &ha::SyncSnapshot) -> ha::Merged {
    let primary_id = effective_primary(local, remote);
    if primary_id.is_empty() {
        let mut merged = ha::merge(local, remote);
        ha_reconcile_mfa(
            &mut merged.collections,
            &local.collections,
            &remote.collections,
        );
        merged
    } else if remote.node_id == primary_id {
        // The peer is the primary: adopt its whole config (collections and ledger).
        // `ha_apply` restores this node's own identity fields afterward, so mirroring
        // never renames the node or repoints its certificates.
        let mut merged = ha::Merged {
            collections: remote.collections.clone(),
            ledger: remote.ledger.clone(),
        };
        adopt_winning_designation(&mut merged, local, remote);
        merge_node_side_writes(&mut merged, local, remote);
        merged
    } else {
        // Either this node is the primary, or the peer is another follower: keep this
        // node's own config and never adopt a non-primary's over it. A follower
        // receives the primary's config when it syncs against the primary itself.
        let mut merged = ha::Merged {
            collections: local.collections.clone(),
            ledger: local.ledger.clone(),
        };
        adopt_winning_designation(&mut merged, local, remote);
        merge_node_side_writes(&mut merged, local, remote);
        merged
    }
}

/// Collections written on whichever node a client happens to reach, not through
/// the (follower-gated) admin API. Mirroring would drop a follower's entry, so
/// these merge last-writer-wins in both directions even under a main node. None
/// at present, kept so a node-side collection can be added back without
/// reworking the merge.
const NODE_SIDE_COLLECTIONS: [&str; 0] = [];

/// Recovery codes used on any node stay used. A login on a follower removes a code
/// from that node's copy; the account itself keeps following the main node, but
/// when either side's code list is a strict subset of the kept one (codes were
/// consumed, not regenerated), the smaller list wins.
fn carry_consumed_recovery(
    merged: &mut ha::Merged,
    local: &ha::SyncSnapshot,
    remote: &ha::SyncSnapshot,
) {
    fn codes(user: &serde_json::Value) -> Option<Vec<String>> {
        user.get("mfa")?.get("recovery")?.as_array().map(|codes| {
            codes
                .iter()
                .filter_map(|c| c.as_str().map(str::to_owned))
                .collect()
        })
    }
    let Some(users) = merged.collections.get_mut("user") else {
        return;
    };
    for (name, user) in users.iter_mut() {
        let Some(mut kept) = codes(user) else {
            continue;
        };
        for side in [local, remote] {
            let Some(other) = side
                .collections
                .get("user")
                .and_then(|users| users.get(name))
                .and_then(codes)
            else {
                continue;
            };
            if other.len() < kept.len() && other.iter().all(|code| kept.contains(code)) {
                kept = other;
            }
        }
        if let Some(recovery) = user.get_mut("mfa").and_then(|mfa| mfa.get_mut("recovery")) {
            *recovery = serde_json::Value::from(kept);
        }
    }
}

fn merge_node_side_writes(
    merged: &mut ha::Merged,
    local: &ha::SyncSnapshot,
    remote: &ha::SyncSnapshot,
) {
    let only = |side: &ha::SyncSnapshot| ha::SyncSnapshot {
        node_id: side.node_id.clone(),
        collections: side
            .collections
            .iter()
            .filter(|(name, _)| NODE_SIDE_COLLECTIONS.contains(&name.as_str()))
            .map(|(name, entities)| (name.clone(), entities.clone()))
            .collect(),
        ledger: side
            .ledger
            .iter()
            .filter(|(key, _)| {
                NODE_SIDE_COLLECTIONS
                    .iter()
                    .any(|name| key.starts_with(&format!("{name}/")))
            })
            .map(|(key, meta)| (key.clone(), meta.clone()))
            .collect(),
        version: String::new(),
        roster: BTreeMap::new(),
        meta: None,
    };
    let (local_part, remote_part) = (only(local), only(remote));
    let mut part = ha::merge(&local_part, &remote_part);
    for name in NODE_SIDE_COLLECTIONS {
        merged.collections.remove(name);
        if let Some(entities) = part.collections.remove(name) {
            merged.collections.insert(name.to_owned(), entities);
        }
    }
    merged.ledger.retain(|key, _| {
        !NODE_SIDE_COLLECTIONS
            .iter()
            .any(|name| key.starts_with(&format!("{name}/")))
    });
    merged.ledger.extend(part.ledger);
    carry_consumed_recovery(merged, local, remote);
}

#[cfg(test)]
thread_local! {
    static HA_APPLY_FAIL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Apply a merged set of collections to the live stores, reusing the same
/// `replace`/`set` paths as a backup restore. Rewrites go first because they are
/// validated as they are stored, so an invalid merge is rejected before anything
/// else is touched.
fn ha_apply(
    state: &AppState,
    collections: &BTreeMap<String, ha::Collection>,
) -> Result<(), String> {
    // JustConnect first: a failed import stops this cycle before anything is
    // committed, so the old local state never spreads as deletions.
    let mut connect = connect::ConnectBackup {
        data: justdns_connect::Data {
            folders: ha_collect(collections, "connectFolder")?,
            hosts: ha_collect(collections, "connectHost")?,
            credentials: Vec::new(),
            scripts: Vec::new(),
        },
        secrets: BTreeMap::new(),
    };
    for sync in ha_collect::<ConnectCredentialSync>(collections, "connectCredential")? {
        if let Some(secret) = sync.secret {
            connect.secrets.insert(sync.credential.id.clone(), secret);
        }
        connect.data.credentials.push(sync.credential);
    }
    state
        .connect
        .import(connect)
        .map_err(|error| format!("JustConnect: {error}"))?;

    let acme_settings: Vec<justacme::AcmeSettings> = ha_collect(collections, "acmeSettings")?;
    state
        .acme
        .import(justacme::AcmeBackup {
            settings: acme_settings.into_iter().next().unwrap_or_default(),
            providers: ha_collect(collections, "acmeProvider")?,
            orders: ha_collect(collections, "acmeOrder")?,
        })
        .map_err(|error| format!("JustACME: {error}"))?;

    // Links come from "certLink" only; no entry = no link.
    let links: BTreeMap<String, CertLink> = collections
        .get("certLink")
        .map(|entities| {
            entities
                .iter()
                .filter_map(|(key, value)| {
                    serde_json::from_value(value.clone())
                        .ok()
                        .map(|link| (key.clone(), link))
                })
                .collect()
        })
        .unwrap_or_default();
    let link = |key: String| links.get(&key).cloned().unwrap_or_default();

    let mut rewrites: Vec<Rewrite> = ha_collect(collections, "rewrite")?;
    for rewrite in &mut rewrites {
        rewrite.cert = link(ha_cert_key("rewrite", &rewrite.name, None));
    }
    let aliases: Vec<Alias> = ha_collect(collections, "alias")?;
    state
        .rewrites
        .replace_all(rewrites, aliases)
        .map_err(|error| error.to_string())?;

    let mut zones: Vec<justdns_zone::Zone> = ha_collect(collections, "zone")?;
    for zone in &mut zones {
        for record in &mut zone.records {
            record.cert = link(ha_cert_key("zone", &zone.name, Some(&record.label)));
        }
    }
    state.zones.replace(zones).map_err(|(_, message)| message)?;
    #[cfg(test)]
    if HA_APPLY_FAIL.with(std::cell::Cell::get) {
        return Err("test: store write failed".into());
    }

    let mut port_entries: Vec<justport::PortEntry> = ha_collect(collections, "justport")?;
    let tls_of = |name: &str| -> BTreeMap<String, justport::PortTls> {
        collections
            .get(name)
            .map(|entities| {
                entities
                    .iter()
                    .filter_map(|(key, value)| {
                        serde_json::from_value(value.clone())
                            .ok()
                            .map(|tls| (key.clone(), tls))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let port_tls = tls_of("justportCert");
    let gated_tls = tls_of("justportGatedCert");
    let port_proxy: BTreeMap<String, justport_proxy::ProxySettings> = collections
        .get("justportProxy")
        .map(|entities| {
            entities
                .iter()
                .filter_map(|(key, value)| {
                    serde_json::from_value(value.clone())
                        .ok()
                        .map(|proxy| (key.clone(), proxy))
                })
                .collect()
        })
        .unwrap_or_default();
    let port_local: std::collections::BTreeSet<&String> = collections
        .get("justportLocalTls")
        .map(|entities| entities.keys().collect())
        .unwrap_or_default();
    let mut ca_changed = false;
    if let Some(ca) = state.port.local_ca() {
        let record = collections
            .get("localCa")
            .and_then(|entities| entities.get("ca"))
            .and_then(|value| serde_json::from_value(value.clone()).ok());
        match ca.replace_from(record.as_ref()) {
            Ok(true) => {
                state.port.reload_certs();
                ca_changed = true;
            }
            Ok(false) => {}
            Err(error) => {
                warn!(%error, "ha: local CA from the cluster unusable, kept the local one")
            }
        }
    }
    for entry in &mut port_entries {
        entry.proxy = port_proxy.get(&entry.name).cloned();
        // Gated HTTPS only together with its gate (fail closed).
        let gated = gated_tls
            .get(&entry.name)
            .filter(|_| justport_proxy::is_gated(entry.proxy.as_ref()));
        let tls = gated
            .or_else(|| port_tls.get(&entry.name))
            .cloned()
            .unwrap_or_default();
        entry.public_name = tls.public_name;
        entry.cert = tls.cert;
        entry.local_tls = entry.public_name.is_none() && port_local.contains(&entry.name);
    }
    state
        .port
        .replace(port_entries)
        .map_err(|(_, message)| message)?;

    let devices: Vec<Device> = ha_collect(collections, "device")?;
    let groups: Vec<Group> = ha_collect(collections, "group")?;
    state
        .clients
        .replace(devices, groups)
        .map_err(|error| error.to_string())?;

    let schedules: Vec<Schedule> = ha_collect(collections, "schedule")?;
    state
        .schedules
        .replace(schedules)
        .map_err(|error| error.to_string())?;

    let custom_lists: Vec<CustomList> = ha_collect(collections, "custom_list")
        .unwrap_or_default();
    let lists = UserLists {
        allow: ha_collect::<ListEntry>(collections, "allow")?,
        block: ha_collect::<ListEntry>(collections, "block")?,
        subscriptions: ha_collect::<Subscription>(collections, "subscription")?,
        custom_lists,
        migrated: true,
        migration_notice_dismissed: false,
    };
    state
        .lists
        .replace(lists)
        .map_err(|error| error.to_string())?;

    // Users carry the full record (hash, role, MFA secret and recovery). An
    // absent collection means the peer predates user sync — leave the local
    // accounts alone rather than wiping them. A merged set with no administrator
    // is refused by the store; skip it this cycle (logging) instead of failing
    // the whole sync, so config still converges and the node keeps its accounts.
    let mut users: Vec<User> = ha_collect(collections, "user")?;
    let mut tokens: HashMap<String, Vec<justdns_auth::ApiToken>> = HashMap::new();
    for sync in ha_collect::<TokenSync>(collections, "apiToken")? {
        tokens.entry(sync.owner).or_default().push(sync.token);
    }
    for user in &mut users {
        let mut own = tokens.remove(&user.username).unwrap_or_default();
        own.sort_by_key(|token| token.created_ms);
        own.truncate(justdns_auth::MAX_TOKENS_PER_USER);
        user.tokens = own;
    }
    if !users.is_empty() {
        let before = state.users.snapshot();
        match state.users.replace(users) {
            Ok(()) => forget_vanished_users(state, &before),
            Err(AuthError::LastAdmin) => {
                warn!("ha: skipped user sync — merged set had no administrator");
            }
            Err(error) => return Err(error.to_string()),
        }
    }

    let oidc_providers: Vec<justdns_auth::oidc::OidcProvider> =
        ha_collect(collections, "oidcProvider")?;
    if !oidc_providers.is_empty() {
        let _ = state.users.replace_oidc_providers(oidc_providers);
    }

    // Apply the shared certificate store before the settings, so a certificate id
    // a setting (e.g. the module web server) names already exists. Skipped when this node
    // has no store.
    if let Some(store) = &state.certs {
        let certs: Vec<CertRecord> = ha_collect(collections, "cert")?;
        let prints = |store: &CertStore| {
            store
                .list()
                .into_iter()
                .map(|info| (info.id, info.fingerprint))
                .collect::<Vec<_>>()
        };
        let before = prints(store);
        store
            .replace_from_records(&certs)
            .map_err(|error| error.to_string())?;
        // DoT/DoH and the module web server serve the synced material too.
        match &state.cert_reload {
            Some(reload) if prints(store) != before => reload(),
            _ => state.port.reload_certs(),
        }
        // Root taken from a peer: minted certificates follow it here.
        if ca_changed && mints_local_ca(state) {
            justport::tend_local_ca_held(state);
        }
    }

    // When the settings blob itself was not readable (a newer release's field), the
    // separately synced module server and main node entries still apply on top of
    // the local settings, so this node keeps following a main node change.
    let settings_value = collections
        .get("settings")
        .and_then(|entities| entities.get("settings"))
        .cloned()
        .or_else(|| {
            let separate = ["cluster", "blockPage", "homeLocalTls", "webHttps"]
                .iter()
                .any(|name| collections.contains_key(*name));
            separate
                .then(|| serde_json::to_value(state.config.get()).ok())
                .flatten()
        });
    if let Some(value) = settings_value {
        // Felder, die ein aelterer Peer nicht kennt, behalten den lokalen Wert.
        let value = match (serde_json::to_value(state.config.get()), value) {
            (Ok(serde_json::Value::Object(mut merged)), serde_json::Value::Object(incoming)) => {
                let legacy_only = !incoming.contains_key("portal");
                merged.extend(incoming);
                // Ein aelterer Peer schickt den alten Namen. Beide Namen zugleich
                // sind fuer serde ein doppeltes Feld, also den alten nur dann
                // uebernehmen, wenn der Peer den neuen nicht geschickt hat.
                if let Some(legacy) = merged.remove("blockPage")
                    && legacy_only
                {
                    merged.insert("portal".to_owned(), legacy);
                }
                serde_json::Value::Object(merged)
            }
            (_, value) => value,
        };
        let mut settings: Settings =
            serde_json::from_value(value).map_err(|error| error.to_string())?;
        // Restore the node-local identity fields the snapshot blanks, so a merge
        // never renames this node, re-mints its certificate, repoints its DoT/DoH
        // certificate selections (each node picks a cert for its own hostname), or
        // changes the address it is reached at. The chosen certificate id is shared
        // and kept.
        let local = state.config.get();
        settings.instance_name = local.instance_name;
        settings.encrypted_dns.hostname = local.encrypted_dns.hostname;
        settings.encrypted_dns.dot_cert_id = local.encrypted_dns.dot_cert_id;
        settings.encrypted_dns.doh_cert_id = local.encrypted_dns.doh_cert_id;
        // Dashboard HTTPS from its own entry; a peer without it keeps this node's.
        settings.web_https = collections
            .get("webHttps")
            .and_then(|c| c.get("webHttps"))
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_else(|| local.web_https.clone());
        settings.portal.server_ipv4 = local.portal.server_ipv4.clone();
        settings.portal.server_ipv6 = local.portal.server_ipv6.clone();
        // The module server is also synced as its own entry, with an independent
        // timestamp, so an unrelated settings change on a peer cannot flip it off.
        // Prefer that entry when present (under the old name too, for a peer that
        // only knows that one); a peer old enough to carry it only inside the
        // settings blob falls through to the value deserialised above. Its own
        // server IPs stay node-local either way.
        if let Some(portal_value) = collections
            .get("blockPage")
            .and_then(|entities| entities.get("blockPage"))
        {
            let mut portal: PortalServer = serde_json::from_value(portal_value.clone())
                .map_err(|error| error.to_string())?;
            portal.server_ipv4 = local.portal.server_ipv4;
            portal.server_ipv6 = local.portal.server_ipv6;
            settings.portal = portal;
        }
        // The cluster primary designation travels as its own entry with an
        // independent timestamp (like the module server), so an unrelated settings
        // change on a peer cannot clear the chosen primary through the shared
        // blob. Prefer that entry when present; an older peer that only carries the
        // designation inside the settings blob falls through to the value
        // deserialised above.
        if let Some(cluster_value) = collections
            .get("cluster")
            .and_then(|entities| entities.get("cluster"))
        {
            settings.cluster =
                serde_json::from_value(cluster_value.clone()).map_err(|error| error.to_string())?;
        }
        let home_local = collections.get("homeLocalTls");
        for portal in &mut settings.home.portals {
            portal.local_tls = home_local.is_some_and(|c| c.contains_key(&portal.id));
        }
        let changed = changed_settings_fields(&state.config.get(), &settings);
        state
            .config
            .set(settings)
            .map_err(|error| error.to_string())?;
        if !changed.is_empty() {
            record(
                state,
                AuditEntry::success("ha:cluster", "settings.sync").detail(audit_fields(&changed)),
            );
        }
    }

    // Apply the cluster-wide troubleshooting pause, independently of the settings
    // blob: a pause armed on any node pauses them all until the shared deadline,
    // and its removal (the entry tombstoned once the pause ends or expires) resumes
    // blocking everywhere. Absent means no node is paused, so clear any local pause.
    // The deadline is absolute, so every node expires together.
    match collections
        .get("blockingPause")
        .and_then(|entities| entities.get("blockingPause"))
    {
        Some(value) => {
            let pause: BlockingPauseSync =
                serde_json::from_value(value.clone()).map_err(|error| error.to_string())?;
            // Flush the cache when this node newly enters (or re-targets) a pause,
            // so it clears stale or negative cache entries exactly like the node the
            // pause was armed on. Compare against the *raw* stored deadline, not the
            // expired-reads-as-None view: a steady sync re-sends the same deadline
            // every cycle, and once the local clock passes it the None view would
            // make every cycle look like a fresh pause and flush the cache on each
            // one. The raw value stays equal, so a re-sent deadline never re-flushes.
            if state.config.pause_until_raw() != pause.until_ms {
                state.cache.clear();
            }
            state.config.set_blocking_pause_until(pause.until_ms);
        }
        None => state.config.resume_blocking(),
    }

    // DHCP-Leases vom Peer uebernehmen.
    let dhcp_leases: Vec<justdns_dhcp::Lease> = ha_collect(collections, "dhcpLease")?;
    if !dhcp_leases.is_empty() {
        state.dhcp.apply_leases(dhcp_leases);
    }

    Ok(())
}

/// One sync cycle against a single peer: refresh the local ledger, pull the
/// peer's snapshot, merge both the config and the roster, and apply the config
/// when it changed anything. Returns an error string on any failure so the caller
/// can record it against that peer for the status view. The first-join winner bump
/// is not here — it is applied once at connect time (see [`ha::Ha::connect`]).
fn sync_peer(state: &AppState, peer: &ha::Peer) -> Result<ha_diag::Observation, String> {
    let sent = now_ms();
    let remote = state.ha.fetch_snapshot(&peer.url)?;
    let received = now_ms();
    let observation = ha_diag::Observation {
        version: remote.version.clone(),
        clock_skew_ms: remote
            .meta
            .as_ref()
            .map(|meta| meta.now_ms as i64 - (sent / 2 + received / 2) as i64),
        skew_slack_ms: received.saturating_sub(sent) / 2,
        started_ms: remote.meta.as_ref().map(|meta| meta.started_ms),
        updater: remote.meta.as_ref().and_then(|meta| meta.updater),
        checksums: ha::checksums(&remote.ledger),
        draining_until_ms: remote.meta.as_ref().and_then(|meta| meta.draining_until_ms),
        health: remote
            .meta
            .as_ref()
            .and_then(|meta| meta.health.clone())
            .map(|health| Box::new(health.clamped())),
    };

    // Everything from the local refresh to the apply runs under the sync lock and
    // after the fetch, so an edit made while the fetch was in flight is part of the
    // local side instead of being reverted by a stale capture.
    if !sync_peer_config(state, &remote)? {
        return Ok(observation);
    }

    // Stage C: pull this peer's own query-log events and union them into our
    // durable log, incrementally by a per-peer watermark. Best-effort — a failed
    // or partial pull just resumes next cycle — so it never fails the config sync.
    sync_peer_queries(state, &remote.node_id, &peer.url);
    // Stage D: pull audit entries from the peer and merge (primary collects all).
    sync_peer_audit(state, &remote.node_id, &peer.url);
    Ok(observation)
}

/// A peer error as the status view shows it: a clock skew refusal (412) is named,
/// everything else passes as it is.
/// Audit detail: a node that had left opened its cluster API again.
const HA_REOPENED: &str = "node had left the cluster, cluster API open again for a join";

/// 404 from the other side: cluster API closed or wrong address.
const HA_PEER_NOT_FOUND: &str = "the other node answered 404: high availability is not enabled there, no cluster key is set, or that node left or was removed from the cluster (then switch high availability on there again, or start the join on that node), or the address does not reach JustDNS (with macvlan use the container's own IP, not the host IP)";

fn ha_friendly_error(error: &str) -> String {
    if error.contains("status: 412") || error.contains("status code 412") {
        "clock skew over 60 s between this node and the peer; check NTP/time sync on both"
            .to_owned()
    } else if error.contains("status: 404")
        || error.contains("status code 404")
        || error.contains("http status 404")
    {
        HA_PEER_NOT_FOUND.to_owned()
    } else {
        error.to_owned()
    }
}

/// Whether this node runs the scheduled off-box backup. With a main node only the
/// main node does; without one, in a paired cluster only the member with the
/// lowest node id does, so the nodes do not write N copies to the same share and
/// prune each other's history.
pub(crate) fn runs_cluster_backup(state: &AppState) -> bool {
    let role = cluster_role(state);
    let primary_removed = role.primary_node_id.as_ref().is_some_and(|id| {
        state
            .ha
            .roster()
            .get(id)
            .is_some_and(|member| member.deleted)
    });
    if (role.primary_node_id.is_some() && !primary_removed)
        || state.ha.peers().is_empty()
        || !state.ha.enabled()
    {
        return role.is_primary;
    }
    // Only peers synced within the last day count, so a node that is down for
    // good does not stop the cluster's backups.
    let me = state.ha.node_id();
    let recent = now_ms().saturating_sub(MS_PER_DAY as u64);
    let lowest_other = state
        .ha
        .peers()
        .into_iter()
        .filter(|peer| peer.last_sync_ms.is_some_and(|at| at >= recent))
        .filter_map(|peer| peer.peer_node_id)
        .min();
    lowest_other.is_none_or(|other| me < other)
}

/// Whether this node may create the cluster's local CA: the one that runs the
/// cluster backup, and in a paired cluster only after a first sync (the
/// peers' root comes first, a fresh one would win the sync).
pub(crate) fn mints_local_ca(state: &AppState) -> bool {
    if state.ha.enabled()
        && !state.ha.peers().is_empty()
        && state.ha.peers().iter().all(|peer| peer.last_sync_ms.is_none())
    {
        return false;
    }
    runs_cluster_backup(state)
}

/// No local CA store here: its root passes through untouched.
fn ha_route_local_ca(
    state: &AppState,
    readable: &mut BTreeMap<String, ha::Collection>,
    foreign: &mut BTreeMap<String, ha::Collection>,
) {
    if state.port.local_ca().is_none()
        && let Some(ca) = readable.remove("localCa")
    {
        foreign.entry("localCa".to_owned()).or_default().extend(ca);
    }
}

/// The locked part of a peer sync: roster, refresh, merge, apply. `Ok(false)` when
/// the peer's roster showed we were removed and we left.
fn sync_peer_config(state: &AppState, remote: &ha::SyncSnapshot) -> Result<bool, String> {
    let _guard = ha_sync_guard();

    // Learn the peer's roster so new members become visible to the auto-mesh, and
    // refresh its displayed version from the snapshot (it upgrades without re-pairing,
    // so the version captured at connect time would otherwise stay frozen).
    state.ha.merge_roster_in(&remote.roster);
    if state.ha.detached() {
        // The peer's roster says we were removed: we just left, so stop here.
        ha_forget_designation(state);
        return Ok(false);
    }
    ha_clear_removed_primary(state);
    state.ha.note_peer_version(&remote.node_id, &remote.version);

    // Back after more than the tombstone window: peers may have pruned deletions
    // we never saw, so hand every collision to the cluster this once.
    if state.ha.take_adopt_pending() {
        state.ha.restamp_ledger_for_adopt();
    }
    let (local_collections, local_ledger) = ha_refresh(state);

    let local = ha::SyncSnapshot {
        node_id: state.ha.node_id(),
        collections: local_collections.clone(),
        ledger: local_ledger,
        version: state.ha.version(),
        roster: state.ha.roster(),
        meta: None,
    };
    let mut merged = merge_config(&local, remote);

    // Split off what this build cannot read; it is passed through, not applied.
    let (mut readable, mut foreign) = ha_split_foreign(&merged.collections);
    ha_route_cert_links(&mut merged.collections, &mut readable, &mut foreign);
    ha_route_port_tls(&mut merged.collections, &mut readable, &mut foreign);
    if state.certs.is_none() {
        // No certificate store here: pass certificates through untouched.
        if let Some(certs) = readable.remove("cert") {
            foreign.entry("cert".to_owned()).or_default().extend(certs);
        }
    }
    ha_route_local_ca(state, &mut readable, &mut foreign);
    // Readable now, foreign before (after an upgrade): the stores lack it yet.
    let adopted = state.ha.foreign().iter().any(|(name, entities)| {
        readable
            .get(name)
            .is_some_and(|now| entities.keys().any(|id| now.contains_key(id)))
    });

    // Only touch the stores when the merge actually changed local state, so a
    // steady state does not reload lists or rewrite the config every cycle.
    if merged.collections != local_collections || adopted {
        // Apply is not atomic: during it, pass through old and new foreign, so a
        // failure mid-way loses neither adopted nor newly unreadable entities.
        let mut interim = state.ha.foreign();
        for (name, entities) in &foreign {
            interim
                .entry(name.clone())
                .or_default()
                .extend(entities.clone());
        }
        state.ha.set_foreign(interim);
        state.ha.set_pending_ledger(Some(merged.ledger.clone()));
        if let Err(error) = ha_apply(state, &readable) {
            state.ha.set_pending_ledger(None);
            return Err(error);
        }
    }
    state.ha.set_foreign(foreign);
    let mut ledger = merged.ledger;
    ha::prune_tombstones(&mut ledger, now_ms(), ha::TOMBSTONE_RETAIN_MS);
    state.ha.set_ledger(ledger);
    Ok(true)
}

/// Pull one peer's query-log events since our watermark and ingest them. Bounded
/// to the retention window (we never want rows we would immediately prune) and to
/// [`HA_QUERY_PULL_LIMIT`] per cycle; the watermark then advances to the newest
/// row durably queued, so the next cycle resumes from there.
fn sync_peer_queries(state: &AppState, peer_node_id: &str, peer_url: &str) {
    // Ein Schnitt, den dieser Node beim Loeschen verpasst hat, geht zuerst raus.
    log_purge::catch_up_peer(state, peer_node_id, peer_url);
    let retention_days = i64::from(state.config.get().log_retention_days.max(1));
    let window_start = now_ms() as i64 - retention_days * MS_PER_DAY;
    // First sync for this peer: pull the whole retention window. Afterwards resume
    // at the watermark, but never reach back past the window.
    let since_ms = state
        .ha
        .query_watermark(peer_node_id)
        .map_or(window_start, |wm| wm.max(window_start));

    match state
        .ha
        .fetch_queries::<HaQueriesPage>(peer_url, since_ms, HA_QUERY_PULL_LIMIT)
    {
        Ok(page) => {
            if let Some(new_watermark) = state.store.ingest_remote(peer_node_id, &page.events) {
                state.ha.set_query_watermark(peer_node_id, new_watermark);
            }
            justdns_journal::transition(
                justdns_journal::Area::Ha,
                &format!("querylog:{peer_node_id}"),
                true,
                "querylog-pull",
                format!("from {peer_node_id}: works again"),
            );
        }
        Err(error) => {
            warn!(%error, peer = %peer_node_id, "peer query-log pull failed");
            justdns_journal::transition(
                justdns_journal::Area::Ha,
                &format!("querylog:{peer_node_id}"),
                false,
                "querylog-pull",
                format!("from {peer_node_id}: {error}"),
            );
        }
    }
}

fn sync_peer_audit(state: &AppState, peer_node_id: &str, peer_url: &str) {
    match state.ha.fetch_audit(peer_url) {
        Ok(entries) => {
            if !entries.is_empty() {
                let _ = state.audit.merge_remote(entries);
            }
        }
        Err(error) => {
            warn!(%error, peer = %peer_node_id, "peer audit-log pull failed");
        }
    }
}

/// One mesh cycle: sync every peer independently (recording each outcome against
/// that peer), then auto-connect to any roster member we have learned but are not
/// yet meshed with. Isolating the peers means one node being down never stops the
/// others from converging, and a node coming back online catches up on the next
/// cycle without any manual step.
fn sync_mesh(state: &AppState) {
    state.ha.mark_alive();
    for peer in state.ha.peers() {
        if state.ha.detached() {
            break;
        }
        let Some(node_id) = peer.peer_node_id.clone() else {
            continue;
        };
        let started = Instant::now();
        let result = sync_peer(state, &peer).map_err(|error| ha_friendly_error(&error));
        let duration_ms = started.elapsed().as_millis() as u64;
        // Während des Abgleichs entfernt: nichts verbuchen
        let still_member = state
            .ha
            .peers()
            .iter()
            .any(|p| p.peer_node_id.as_deref() == Some(node_id.as_str()));
        if !still_member {
            continue;
        }
        match result {
            Ok(observation) => {
                justdns_journal::transition(
                    justdns_journal::Area::Ha,
                    &format!("sync:{node_id}"),
                    true,
                    "sync",
                    format!(
                        "sync with {} ({node_id}) ok again, {duration_ms} ms",
                        peer.url
                    ),
                );
                state
                    .ha
                    .diag()
                    .record(&node_id, Ok(observation), duration_ms, now_ms());
                state.ha.record_sync(&node_id, Ok(()));
            }
            Err(error) => {
                justdns_journal::transition(
                    justdns_journal::Area::Ha,
                    &format!("sync:{node_id}"),
                    false,
                    "sync",
                    format!("sync with {} ({node_id}) failed: {error}", peer.url),
                );
                state
                    .ha
                    .diag()
                    .record(&node_id, Err(&error), duration_ms, now_ms());
                state.ha.record_sync(&node_id, Err(error));
            }
        }
    }
    ha_tools::settle_drills(state);
    state.ha.prune_roster(now_ms(), ha::TOMBSTONE_RETAIN_MS);
    // New members discovered via any peer's roster this cycle (or earlier) get
    // meshed now. Each connection is isolated; an unreachable member is retried
    // next cycle. New peers are synced on the following cycle.
    state.ha.auto_mesh();

    // Auto-evict peers that have been unreachable for 7+ days.
    let evictees = state.ha.peers_due_for_eviction();
    for (node_id, _url) in &evictees {
        info!(node_id, "auto-evicting peer offline for 7+ days");
        justdns_journal::warn(justdns_journal::Area::Ha, format!("evict:{node_id}"))
            .key("eviction")
            .detail(format!(
                "node {node_id} evicted after 7 days offline"
            ))
            .record();
        state.ha.disconnect(node_id);
    }
    if !evictees.is_empty() {
        let remaining_peers = state.ha.peers();
        for (node_id, _url) in &evictees {
            ha_broadcast_depart(state, node_id, now_ms(), &remaining_peers);
        }
    }
}

/// VIP-Pruefung: Election + State-Machine.
fn vip_check(state: &AppState) {
    let cfg = state.config.get();
    let vip_addr = cfg.cluster.cluster_vip;
    let vip_iface = cfg.cluster.cluster_vip_interface.as_deref();
    let roster = state.ha.roster();
    let my_id = state.ha.node_id();
    let now = now_ms();

    let my_healthy = roster
        .get(&my_id)
        .is_some_and(|m| now.saturating_sub(m.at_ms) < vip::VIP_DEAD_MS);

    state.vip.check(&my_id, vip_addr, vip_iface, &roster, now, my_healthy);

    // VIP-Halte-Status im Roster aktualisieren
    let vip_state = state.vip.state();
    match vip_state {
        vip::VipState::Holding => {
            let member = roster.get(&my_id);
            if member.is_none_or(|m| m.vip_held_since_ms.is_none()) {
                state.ha.set_own_vip_held(Some(now));
            }
        }
        _ => {
            let member = roster.get(&my_id);
            if member.is_some_and(|m| m.vip_held_since_ms.is_some()) {
                state.ha.set_own_vip_held(None);
            }
        }
    }
}

/// Best-effort: tell every listed peer that `node_id` has left, so the removal
/// reaches the mesh at once. A peer unreachable right now still learns of it from
/// the roster tombstone on a later sync cycle, so a failure here is only logged.
fn ha_broadcast_depart(state: &AppState, node_id: &str, at_ms: u64, peers: &[ha::Peer]) {
    for peer in peers {
        if let Err(error) = state.ha.notify_depart(&peer.url, node_id, at_ms) {
            warn!(%error, peer = %peer.url, "could not announce node departure");
            justdns_journal::warn(justdns_journal::Area::Ha, "depart-broadcast")
                .detail(format!(
                    "{} not told about removal of {node_id}: {error}",
                    peer.url
                ))
                .record();
        }
    }
}

/// Authorize a peer request: the HA peer API must be open (enabled + key set), and
/// the request must carry a valid sealed `X-Ha-Auth` token — proof that the caller
/// holds the shared key, without the key ever travelling. Returns the caller's
/// authenticated identity, or the error response to send.
pub(crate) fn ha_peer_authorize(
    state: &AppState,
    headers: &HeaderMap,
    method: &str,
    path: &str,
) -> Result<ha::PeerAuth, StatusCode> {
    if !state.ha.peer_api_open() {
        return Err(StatusCode::NOT_FOUND);
    }
    let token = headers
        .get("x-ha-auth")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    match state.ha.verify_peer_auth(token, method, path) {
        Some(caller) => {
            state.peer_auth_throttle.clear(HA_PEER_THROTTLE_KEY);
            Ok(caller)
        }
        None if state.ha.peer_auth_skew_ms(token).is_some() => {
            // Holds the key, but the clocks disagree: say so, and do not count it
            // as a wrong guess.
            Err(StatusCode::PRECONDITION_FAILED)
        }
        None => {
            // Once too many wrong guesses pile up in the window, refuse further ones
            // so the shared key — which alone unlocks the credential-bearing snapshot
            // — cannot be brute-forced against this endpoint at line rate.
            if state.peer_auth_throttle.is_locked(HA_PEER_THROTTLE_KEY) {
                return Err(StatusCode::TOO_MANY_REQUESTS);
            }
            state.peer_auth_throttle.note_failure(HA_PEER_THROTTLE_KEY);
            Err(StatusCode::UNAUTHORIZED)
        }
    }
}

/// Verify that the authenticated peer is the designated primary. Management
/// operations (node-config push, remote update, drain) must only be accepted
/// from the primary, not from an arbitrary key holder.
pub(crate) fn require_caller_is_primary(
    state: &AppState,
    caller: &ha::PeerAuth,
) -> Result<(), (StatusCode, String)> {
    let role = cluster_role(state);
    match &role.primary_node_id {
        Some(primary) if *primary == caller.node_id => Ok(()),
        Some(_) => Err((
            StatusCode::FORBIDDEN,
            "only the primary node may issue this request".to_owned(),
        )),
        None => Ok(()),
    }
}

/// Note the caller's authenticated identity (id + address), so a node that only ever
/// pulls still becomes visible to the mesh (we connect back to it from the roster).
/// The identity comes from the verified token, so it is authenticated.
fn ha_note_caller(state: &AppState, caller: &ha::PeerAuth) {
    if let Some(url) = &caller.self_url {
        if !caller.node_id.is_empty() && !url.is_empty() {
            let known = ha_knows_peer(state, &caller.node_id);
            state
                .ha
                .note_announced(&caller.node_id, url, caller.self_at_ms);
            if !known && ha_knows_peer(state, &caller.node_id) {
                justdns_journal::ok(justdns_journal::Area::Ha, "peer-joined")
                    .detail(format!("{} ({}) joined", audit_url(url), caller.node_id))
                    .record();
                record(
                    state,
                    AuditEntry::success(format!("peer:{}", caller.node_id), "ha.peer.joined")
                        .target(audit_url(url)),
                );
            }
        }
    }
}

fn ha_knows_peer(state: &AppState, node_id: &str) -> bool {
    state
        .ha
        .peers()
        .iter()
        .any(|peer| peer.peer_node_id.as_deref() == Some(node_id))
}

/// Peer address for the audit trail: trimmed, no credentials, bounded.
fn audit_url(url: &str) -> String {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let clean = if scheme.is_empty() {
        format!("{host}{path}")
    } else {
        format!("{scheme}://{host}{path}")
    };
    clean.chars().take(200).collect()
}

/// Seal a JSON response body under the cluster key, so a peer payload (which carries
/// certificate keys, password hashes and MFA secrets) never leaves in clear. Returns
/// 404 if no key is set — in which case the peer API is closed anyway.
fn ha_sealed<T: Serialize>(state: &AppState, value: &T) -> Response {
    let json = match serde_json::to_vec(value) {
        Ok(json) => json,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    match state.ha.seal_for_peer(&json) {
        Some(sealed) => {
            ([(header::CONTENT_TYPE, "application/octet-stream")], sealed).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Peer handshake: identify this node to a peer that holds the shared key. Used
/// by the connect flow to validate a pairing before storing it. Also learns the
/// caller, so seeding one direction meshes both.
async fn ha_hello(
    State(state): State<AppState>,
    ClientAddr(ip): ClientAddr,
    headers: HeaderMap,
) -> Response {
    let caller = match ha_peer_authorize(&state, &headers, "GET", "/api/ha/hello") {
        Ok(caller) => caller,
        Err(deny) => return deny.into_response(),
    };
    ha_note_caller(&state, &caller);
    note_peer_seen(&state, &caller.node_id, &headers, ip);
    ha_sealed(
        &state,
        &ha::Hello {
            node_id: state.ha.node_id(),
            version: state.status.version().to_owned(),
            updater: Some(own_updater(&state)),
            now_ms: Some(now_ms()),
            update: state.update.progress().map(|progress| ha::HelloUpdate {
                phase: progress.phase.chars().take(32).collect(),
                target_version: progress
                    .target_version
                    .map(|version| version.chars().take(32).collect()),
                updated_at_ms: progress.updated_at_ms,
                message: progress
                    .message
                    .map(|message| message.chars().take(200).collect()),
            }),
        },
    )
}

/// Peer snapshot: this node's current collections, ledger and roster, for the peer
/// to merge. Refreshing the ledger here keeps a served snapshot current between the
/// local loop's cycles; the roster lets the peer discover the rest of the mesh.
async fn ha_snapshot(
    State(state): State<AppState>,
    ClientAddr(ip): ClientAddr,
    headers: HeaderMap,
) -> Response {
    let caller = match ha_peer_authorize(&state, &headers, "GET", "/api/ha/snapshot") {
        Ok(caller) => caller,
        Err(deny) => return deny.into_response(),
    };
    ha_note_caller(&state, &caller);
    note_peer_seen(&state, &caller.node_id, &headers, ip);
    // Zustand liest Dateisystem: nicht auf dem Async-Worker
    let meta = tokio::task::spawn_blocking({
        let state = state.clone();
        move || ha_node_meta(&state)
    })
    .await
    .unwrap_or_else(|_| ha_node_meta(&state));
    let (collections, ledger) = {
        let _guard = ha_sync_guard();
        ha_refresh(&state)
    };
    ha_sealed(
        &state,
        &ha::SyncSnapshot {
            node_id: state.ha.node_id(),
            collections,
            ledger,
            version: state.ha.version(),
            roster: state.ha.roster(),
            meta: Some(meta),
        },
    )
}

/// Updater-Zustand dieses Nodes für Hello, Snapshot und Diagnose.
pub(crate) fn own_updater(state: &AppState) -> ha::HelloUpdater {
    ha::HelloUpdater {
        present: state.update.updater_present(),
        rc: state.update.updater_supports_rc(),
        selfupdate: Some(state.update.updater_supports("selfupdate")),
        container: update::container_id(),
        unraid: update::on_unraid(),
        beat_ms: state.update.updater_beat_ms(),
    }
}

/// Laufzeitwerte dieses Nodes für Snapshot und Diagnose.
fn ha_node_meta(state: &AppState) -> ha::NodeMeta {
    let now = now_ms();
    ha::NodeMeta {
        now_ms: now,
        started_ms: now.saturating_sub(state.status.uptime_secs() * 1000),
        updater: Some(own_updater(state)),
        draining_until_ms: state.config.drain_until_ms(),
        health: Some(Box::new(node_health::collect(state))),
    }
}

/// A node telling us it has left the cluster — sent by a node that is leaving (its
/// own id) or by the node an admin removed one somewhere else (that node's id).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HaDepartRequest {
    node_id: String,
    /// When the removal was decided. Absent (or 0) falls back to now on receipt.
    #[serde(default)]
    at_ms: u64,
}

/// Peer departure: tombstone the named node in our roster and drop it as a peer, so
/// the mesh stops syncing with a node that has left instead of a stale live copy
/// resurrecting it. Key-authed like the other peer endpoints. The caller is
/// deliberately **not** learned here — it may be the departing node itself, which we
/// must not re-add.
async fn ha_depart(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<HaDepartRequest>,
) -> Response {
    if let Err(deny) = ha_peer_authorize(&state, &headers, "POST", "/api/ha/depart") {
        return deny.into_response();
    }
    let at_ms = if request.at_ms == 0 {
        now_ms()
    } else {
        request.at_ms
    };
    let _guard = ha_sync_guard();
    if request.node_id.trim() == state.ha.node_id() {
        state.ha.removed_by_peer(at_ms);
        if state.ha.detached() {
            ha_forget_designation(&state);
        }
    } else {
        state.ha.tombstone_node(&request.node_id, at_ms);
        ha_clear_removed_primary(&state);
    }
    StatusCode::NO_CONTENT.into_response()
}

/// Query parameters for the peer query-log pull.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HaQueriesParams {
    /// Return this node's own events with `at_ms >= since_ms` (inclusive).
    since_ms: Option<i64>,
    /// Cap the page; clamped to a sane maximum.
    limit: Option<usize>,
}

/// A page of a node's own query-log events, served to a peer. Carries the serving
/// node's id so the puller attributes and dedups the rows under that origin.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HaQueriesPage {
    node_id: String,
    events: Vec<QueryEvent>,
}

/// Peer query-log pull: this node's own (locally answered) events since a
/// watermark, oldest first, so a peer can union them into its explorer. Only own
/// rows are served, so a full mesh never re-forwards another node's events.
async fn ha_queries(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<HaQueriesParams>,
) -> Response {
    let caller = match ha_peer_authorize(&state, &headers, "GET", "/api/ha/queries") {
        Ok(caller) => caller,
        Err(deny) => return deny.into_response(),
    };
    ha_note_caller(&state, &caller);
    let since_ms = params.since_ms.unwrap_or(0);
    let limit = params
        .limit
        .unwrap_or(HA_QUERY_PULL_LIMIT)
        .clamp(1, HA_QUERY_PULL_LIMIT);
    let store = state.store.clone();
    let events =
        match tokio::task::spawn_blocking(move || store.queries_since_local(since_ms, limit)).await
        {
            Ok(Ok(events)) => events,
            Ok(Err(error)) => {
                warn!(%error, "peer query pull failed");
                Vec::new()
            }
            Err(error) => {
                warn!(%error, "peer query pull task panicked");
                Vec::new()
            }
        };
    ha_sealed(
        &state,
        &HaQueriesPage {
            node_id: state.ha.node_id(),
            events,
        },
    )
}

async fn ha_audit_snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let caller = match ha_peer_authorize(&state, &headers, "GET", "/api/ha/audit") {
        Ok(caller) => caller,
        Err(deny) => return deny.into_response(),
    };
    ha_note_caller(&state, &caller);
    let entries = state.audit.snapshot();
    ha_sealed(&state, &entries)
}

/// The HA status for the management UI (never includes the key).
/// This node's cluster role, derived from the synced `cluster.primary_node_id`
/// and the live roster. The single source of truth for both the status view and
/// the read-only follower gate, so the UI and the API agree on who may write.
pub(crate) struct ClusterRole {
    /// The designated primary's node id, or `None` when no primary is set.
    pub(crate) primary_node_id: Option<String>,
    /// `true` when this node may be written to: it is the primary, or no primary
    /// is designated at all. `false` only on a follower of the designated primary
    /// (the role follows the synced designation, not a liveness check).
    pub(crate) is_primary: bool,
    /// Where to manage the cluster — the primary's reachable URL, if known.
    pub(crate) primary_url: Option<String>,
}

/// Resolve [`ClusterRole`] from the cluster config and roster. An empty
/// `primary_node_id` means no primary is designated, so every node stays writable
/// (exactly as before this feature). When a primary is set, only the node whose id
/// matches it is writable; the rest are read-only followers that point at the
/// primary's URL.
pub(crate) fn cluster_role(state: &AppState) -> ClusterRole {
    let primary_id = state.config.primary_node_id().trim().to_owned();
    if primary_id.is_empty() {
        return ClusterRole {
            primary_node_id: None,
            is_primary: true,
            primary_url: None,
        };
    }
    let my_id = state.ha.node_id();
    // A node with HA off or without peers stands alone, and a primary that was
    // removed (tombstoned) cannot lock the rest; otherwise follow the designation.
    let primary_removed = state
        .ha
        .roster()
        .get(&primary_id)
        .is_some_and(|member| member.deleted);
    let is_primary = primary_id == my_id
        || !state.ha.enabled()
        || state.ha.peers().is_empty()
        || primary_removed;
    let primary_url = if primary_id == my_id {
        state.ha.status().self_url
    } else {
        // Find the primary in the roster by its stable node id.
        state.ha.peers().into_iter().find_map(|peer| {
            (peer.peer_node_id.as_deref() == Some(primary_id.as_str())).then_some(peer.url)
        })
    };
    ClusterRole {
        primary_node_id: Some(primary_id),
        is_primary,
        primary_url,
    }
}

async fn ha_status(State(state): State<AppState>) -> Json<ha::HaStatus> {
    let mut status = state.ha.status();
    let role = cluster_role(&state);
    status.primary_node_id = role.primary_node_id;
    status.is_primary = role.is_primary;
    status.primary_url = role.primary_url;

    let cfg = state.config.get();
    if let Some(vip_addr) = cfg.cluster.cluster_vip {
        let roster = state.ha.roster();
        let election = vip::elect(&roster, now_ms());
        let holder = roster
            .iter()
            .find(|(_, m)| m.vip_held_since_ms.is_some() && !m.deleted)
            .map(|(id, _)| id.clone());
        status.vip = Some(ha::VipInfo {
            address: vip_addr,
            holder,
            state: state.vip.state().as_str().to_owned(),
            eligible: election
                .eligible
                .iter()
                .map(|(id, prio, healthy)| ha::VipEligible {
                    node_id: id.clone(),
                    priority: *prio,
                    healthy: *healthy,
                })
                .collect(),
        });
    }

    Json(status)
}

/// `GET /api/ha/vip` — VIP-Status (Halter, State, eligible Nodes).
async fn ha_vip_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let cfg = state.config.get();
    let Some(vip_addr) = cfg.cluster.cluster_vip else {
        return Json(serde_json::json!({"enabled": false}));
    };
    let roster = state.ha.roster();
    let my_id = state.ha.node_id();
    let election = vip::elect(&roster, now_ms());
    let holder = roster
        .iter()
        .find(|(_, m)| m.vip_held_since_ms.is_some() && !m.deleted)
        .map(|(id, _)| id.clone());
    let own = roster.get(&my_id);
    Json(serde_json::json!({
        "enabled": true,
        "address": vip_addr.to_string(),
        "holder": holder,
        "state": state.vip.state().as_str(),
        "eligible": election.eligible.iter().map(|(id, prio, healthy)| {
            serde_json::json!({"nodeId": id, "priority": prio, "healthy": healthy})
        }).collect::<Vec<_>>(),
        "capNetAdmin": state.vip.has_cap_net_admin(),
        "dockerBridge": state.vip.is_docker_bridge(),
        "ownNodeId": my_id,
        "ownEnabled": own.is_some_and(|m| m.vip_enabled),
        "ownPriority": own.map(|m| m.vip_priority).unwrap_or(100),
    }))
}

/// `PUT /api/ha/vip` — VIP-Adresse setzen oder deaktivieren.
async fn ha_vip_set(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Result<StatusCode, (StatusCode, String)> {
    let address: Option<std::net::Ipv4Addr> = body
        .get("address")
        .and_then(|v| v.as_str())
        .and_then(|s| if s.is_empty() { None } else { s.parse().ok() });
    let iface: Option<String> = body
        .get("interface")
        .and_then(|v| v.as_str())
        .map(|s| s.to_owned())
        .filter(|s| !s.is_empty());

    let mut settings = state.config.get();
    settings.cluster.cluster_vip = address;
    settings.cluster.cluster_vip_interface = iface;
    state
        .config
        .set(settings)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /api/ha/vip/node` — eigene VIP-Teilnahme + Priority setzen.
async fn ha_vip_node_set(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Result<StatusCode, (StatusCode, String)> {
    let enabled = body.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
    let priority = body
        .get("priority")
        .and_then(|v| v.as_u64())
        .unwrap_or(100) as u8;
    state.ha.set_own_vip_config(enabled, priority);
    Ok(StatusCode::NO_CONTENT)
}

/// The filename of the safety backup written to a node's own data dir before an
/// HA-triggered update (the local one-click flow lets the admin choose the path;
/// a remote trigger has no one to ask, so it uses this fixed name).
const HA_UPDATE_BACKUP_FILE: &str = "justdns-pre-update-backup.json";

/// A node's own identity fields — the per-node settings that deliberately never
/// sync (each node needs its own name, DoT/DoH hostname, certificate selection and
/// module server address). This is the unit the primary reads and sets to manage a
/// node remotely. A PUT replaces all of them, so there is no "leave unchanged"
/// ambiguity; a certificate id is empty when none is selected.
#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct NodeConfig {
    instance_name: String,
    hostname: String,
    dot_cert_id: String,
    doh_cert_id: String,
    #[serde(alias = "blockPageIpv4")]
    server_ipv4: String,
    #[serde(alias = "blockPageIpv6")]
    server_ipv6: String,
}

/// Read this node's identity fields from its live settings.
fn read_node_config(state: &AppState) -> NodeConfig {
    let settings = state.config.get();
    NodeConfig {
        instance_name: settings.instance_name,
        hostname: settings.encrypted_dns.hostname,
        dot_cert_id: settings.encrypted_dns.dot_cert_id.unwrap_or_default(),
        doh_cert_id: settings.encrypted_dns.doh_cert_id.unwrap_or_default(),
        server_ipv4: settings.portal.server_ipv4,
        server_ipv6: settings.portal.server_ipv6,
    }
}

/// Apply identity fields to this node's live settings, leaving everything else
/// untouched. A blank instance name is ignored (a node always keeps a name); empty
/// certificate ids clear the selection. The fields are validated first — a bad IP or
/// an unknown certificate id is rejected with 400, so a typo on the primary can never
/// push this node into an unservable DoT/DoH or module web configuration.
fn apply_node_config(state: &AppState, config: &NodeConfig) -> Result<(), (StatusCode, String)> {
    let bad = |message: String| (StatusCode::BAD_REQUEST, message);
    let non_empty = |value: &str| {
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    };

    // Module server addresses must parse as the matching IP version when set.
    let parse_ip = |value: &str, field: &str, want_v4: bool| -> Result<(), (StatusCode, String)> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        match trimmed.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(_)) if want_v4 => Ok(()),
            Ok(std::net::IpAddr::V6(_)) if !want_v4 => Ok(()),
            _ => Err(bad(format!("{field} is not a valid IP address"))),
        }
    };
    // In a cluster, IP fields are read-only (changing them requires leaving first).
    let in_cluster = !state.ha.peers().is_empty();
    let (effective_ipv4, effective_ipv6) = if in_cluster {
        let current = state.config.get();
        (current.portal.server_ipv4, current.portal.server_ipv6)
    } else {
        parse_ip(&config.server_ipv4, "server IPv4 address", true)?;
        parse_ip(&config.server_ipv6, "server IPv6 address", false)?;
        (
            config.server_ipv4.trim().to_owned(),
            config.server_ipv6.trim().to_owned(),
        )
    };

    // Certificate selections must name a certificate that exists in the store.
    let dot_cert_id = non_empty(&config.dot_cert_id);
    let doh_cert_id = non_empty(&config.doh_cert_id);
    if dot_cert_id.is_some() || doh_cert_id.is_some() {
        let store = state.certs.clone().ok_or_else(|| {
            bad("this node has no certificate store, so it cannot select a certificate".to_owned())
        })?;
        for (selected, field) in [(&dot_cert_id, "DoT"), (&doh_cert_id, "DoH")] {
            if let Some(id) = selected {
                if !store.exists(id) {
                    return Err(bad(format!(
                        "{field} certificate id is unknown on this node"
                    )));
                }
            }
        }
    }

    let mut settings = state.config.get();
    if let Some(name) = non_empty(&config.instance_name) {
        settings.instance_name = name;
    }
    settings.encrypted_dns.hostname = config.hostname.trim().to_owned();
    settings.encrypted_dns.dot_cert_id = dot_cert_id;
    settings.encrypted_dns.doh_cert_id = doh_cert_id;
    settings.portal.server_ipv4 = effective_ipv4;
    settings.portal.server_ipv6 = effective_ipv6;
    state
        .config
        .set(settings)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))
}

/// Resolve a peer's base URL from the roster by its stable node id. `None` when no
/// peer with that id is known (so the caller answers 404 rather than guessing).
fn ha_peer_url(state: &AppState, node_id: &str) -> Option<String> {
    state
        .ha
        .peers()
        .into_iter()
        .find_map(|peer| (peer.peer_node_id.as_deref() == Some(node_id)).then_some(peer.url))
}

/// Whether `node_id` names a node this cluster actually knows (this node or a
/// roster peer). Used to refuse designating a primary that does not exist, which
/// would otherwise turn *every* node into a read-only follower with no writable
/// primary — a cluster-wide lockout.
fn ha_known_node(state: &AppState, node_id: &str) -> bool {
    node_id == state.ha.node_id() || ha_peer_url(state, node_id).is_some()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetPrimaryRequest {
    /// The node id to make the primary. Empty clears the designation (every node
    /// writable again).
    #[serde(default)]
    node_id: String,
}

/// Admin: designate the primary (managing) node — the one place config is edited —
/// or take over as primary when the old one is gone. Empty clears it (every node
/// writable again). Refuses an unknown node id so the cluster can never be locked
/// into a primary that does not exist. Under `/api/ha`, so it stays reachable even
/// on a read-only follower (that is how a follower takes over a dead primary).
async fn ha_set_primary(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<SetPrimaryRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let node_id = request.node_id.trim().to_owned();
    if !node_id.is_empty() && !ha_known_node(&state, &node_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            "that node is not part of this cluster".to_owned(),
        ));
    }
    let mut settings = state.config.get();
    settings.cluster.primary_node_id = node_id.clone();
    // Bump the designation timestamp on every explicit change (set and clear). This
    // is the one place it moves; an ordinary settings save never touches it. The sync
    // ranks the designation by this value, not the ledger's last-writer-wins stamp, so
    // a node that has not yet learned the chosen primary cannot move or clear it just
    // by saving some other setting with a newer stamp (see `effective_primary`, which
    // then makes the chosen primary authoritative for all config in `merge_config`).
    settings.cluster.primary_set_at_ms = now_ms() as i64;
    state
        .config
        .set(settings)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    record(
        &state,
        AuditEntry::success(&identity.username, "ha.primary").target(&node_id),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Admin (on the primary): read a node's identity fields so the UI can prefill its
/// node card — the local node directly, or a peer over the key-authed channel.
async fn ha_node_config_fetch(
    State(state): State<AppState>,
    Path(node_id): Path<String>,
) -> Result<Json<NodeConfig>, (StatusCode, String)> {
    if node_id == state.ha.node_id() {
        return Ok(Json(read_node_config(&state)));
    }
    let url = ha_peer_url(&state, &node_id).ok_or((
        StatusCode::NOT_FOUND,
        "no such node in the roster".to_owned(),
    ))?;
    let value = state
        .ha
        .get_sealed_json(&url, "api/ha/node-config")
        .map_err(|error| (StatusCode::BAD_GATEWAY, error))?;
    let config: NodeConfig = serde_json::from_value(value)
        .map_err(|error| (StatusCode::BAD_GATEWAY, error.to_string()))?;
    Ok(Json(config))
}

/// Admin (on the primary): set a node's identity fields — applied locally, or
/// pushed to a peer over the key-authed channel.
async fn ha_node_config_put(
    State(state): State<AppState>,
    identity: Identity,
    Path(node_id): Path<String>,
    Json(config): Json<NodeConfig>,
) -> Result<StatusCode, (StatusCode, String)> {
    if !cluster_role(&state).is_primary {
        return Err((
            StatusCode::FORBIDDEN,
            "only the primary node manages other nodes' configuration".to_owned(),
        ));
    }
    if node_id == state.ha.node_id() {
        apply_node_config(&state, &config)?;
    } else {
        let url = ha_peer_url(&state, &node_id).ok_or((
            StatusCode::NOT_FOUND,
            "no such node in the roster".to_owned(),
        ))?;
        let value = serde_json::to_value(&config)
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
        state
            .ha
            .post_sealed_json(&url, "api/ha/node-config", &value)
            .map_err(|error| (StatusCode::BAD_GATEWAY, error))?;
    }
    record(
        &state,
        AuditEntry::success(&identity.username, "ha.node.config").target(&node_id),
    );
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeUpdateRequest {
    /// Optional backup password for the target node's pre-update backup.
    #[serde(default)]
    password: String,
    /// The version every node in a cluster-wide update must move to, pinned by the
    /// primary so a release appearing mid-run cannot split the cluster. Absent for a
    /// plain single-node update, which then takes the node's own latest release.
    #[serde(default)]
    target_version: Option<String>,
}

/// Admin (on the primary): trigger a one-click update on a node — the local node
/// directly, or a peer over the key-authed channel. The backup is written to the
/// target node's own data dir under a fixed name.
async fn ha_node_update(
    State(state): State<AppState>,
    identity: Identity,
    Path(node_id): Path<String>,
    Json(request): Json<NodeUpdateRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    if !cluster_role(&state).is_primary {
        return Err((
            StatusCode::FORBIDDEN,
            "only the primary node triggers updates on other nodes".to_owned(),
        ));
    }
    if node_id == state.ha.node_id() {
        let backup_path = state.update.data_dir().join(HA_UPDATE_BACKUP_FILE);
        let target = perform_update(
            &state,
            &backup_path,
            &request.password,
            &identity.username,
            request.target_version.as_deref(),
        )?;
        record(
            &state,
            AuditEntry::success(&identity.username, "update.start").target(&target),
        );
    } else {
        let url = ha_peer_url(&state, &node_id).ok_or((
            StatusCode::NOT_FOUND,
            "no such node in the roster".to_owned(),
        ))?;
        state
            .ha
            .post_sealed_json(
                &url,
                "api/ha/update",
                &serde_json::json!({ "password": request.password }),
            )
            .map_err(|error| (StatusCode::BAD_GATEWAY, error))?;
        record(
            &state,
            AuditEntry::success(&identity.username, "ha.node.update").target(&node_id),
        );
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Key-authed peer side: return this node's identity fields, sealed under the
/// shared key, so the managing node can display them. (`GET /api/ha/node-config`.)
async fn ha_node_config_local(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(deny) = ha_peer_authorize(&state, &headers, "GET", "/api/ha/node-config") {
        return deny.into_response();
    }
    ha_sealed(&state, &read_node_config(&state))
}

/// Key-authed peer side: apply identity fields pushed by the managing node to this
/// node. The body is sealed under the shared key. (`POST /api/ha/node-config`.)
async fn ha_node_config_apply(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let caller = match ha_peer_authorize(&state, &headers, "POST", "/api/ha/node-config") {
        Ok(caller) => caller,
        Err(deny) => return deny.into_response(),
    };
    if let Err((code, msg)) = require_caller_is_primary(&state, &caller) {
        return (code, msg).into_response();
    }
    let Some(plaintext) = state.ha.open_from_peer(&body) else {
        return (
            StatusCode::BAD_REQUEST,
            "payload did not authenticate".to_owned(),
        )
            .into_response();
    };
    let config: NodeConfig = match serde_json::from_slice(&plaintext) {
        Ok(config) => config,
        Err(error) => return (StatusCode::BAD_REQUEST, error.to_string()).into_response(),
    };
    if let Err((status, message)) = apply_node_config(&state, &config) {
        return (status, message).into_response();
    }
    record(
        &state,
        AuditEntry::success(format!("ha:{}", caller.node_id), "ha.node.config"),
    );
    StatusCode::NO_CONTENT.into_response()
}

/// Key-authed peer side: trigger a one-click update on this node, asked by the
/// managing node. The sealed body carries the backup password; the safety backup
/// is written to this node's own data dir. (`POST /api/ha/update`.)
async fn ha_remote_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let caller = match ha_peer_authorize(&state, &headers, "POST", "/api/ha/update") {
        Ok(caller) => caller,
        Err(deny) => return deny.into_response(),
    };
    if let Err((code, msg)) = require_caller_is_primary(&state, &caller) {
        return (code, msg).into_response();
    }
    let Some(plaintext) = state.ha.open_from_peer(&body) else {
        return (
            StatusCode::BAD_REQUEST,
            "payload did not authenticate".to_owned(),
        )
            .into_response();
    };
    let request: NodeUpdateRequest = match serde_json::from_slice(&plaintext) {
        Ok(request) => request,
        Err(error) => return (StatusCode::BAD_REQUEST, error.to_string()).into_response(),
    };
    let backup_path = state.update.data_dir().join(HA_UPDATE_BACKUP_FILE);
    let requested_by = format!("ha:{}", caller.node_id);
    // The safety backup's Argon2id seal belongs on the blocking pool, like the
    // local one-click update.
    let for_task = state.clone();
    let password = request.password.clone();
    let target_version = request.target_version.clone();
    let requested_by_for_task = requested_by.clone();
    let outcome = blocking(move || {
        perform_update(
            &for_task,
            &backup_path,
            &password,
            &requested_by_for_task,
            target_version.as_deref(),
        )
    })
    .await
    .unwrap_or_else(Err);
    match outcome {
        Ok(target) => {
            record(
                &state,
                AuditEntry::success(&requested_by, "update.start").target(&target),
            );
            StatusCode::NO_CONTENT.into_response()
        }
        Err((code, message)) => (code, message).into_response(),
    }
}

#[derive(Deserialize)]
struct UpdateCheckQuery {
    #[serde(default)]
    target: String,
    #[serde(default)]
    token: String,
}

/// Stand der Vorabprüfung einer Node, für den Abruf durch die Hauptnode.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "state")]
enum NodeCheck {
    /// Angefordert, Sidecar noch nicht fertig.
    Pending,
    /// Kein Updater auf der Node.
    NoUpdater,
    /// Sidecar oder Node kennt die Prüfung noch nicht: wie bisher weiter.
    Unsupported,
    /// Ergebnis liegt vor.
    Done { report: update::UpdateCheckReport },
}

/// Token: nur harmlose Zeichen, kurz.
fn check_token_ok(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 64
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
}

/// Vorabprüfung auf dieser Node anfordern bzw. ihr Ergebnis lesen.
fn local_update_check(state: &AppState, target: &str, token: &str) -> NodeCheck {
    if !state.update.updater_present() {
        return NodeCheck::NoUpdater;
    }
    if !state.update.updater_supports("check") {
        return NodeCheck::Unsupported;
    }
    if let Some(report) = state.update.check_report() {
        if report.token == token {
            return NodeCheck::Done { report };
        }
    }
    if let Err(error) = state.update.request_check(target, token) {
        tracing::warn!(%error, "could not queue the pre-update check");
    }
    NodeCheck::Pending
}

/// Key-authed peer side: Vorabprüfung für ein Cluster-Update anstoßen und den
/// Stand liefern; die Hauptnode fragt wiederholt mit demselben Token.
/// (`GET /api/ha/update-check?target=…&token=…`.)
async fn ha_update_check(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<UpdateCheckQuery>,
) -> Response {
    if let Err(deny) = ha_peer_authorize(&state, &headers, "GET", "/api/ha/update-check") {
        return deny.into_response();
    }
    if !update::is_valid_release(&query.target) || !check_token_ok(&query.token) {
        return (StatusCode::BAD_REQUEST, "bad target or token".to_owned()).into_response();
    }
    // Nur kleine Dateien unter <data>/update, wie progress().
    let check = local_update_check(&state, &query.target, &query.token);
    ha_sealed(&state, &check)
}

// --- Cluster-wide rolling update, driven from the primary node ---------------

/// How long to wait for one follower to come back up on the target version before
/// giving up and aborting the run — so a stuck node never leaves the cluster
/// half-updated with the primary's own update still to come.
const CLUSTER_UPDATE_NODE_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How often to re-check a restarting follower's running version.
const CLUSTER_UPDATE_POLL: Duration = Duration::from_secs(5);
/// Node meldet sich schon mit neuer Version, ist unter ihrer Adresse aber nicht
/// erreichbar: so lange noch auf die Adresse warten, dann trotzdem weiter.
const CLUSTER_UPDATE_MOVED_GRACE_MS: u64 = 60_000;
/// Peer-Kontakt gilt so lange als aktuell (deckt lange Sync-Intervalle ab).
const CLUSTER_UPDATE_SEEN_FRESH_MS: u64 = 5 * 60_000;
/// Höchstdauer der Vorabprüfung auf allen Nodes.
const CLUSTER_PRECHECK_TIMEOUT: Duration = Duration::from_secs(150);
/// Abfrageabstand während der Vorabprüfung.
const CLUSTER_PRECHECK_POLL: Duration = Duration::from_secs(3);
/// Abbruchtext nach Ablauf der Wartezeit.
const CLUSTER_UPDATE_TIMEOUT_MESSAGE: &str = "the node did not come back on the new version within 15 minutes; check the updater log on that node (docker logs justdns-updater), with macvlan give the container a fixed ipv4_address";

/// Letzter authentifizierter Kontakt eines Peers zu dieser Node.
#[derive(Clone, Debug)]
struct PeerSeen {
    at_ms: u64,
    /// Erster Kontakt mit dieser Version.
    since_ms: u64,
    version: String,
    ip: Option<IpAddr>,
}

/// Peer-Kontakt merken: Version aus dem User-Agent (`justdns/vX`), Absender-IP.
fn note_peer_seen(state: &AppState, node_id: &str, headers: &HeaderMap, ip: Option<IpAddr>) {
    if node_id.is_empty() {
        return;
    }
    let version = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .and_then(|agent| agent.strip_prefix("justdns/"))
        .map(|version| version.chars().take(32).collect::<String>())
        .unwrap_or_default();
    let now = now_ms();
    let mut seen = state
        .peer_seen
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // Grenze: ältesten Eintrag verdrängen.
    if seen.len() >= 64 && !seen.contains_key(node_id) {
        if let Some(oldest) = seen
            .iter()
            .min_by_key(|(_, entry)| entry.at_ms)
            .map(|(id, _)| id.clone())
        {
            seen.remove(&oldest);
        }
    }
    let since_ms = match seen.get(node_id) {
        Some(previous) if previous.version == version => previous.since_ms,
        _ => now,
    };
    seen.insert(
        node_id.to_owned(),
        PeerSeen {
            at_ms: now,
            since_ms,
            version,
            ip,
        },
    );
}

fn peer_seen(state: &AppState, node_id: &str) -> Option<PeerSeen> {
    state
        .peer_seen
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(node_id)
        .cloned()
}

/// Overall phase of a cluster-wide update.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum ClusterUpdatePhase {
    /// No cluster update has run (or the state was reset by a restart).
    #[default]
    Idle,
    /// Working through the followers, one at a time.
    Running,
    /// All followers are done; the primary is now updating itself last.
    UpdatingPrimary,
    /// Every node was updated (best-effort final state before the primary restarts).
    Done,
    /// A node failed or timed out; the run stopped with the primary left untouched.
    Aborted,
}

/// Per-node phase within a cluster update.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum NodeUpdatePhase {
    /// Waiting its turn.
    Pending,
    /// Vorabprüfung läuft.
    Checking,
    /// The update has been triggered on it.
    Updating,
    /// Triggered; waiting for it to come back on the new version.
    Restarting,
    /// Back up and confirmed on the target version.
    Healthy,
    /// Already on the target version, so nothing was done.
    Skipped,
    /// Failed or timed out — the run aborted here.
    Failed,
}

/// One node's row in the cluster-update progress, for the UI.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClusterUpdateNode {
    node_id: String,
    /// A human label for the UI: the node's URL (its stable, visible address).
    label: String,
    is_primary: bool,
    phase: NodeUpdatePhase,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    /// Known cause for the UI: `noUpdater`, `updaterNoRc`, `updateFailed`,
    /// `timeout`, `addressChanged` or `precheck`.
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'static str>,
    /// Bis wann auf die Rückkehr der Node gewartet wird.
    #[serde(skip_serializing_if = "Option::is_none")]
    wait_until_ms: Option<u64>,
    /// Absender, von dem sich die Node nach dem Update meldet (`addressChanged`).
    #[serde(skip_serializing_if = "Option::is_none")]
    seen_from: Option<String>,
}

/// Live progress of a cluster-wide rolling update. Held behind a mutex in
/// `AppState`; the orchestrator thread writes it, the status endpoint reads it.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClusterUpdate {
    phase: ClusterUpdatePhase,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    started_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    nodes: Vec<ClusterUpdateNode>,
    /// Serverzeit der Antwort, für die Restzeit in der UI.
    #[serde(skip_serializing_if = "Option::is_none")]
    now_ms: Option<u64>,
}

impl ClusterUpdate {
    fn is_active(&self) -> bool {
        matches!(
            self.phase,
            ClusterUpdatePhase::Running | ClusterUpdatePhase::UpdatingPrimary
        )
    }
}

/// What to do with one follower at the start of a cluster update, decided from its
/// current running version. A pure function, so the planning is unit-testable
/// without real nodes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NodeUpdatePlan {
    /// Already on the target — leave it be.
    Skip,
    /// Reachable and behind — update it.
    Update,
    /// Not answering right now — refuse to start a run we cannot finish.
    Unreachable,
}

fn plan_follower(current: Option<&str>, target: &str) -> NodeUpdatePlan {
    match current {
        None => NodeUpdatePlan::Unreachable,
        // Only update a node that is genuinely *behind* the target. A node already on
        // the target — or ahead of it — is skipped, so a cluster update can never
        // downgrade a node that happens to run a newer build. The comparison must
        // know pre-releases: a node on vX.Y.Z-rcN would otherwise read as
        // unparseable and be "updated" to an older target. If a version does not
        // parse at all, fall back to an exact string match.
        Some(version) => match update::release_at_least(version, target) {
            Some(true) => NodeUpdatePlan::Skip,
            Some(false) => NodeUpdatePlan::Update,
            None if version == target => NodeUpdatePlan::Skip,
            None => NodeUpdatePlan::Update,
        },
    }
}

/// Why a node cannot auto-update to `target`, from its hello.
fn updater_blocker(updater: Option<ha::HelloUpdater>, target: &str) -> Option<&'static str> {
    let updater = updater?;
    if !updater.present {
        Some("noUpdater")
    } else if update::is_prerelease(target) && !updater.rc {
        Some("updaterNoRc")
    } else {
        None
    }
}

fn updater_blocker_message(hint: &str) -> &'static str {
    match hint {
        "noUpdater" => "the updater sidecar is not running on this node; nothing was updated",
        _ => {
            "this node's updater sidecar is too old for pre-release (-rc) versions; nothing was updated"
        }
    }
}

/// Known cause from a follower's refusal text (nodes without updater state in hello).
fn updater_hint_from_error(error: &str) -> Option<&'static str> {
    if error.contains("updater sidecar is not running") {
        Some("noUpdater")
    } else if error.contains("too old for pre-release") {
        Some("updaterNoRc")
    } else if error.contains("is not a tested path") {
        Some("needsStep")
    } else if error.contains("which is newer than") {
        Some("alreadyNewer")
    } else {
        None
    }
}

/// A follower to work through. Its plan (skip / update / unreachable) is decided in
/// the worker thread from a live version check, so the request handler does no
/// blocking network I/O.
struct FollowerWork {
    node_id: String,
    url: String,
}

/// Lock the cluster-update state, recovering from a poisoned mutex rather than
/// propagating the panic — a poisoned lock must never wedge every future run.
fn lock_cluster(state: &AppState) -> std::sync::MutexGuard<'_, ClusterUpdate> {
    state
        .cluster_update
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClusterUpdateStart {
    #[serde(default)]
    password: String,
}

/// Admin, **primary only**: update the whole cluster in a rolling fashion — every
/// follower one at a time, each confirmed back on the new version before the next,
/// then the primary updates itself last. If any follower fails or does not return in
/// time, the run aborts and the primary is left untouched, so at least the primary
/// keeps serving. Spawns a background worker and returns at once; progress is polled
/// from `GET /api/ha/cluster-update`.
async fn cluster_update_start(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<ClusterUpdateStart>,
) -> Result<(StatusCode, Json<ClusterUpdate>), (StatusCode, String)> {
    if !cluster_role(&state).is_primary {
        return Err((
            StatusCode::FORBIDDEN,
            "only the primary node can update the whole cluster".to_owned(),
        ));
    }
    if !state.update.updater_present() {
        return Err((
            StatusCode::CONFLICT,
            "the updater sidecar is not running on this node".to_owned(),
        ));
    }
    let check = state.update.snapshot();
    let target = match check
        .update_available
        .then(|| check.latest.clone())
        .flatten()
    {
        Some(target) => target,
        None => {
            return Err((
                StatusCode::CONFLICT,
                "no newer release is available".to_owned(),
            ));
        }
    };
    // Der Cluster geht in denselben geprüften Stufen wie ein einzelner Node, nur
    // gemeinsam: liegt ein Node unter dem Stand, von dem aus der direkte Sprung
    // geprüft ist, wird das Ziel für alle auf die niedrigste nötige Stufe gesenkt.
    // Ein Node, der dort schon steht, wird im Lauf übersprungen — ein Cluster mit
    // weit auseinanderliegenden Nodes braucht deshalb mehrere Läufe. Grundlage ist
    // der zuletzt gemeldete Stand der Peers; der Lauf selbst rechnet mit dem live
    // gelesenen Stand nach, bevor er einen Node anfasst.
    let versions: Vec<String> = std::iter::once(state.update.current_version().to_owned())
        .chain(
            state
                .ha
                .peers()
                .into_iter()
                .filter_map(|peer| peer.peer_version),
        )
        .collect();
    let staged = update::cluster_target(versions.iter().map(String::as_str), &target);
    let stepwise = staged != target;
    let target = staged;

    // Erst nach der Senkung prüfen: die Stufen sind Stable-Tags, für die auch ein
    // älterer Sidecar reicht. Vorher hätte das neueste Vorabrelease den Lauf
    // abgelehnt, obwohl das tatsächliche Ziel stabil ist.
    if update::is_prerelease(&target) && !state.update.updater_supports_rc() {
        return Err((
            StatusCode::CONFLICT,
            "this node's updater sidecar is too old for pre-release (-rc) versions".to_owned(),
        ));
    }

    // Build the node list (followers, then the primary last) from the roster. This is
    // a plain state read — the live per-node version check that decides skip / update /
    // unreachable happens in the worker thread, so the handler does no blocking I/O.
    let self_id = state.ha.node_id();
    let mut followers: Vec<FollowerWork> = Vec::new();
    let mut nodes: Vec<ClusterUpdateNode> = Vec::new();
    for peer in state.ha.peers() {
        let Some(node_id) = peer.peer_node_id.clone() else {
            continue;
        };
        if node_id == self_id {
            continue;
        }
        nodes.push(ClusterUpdateNode {
            node_id: node_id.clone(),
            label: peer.url.clone(),
            is_primary: false,
            phase: NodeUpdatePhase::Pending,
            error: None,
            hint: None,
            wait_until_ms: None,
            seen_from: None,
        });
        followers.push(FollowerWork {
            node_id,
            url: peer.url,
        });
    }
    // The primary itself, updated last.
    let primary_label = cluster_role(&state)
        .primary_url
        .unwrap_or_else(|| "this node".to_owned());
    nodes.push(ClusterUpdateNode {
        node_id: self_id.clone(),
        label: primary_label,
        is_primary: true,
        phase: NodeUpdatePhase::Pending,
        error: None,
        hint: None,
        wait_until_ms: None,
        seen_from: None,
    });

    let initial = ClusterUpdate {
        phase: ClusterUpdatePhase::Running,
        target: Some(target.clone()),
        started_at_ms: Some(now_ms()),
        message: stepwise.then(|| {
            format!(
                "a node in this cluster is too old for the jump straight to the \
                 newest release; the cluster goes to the tested step {target} first"
            )
        }),
        nodes,
        now_ms: Some(now_ms()),
    };

    // Reserve the run atomically: check "not already running" and mark it Running under
    // the *same* lock, so two concurrent starts cannot both get past this point.
    {
        let mut cluster = lock_cluster(&state);
        if cluster.is_active() {
            return Err((
                StatusCode::CONFLICT,
                "a cluster update is already running".to_owned(),
            ));
        }
        *cluster = initial.clone();
    }
    record(
        &state,
        AuditEntry::success(&identity.username, "ha.cluster.update").target(&target),
    );

    // The HA and health calls are blocking (ureq), so the orchestrator runs on its own
    // thread, like the sync loop and the update checker — never on the async runtime. A
    // panic in the worker is caught so a stuck `Running` phase can never wedge future
    // runs.
    let worker_state = state.clone();
    let password = body.password.clone();
    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_cluster_update(&worker_state, &password, &target, &followers);
        }));
        if outcome.is_err() {
            let mut cluster = lock_cluster(&worker_state);
            cluster.phase = ClusterUpdatePhase::Aborted;
            cluster.message = Some("the cluster update stopped unexpectedly".to_owned());
        }
    });

    Ok((StatusCode::ACCEPTED, Json(initial)))
}

/// The current cluster-update progress, for the UI to poll. Admin-only.
async fn cluster_update_status(State(state): State<AppState>) -> Json<ClusterUpdate> {
    let mut status = lock_cluster(&state).clone();
    status.now_ms = Some(now_ms());
    Json(status)
}

/// Set one node's phase (and optional error) in the live progress.
fn set_cluster_node_phase(
    state: &AppState,
    node_id: &str,
    phase: NodeUpdatePhase,
    error: Option<&str>,
) {
    let mut cluster = lock_cluster(state);
    if let Some(node) = cluster
        .nodes
        .iter_mut()
        .find(|node| node.node_id == node_id)
    {
        node.phase = phase;
        node.error = error.map(ToOwned::to_owned);
    }
}

/// Wartefrist einer Node für die UI.
fn set_cluster_node_wait(state: &AppState, node_id: &str, wait_until_ms: u64) {
    let mut cluster = lock_cluster(state);
    if let Some(node) = cluster
        .nodes
        .iter_mut()
        .find(|node| node.node_id == node_id)
    {
        node.wait_until_ms = Some(wait_until_ms);
    }
}

/// Node ist aktualisiert, meldet sich aber von woanders als ihrer Cluster-Adresse.
fn mark_cluster_node_moved(state: &AppState, node_id: &str, from: Option<&str>) {
    {
        let mut cluster = lock_cluster(state);
        if let Some(node) = cluster
            .nodes
            .iter_mut()
            .find(|node| node.node_id == node_id)
        {
            node.phase = NodeUpdatePhase::Healthy;
            node.error = None;
            node.hint = Some("addressChanged");
            node.seen_from = from.map(ToOwned::to_owned);
        }
    }
    let detail = format!(
        "updated, but not reachable at its cluster address; it answers from {}",
        from.unwrap_or("another address")
    );
    justdns_journal::warn(justdns_journal::Area::Ha, "cluster-update")
        .detail(&detail)
        .record();
    record(
        state,
        AuditEntry::success("ha:cluster", "ha.cluster.update")
            .target(node_id)
            .detail(&detail),
    );
}

/// Ergebnis einer Abfrage, während eine Node nach dem Update neu startet.
#[derive(Debug, PartialEq, Eq)]
enum FollowerWait {
    /// Noch nicht zurück.
    Wait,
    /// Unter ihrer Adresse mit der neuen Version zurück.
    Back,
    /// Meldet sich mit neuer Version, aber nicht unter ihrer Adresse (Absender).
    Moved(Option<String>),
    /// Updater meldet Fehlschlag oder Rollback (Grund).
    Failed(String),
}

/// IP aus einer Node-Adresse, wenn der Host eine IP ist.
fn url_ip(url: &str) -> Option<IpAddr> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split('/').next().unwrap_or(rest);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if let Some(v6) = host.strip_prefix('[') {
        return v6.split(']').next()?.parse().ok();
    }
    host.rsplit_once(':')
        .map_or(host, |(host, _)| host)
        .parse()
        .ok()
}

/// Reine Entscheidung im Warteschritt, testbar ohne echte Nodes.
fn judge_follower_wait(
    hello: Option<&ha::Hello>,
    seen: Option<&PeerSeen>,
    cluster_ip: Option<IpAddr>,
    target: &str,
    baseline_at: Option<u64>,
    triggered_ms: u64,
    now: u64,
) -> FollowerWait {
    if let Some(hello) = hello {
        if hello.version == target {
            return FollowerWait::Back;
        }
        if let Some(update) = &hello.update {
            let fresh = update.updated_at_ms.is_some() && update.updated_at_ms != baseline_at;
            let failed = matches!(update.phase.as_str(), "failed" | "rolled_back");
            // Leere Zielversion: Updater hat den Auftrag verworfen.
            let ours = matches!(update.target_version.as_deref(), None | Some(""))
                || update.target_version.as_deref() == Some(target);
            if fresh && failed && ours {
                let reason = update
                    .message
                    .clone()
                    .filter(|message| !message.trim().is_empty())
                    .unwrap_or_else(|| update.phase.clone());
                return FollowerWait::Failed(reason);
            }
        }
        return FollowerWait::Wait;
    }
    if let Some(seen) = seen {
        let on_target = seen.version == target && seen.since_ms >= triggered_ms;
        let recent = now.saturating_sub(seen.at_ms) <= CLUSTER_UPDATE_SEEN_FRESH_MS;
        let settled = now.saturating_sub(seen.since_ms) >= CLUSTER_UPDATE_MOVED_GRACE_MS;
        // Gleiche IP: Port/Firewall-Problem, keine neue Adresse.
        let moved = match (seen.ip, cluster_ip) {
            (Some(from), Some(cluster)) => from != cluster,
            _ => true,
        };
        if on_target && recent && settled && moved {
            return FollowerWait::Moved(seen.ip.map(|ip| ip.to_string()));
        }
    }
    FollowerWait::Wait
}

/// Mark a node as failed and stop the whole run (the primary is left untouched).
fn abort_cluster_update(state: &AppState, node_id: &str, message: &str) {
    abort_cluster_update_with(state, node_id, message, None);
}

/// Like [`abort_cluster_update`], with a known cause for the UI.
fn abort_cluster_update_with(
    state: &AppState,
    node_id: &str,
    message: &str,
    hint: Option<&'static str>,
) {
    {
        let mut cluster = lock_cluster(state);
        if let Some(node) = cluster
            .nodes
            .iter_mut()
            .find(|node| node.node_id == node_id)
        {
            node.phase = NodeUpdatePhase::Failed;
            node.error = Some(message.to_owned());
            node.hint = hint;
        }
        cluster.phase = ClusterUpdatePhase::Aborted;
        cluster.message = Some(message.to_owned());
    }
    record(
        state,
        AuditEntry::failure("ha:cluster", "ha.cluster.update")
            .target(node_id)
            .detail(message),
    );
}

/// Grund, warum ein Prüfergebnis das Update blockiert.
fn precheck_blocker(check: &NodeCheck) -> Option<String> {
    match check {
        NodeCheck::Done { report } if !report.ok => Some(if report.problems.is_empty() {
            "the updater reported a problem".to_owned()
        } else {
            report.problems.join("; ")
        }),
        NodeCheck::NoUpdater => Some("the updater sidecar is not running on this node".to_owned()),
        _ => None,
    }
}

/// Vorabprüfung auf allen Nodes (`None` als Adresse = diese Node). Blockiert eine,
/// wird der Lauf mit Grund je Node abgebrochen. Ältere Nodes/Sidecars ohne
/// Prüfung laufen wie bisher weiter.
fn run_cluster_precheck(
    state: &AppState,
    target: &str,
    nodes: &[(String, Option<String>)],
) -> bool {
    let token = format!("cu{}", now_ms());
    for (node_id, _) in nodes {
        set_cluster_node_phase(state, node_id, NodeUpdatePhase::Checking, None);
    }
    let mut results: HashMap<String, NodeCheck> = HashMap::new();
    let mut last_error: HashMap<String, String> = HashMap::new();
    let deadline = Instant::now() + CLUSTER_PRECHECK_TIMEOUT;
    loop {
        for (node_id, url) in nodes {
            if results.contains_key(node_id) {
                continue;
            }
            let check = match url {
                None => local_update_check(state, target, &token),
                Some(url) => {
                    let path = format!("api/ha/update-check?target={target}&token={token}");
                    match state.ha.get_sealed_status(url, &path) {
                        ha::PeerGet::Ok(value) => {
                            last_error.remove(node_id);
                            serde_json::from_value::<NodeCheck>(value).unwrap_or_else(|error| {
                                // Neuere Node mit unbekannter Antwort: ohne Prüfung weiter.
                                justdns_journal::warn(justdns_journal::Area::Ha, "cluster-update")
                                    .detail(format!(
                                        "{node_id}: unknown check answer, skipped ({error})"
                                    ))
                                    .record();
                                NodeCheck::Unsupported
                            })
                        }
                        // 2xx, nicht entsiegelbar: ältere Node liefert die UI-Seite.
                        ha::PeerGet::Unsealed => NodeCheck::Unsupported,
                        ha::PeerGet::Status(code) => {
                            last_error.insert(node_id.clone(), format!("http status {code}"));
                            NodeCheck::Pending
                        }
                        ha::PeerGet::Transport(error) => {
                            last_error.insert(node_id.clone(), error);
                            NodeCheck::Pending
                        }
                    }
                }
            };
            if check != NodeCheck::Pending {
                results.insert(node_id.clone(), check);
            }
        }
        // Ein Problem reicht: nicht auf langsame Nodes warten.
        let early = results
            .values()
            .any(|check| precheck_blocker(check).is_some());
        if early || results.len() == nodes.len() || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(CLUSTER_PRECHECK_POLL);
    }
    let early = results
        .values()
        .any(|check| precheck_blocker(check).is_some());
    let mut blocked = false;
    for (node_id, _) in nodes {
        let reason = match results.get(node_id) {
            // Abbruch wegen einer anderen Node: diese ist nicht schuld.
            None if early => None,
            None => Some(match last_error.get(node_id) {
                Some(error) => format!("the node did not answer: {error}"),
                None => "the updater did not finish the check in time".to_owned(),
            }),
            Some(check) => precheck_blocker(check),
        };
        if let Some(reason) = reason {
            blocked = true;
            abort_cluster_update_with(
                state,
                node_id,
                &format!("pre-update check failed: {reason}; nothing was updated"),
                Some("precheck"),
            );
            continue;
        }
        set_cluster_node_phase(state, node_id, NodeUpdatePhase::Pending, None);
        if let Some(NodeCheck::Done { report }) = results.get(node_id) {
            for warning in &report.warnings {
                justdns_journal::warn(justdns_journal::Area::Ha, "cluster-update")
                    .detail(format!("{node_id}: {warning}"))
                    .record();
            }
        }
    }
    !blocked
}

/// The cluster-update worker (own thread). For each follower it checks the live
/// version (skip if already at/beyond the target, abort if unreachable), triggers the
/// update and waits until the node is back on the target version, and only when all
/// followers are healthy updates the primary itself. Any failure, timeout or
/// unreachable node aborts with the primary left running.
fn run_cluster_update(state: &AppState, password: &str, target: &str, followers: &[FollowerWork]) {
    // The handler picked the target from the last reported peer versions, which can
    // be stale or missing for a freshly paired node. Recompute it from what the
    // nodes say now, before anything is touched: a node that turns out to be older
    // than assumed would otherwise refuse its own update and abort the run halfway
    // through, with earlier followers already moved.
    let live: Vec<String> = std::iter::once(state.update.current_version().to_owned())
        .chain(
            followers
                .iter()
                .filter_map(|follower| state.ha.peer_hello(&follower.url))
                .map(|hello| hello.version),
        )
        .collect();
    let lowered = update::cluster_target(live.iter().map(String::as_str), target);
    let target = lowered.as_str();
    {
        let mut cluster = lock_cluster(state);
        if cluster.target.as_deref() != Some(target) {
            cluster.target = Some(target.to_owned());
            cluster.message = Some(format!(
                "a node in this cluster is older than last reported; the cluster goes \
                 to the tested step {target} first"
            ));
        }
    }

    // Pre-check: every follower that needs the update must be reachable and able
    // to run it, before any node is touched. Older nodes report no updater state
    // (unknown, checked again by their own refusal).
    let mut blocked: Vec<(&FollowerWork, &'static str)> = Vec::new();
    let mut to_check: Vec<(String, Option<String>)> = Vec::new();
    for follower in followers {
        let Some(hello) = state.ha.peer_hello(&follower.url) else {
            abort_cluster_update(
                state,
                &follower.node_id,
                "the node is not reachable; nothing was updated",
            );
            return;
        };
        if plan_follower(Some(&hello.version), target) != NodeUpdatePlan::Update {
            continue;
        }
        if let Some(hint) = updater_blocker(hello.updater, target) {
            blocked.push((follower, hint));
        }
        to_check.push((follower.node_id.clone(), Some(follower.url.clone())));
    }
    if !blocked.is_empty() {
        for (follower, hint) in &blocked {
            abort_cluster_update_with(
                state,
                &follower.node_id,
                updater_blocker_message(hint),
                Some(hint),
            );
        }
        return;
    }

    // Vorabprüfung auf allen betroffenen Nodes (Hauptnode zuletzt in der Liste),
    // bevor irgendeine angefasst wird.
    to_check.push((state.ha.node_id(), None));
    if !run_cluster_precheck(state, target, &to_check) {
        return;
    }

    for follower in followers {
        let before = state.ha.peer_hello(&follower.url);
        match plan_follower(before.as_ref().map(|hello| hello.version.as_str()), target) {
            NodeUpdatePlan::Skip => {
                // Already on the target (or newer) — leave it be.
                set_cluster_node_phase(state, &follower.node_id, NodeUpdatePhase::Skipped, None);
                continue;
            }
            NodeUpdatePlan::Unreachable => {
                abort_cluster_update(
                    state,
                    &follower.node_id,
                    "the node is not reachable; stopping before the main node",
                );
                return;
            }
            NodeUpdatePlan::Update => {}
        }

        set_cluster_node_phase(state, &follower.node_id, NodeUpdatePhase::Updating, None);
        // Trigger the follower's own update over the sealed channel, pinning the
        // version so every node lands on the same release.
        let body = serde_json::json!({ "password": password, "targetVersion": target });
        if let Err(error) = state
            .ha
            .post_sealed_json(&follower.url, "api/ha/update", &body)
        {
            abort_cluster_update_with(
                state,
                &follower.node_id,
                &format!("could not start the update on this node: {error}"),
                updater_hint_from_error(&error),
            );
            return;
        }
        set_cluster_node_phase(state, &follower.node_id, NodeUpdatePhase::Restarting, None);
        let triggered_ms = now_ms();
        let cluster_ip = url_ip(&follower.url);
        let wait_until_ms = triggered_ms + CLUSTER_UPDATE_NODE_TIMEOUT.as_millis() as u64;
        set_cluster_node_wait(state, &follower.node_id, wait_until_ms);
        // Bericht vor dem Start, damit ein alter Fehlschlag nicht zählt.
        let baseline_at = before
            .as_ref()
            .and_then(|hello| hello.update.as_ref())
            .and_then(|update| update.updated_at_ms);

        // Wait until it is back and serving the target version. A failed hello (the
        // container is down mid-recreate) just means "not yet".
        let deadline = Instant::now() + CLUSTER_UPDATE_NODE_TIMEOUT;
        loop {
            std::thread::sleep(CLUSTER_UPDATE_POLL);
            let hello = state.ha.peer_hello(&follower.url);
            let seen = peer_seen(state, &follower.node_id);
            match judge_follower_wait(
                hello.as_ref(),
                seen.as_ref(),
                cluster_ip,
                target,
                baseline_at,
                triggered_ms,
                now_ms(),
            ) {
                FollowerWait::Wait => {}
                FollowerWait::Back => {
                    set_cluster_node_phase(
                        state,
                        &follower.node_id,
                        NodeUpdatePhase::Healthy,
                        None,
                    );
                    break;
                }
                FollowerWait::Moved(from) => {
                    // Aktualisiert, aber unter der Cluster-Adresse nicht erreichbar.
                    mark_cluster_node_moved(state, &follower.node_id, from.as_deref());
                    break;
                }
                FollowerWait::Failed(reason) => {
                    abort_cluster_update_with(
                        state,
                        &follower.node_id,
                        &format!("the update failed on this node: {reason}"),
                        Some("updateFailed"),
                    );
                    return;
                }
            }
            if Instant::now() >= deadline {
                abort_cluster_update_with(
                    state,
                    &follower.node_id,
                    CLUSTER_UPDATE_TIMEOUT_MESSAGE,
                    Some("timeout"),
                );
                return;
            }
        }
    }

    // All followers healthy (or already current) → update the primary itself, last.
    let self_id = state.ha.node_id();
    // The primary gets the same check as a follower. The target can be *below* its
    // own version (it is the lowest tested step any node in the cluster needs), and
    // installing that would roll this node back onto data a release cannot read.
    if plan_follower(Some(state.update.current_version()), target)
        != NodeUpdatePlan::Update
    {
        set_cluster_node_phase(state, &self_id, NodeUpdatePhase::Skipped, None);
        let mut cluster = lock_cluster(state);
        cluster.phase = ClusterUpdatePhase::Done;
        if cluster.message.is_none() {
            cluster.message = Some(format!(
                "this node already runs {} or newer, so only the older nodes were \
                 updated to {target}",
                target
            ));
        }
        return;
    }
    lock_cluster(state).phase = ClusterUpdatePhase::UpdatingPrimary;
    set_cluster_node_phase(state, &self_id, NodeUpdatePhase::Updating, None);
    let backup_path = std::path::PathBuf::from(state.update.default_backup_path());
    match perform_update(state, &backup_path, password, "ha:cluster", Some(target)) {
        Ok(version) => {
            record(
                state,
                AuditEntry::success("ha:cluster", "update.start").target(&version),
            );
            // The sidecar recreates this container shortly; this final state is
            // best-effort and is lost when the primary restarts onto the new version.
            lock_cluster(state).phase = ClusterUpdatePhase::Done;
        }
        Err((_, message)) => {
            abort_cluster_update(
                state,
                &self_id,
                &format!("the primary's own update could not start: {message}"),
            );
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HaEnableRequest {
    enabled: bool,
}

/// Turn HA on or off (step 1 of the wizard). Pairing and ledger are kept, so it
/// can be toggled without re-pairing.
async fn ha_enable(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<HaEnableRequest>,
) -> StatusCode {
    state.ha.set_enabled(request.enabled);
    let reopened = request.enabled && state.ha.reopen();
    let mut entry = AuditEntry::success(
        &identity.username,
        if request.enabled {
            "ha.enable"
        } else {
            "ha.disable"
        },
    );
    if reopened {
        entry = entry.detail(HA_REOPENED);
    }
    justdns_journal::info(
        justdns_journal::Area::Ha,
        if request.enabled { "enable" } else { "disable" },
    )
    .detail(if reopened { HA_REOPENED } else { "" })
    .record();
    record(&state, entry);
    StatusCode::NO_CONTENT
}

/// Generate a cryptographically random sync key (44 chars, base64url, 256 bits).
async fn ha_generate_key() -> Json<serde_json::Value> {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).expect("system RNG is available");
    let key = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
    Json(serde_json::json!({ "key": key }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HaKeyRequest {
    /// The shared key; an empty or absent value clears the stored key.
    #[serde(default)]
    key: Option<String>,
}

/// Set or clear the shared sync key (step 2 of the wizard). Refused while a key
/// is pinned by the environment, which the UI already shows as managed.
async fn ha_set_key(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<HaKeyRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    if state.ha.key_from_env() {
        return Err((
            StatusCode::CONFLICT,
            "the sync key is set by an environment variable".to_owned(),
        ));
    }
    // The key is the sole gate on the peer snapshot, which from Stage B carries
    // every password hash and TOTP secret. A short key is brute-forceable against
    // the unthrottled peer endpoint, so refuse a weak one here (clearing — an
    // empty value — is still allowed).
    if let Some(key) = request.key.as_deref() {
        let trimmed = key.trim();
        if !trimmed.is_empty() {
            if trimmed.chars().count() < MIN_SYNC_KEY_LEN {
                return Err((
                    StatusCode::BAD_REQUEST,
                    format!("the sync key must be at least {MIN_SYNC_KEY_LEN} characters"),
                ));
            }
            let has_upper = trimmed.chars().any(|c| c.is_ascii_uppercase());
            let has_lower = trimmed.chars().any(|c| c.is_ascii_lowercase());
            let has_digit = trimmed.chars().any(|c| c.is_ascii_digit());
            let has_special = trimmed.chars().any(|c| !c.is_ascii_alphanumeric());
            let classes = [has_upper, has_lower, has_digit, has_special]
                .iter()
                .filter(|&&v| v)
                .count();
            if classes < 2 {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "the sync key must contain at least two character classes \
                     (uppercase, lowercase, digits, special)"
                        .to_owned(),
                ));
            }
        }
    }
    let has_key = request
        .key
        .as_deref()
        .is_some_and(|key| !key.trim().is_empty());
    state.ha.set_key(request.key);
    let mut entry = AuditEntry::success(&identity.username, "ha.key");
    if has_key && state.ha.reopen() {
        entry = entry.detail(HA_REOPENED);
    }
    record(&state, entry);
    Ok(StatusCode::NO_CONTENT)
}

/// The shared key, revealed to an admin for copying to another node. `key` is
/// null when none is set or the key is pinned by the environment.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HaKeyReveal {
    key: Option<String>,
}

/// Re-authentication for revealing the sync key: the current password, plus a
/// current TOTP code when the admin has MFA on.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HaRevealRequest {
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    code: Option<String>,
}

/// Reveal the shared sync key so an admin can copy it when joining a new node.
/// Admin-only (the whole `/api/ha` surface is), never returns an env-pinned key,
/// and needs the password (and MFA code) again: the key unlocks every password
/// hash and TOTP secret, so a stolen session alone must not yield it. Audited.
async fn ha_reveal_key(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<HaRevealRequest>,
) -> Result<Json<HaKeyReveal>, (StatusCode, String)> {
    if let Err(error) = reauthenticate(
        &state,
        &identity.username,
        request.password,
        request.code,
        ReauthNeeds::PasswordAndCode,
    )
    .await
    {
        record(
            &state,
            AuditEntry::failure(&identity.username, "ha.key.reveal"),
        );
        return Err(error);
    }
    let key = state.ha.revealable_key();
    record(
        &state,
        AuditEntry::success(&identity.username, "ha.key.reveal"),
    );
    Ok(Json(HaKeyReveal { key }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HaAddressRequest {
    /// This node's own reachable base URL; an empty or absent value clears it.
    #[serde(default)]
    url: Option<String>,
}

/// Set this node's own advertised address, so peers can mesh back to it. The UI
/// prefills it from the browser's origin; the user can correct it.
async fn ha_set_address(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<HaAddressRequest>,
) -> StatusCode {
    state.ha.set_self_url(request.url);
    record(
        &state,
        AuditEntry::success(&identity.username, "ha.address"),
    );
    // Now that this node knows its own address, fill a blank module server IP
    // from it so blocked names point at this node without the admin typing the IP.
    autofill_portal_ips(&state);
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HaConnectRequest {
    /// Base URL of a node already in the cluster (the seed).
    url: String,
    /// Which config wins the first join: `local` (this node adopts nothing, its
    /// config wins) or `peer` (adopt the cluster's config). The user makes this one
    /// choice when seeding; auto-discovered peers never restamp.
    #[serde(default)]
    prefer: HaPrefer,
}

/// Who wins conflicts at the first join. Defaults to the peer, so a node that is
/// joining an existing cluster adopts it unless the user says its own config wins.
#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
enum HaPrefer {
    Local,
    #[default]
    Peer,
}

/// Seed into the cluster (step 3 of the wizard): handshake with the shared key,
/// apply the one-time join restamp, then mesh with the seed on success. The rest
/// of the cluster is discovered and connected automatically. Requires a key first.
async fn ha_connect(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<HaConnectRequest>,
) -> Result<Json<ha::Hello>, (StatusCode, String)> {
    let mode = match request.prefer {
        HaPrefer::Local => ha::JoinMode::Win,
        HaPrefer::Peer => ha::JoinMode::Adopt,
    };
    {
        let _guard = ha_sync_guard();
        // A standalone node joining another cluster drops a designation left over
        // from an earlier one; a node already in a cluster keeps its own.
        if mode == ha::JoinMode::Adopt && state.ha.peers().is_empty() {
            ha_forget_designation(&state);
        }
        // Stamp the current config into the ledger first: a fresh node has never
        // been refreshed, and the join restamp only acts on what the ledger holds.
        ha_refresh(&state);
    }
    let mode_label = match mode {
        ha::JoinMode::Win => "this node wins",
        ha::JoinMode::Adopt => "cluster wins",
        ha::JoinMode::Join => "join",
    };
    let hello = match state.ha.connect(&request.url, mode) {
        Ok(hello) => hello,
        Err(error) => {
            let message = ha_friendly_error(&error);
            justdns_journal::fail(justdns_journal::Area::Ha, "join")
                .detail(format!(
                    "{} ({mode_label}): {message}",
                    audit_url(&request.url)
                ))
                .record();
            record(
                &state,
                AuditEntry::failure(&identity.username, "ha.connect")
                    .target(audit_url(&request.url))
                    .detail(message.chars().take(300).collect::<String>()),
            );
            return Err((StatusCode::BAD_GATEWAY, message));
        }
    };
    justdns_journal::ok(justdns_journal::Area::Ha, "join")
        .detail(format!(
            "{} node {} {} ({mode_label})",
            audit_url(&request.url),
            hello.node_id,
            hello.version
        ))
        .record();
    record(
        &state,
        AuditEntry::success(&identity.username, "ha.connect")
            .target(audit_url(&request.url))
            .detail(format!(
                "node {}, {}, {mode_label}",
                hello.node_id, hello.version
            )),
    );
    Ok(Json(hello))
}

/// Clear the main-node designation cluster-wide when the designated node has been
/// removed (its roster entry is a tombstone). Stamped now, so the clearing wins
/// over the old designation everywhere and the remaining nodes sync again.
fn ha_clear_removed_primary(state: &AppState) {
    let primary = state.config.primary_node_id().trim().to_owned();
    if primary.is_empty() || primary == state.ha.node_id() {
        return;
    }
    let removed = state
        .ha
        .roster()
        .get(&primary)
        .is_some_and(|member| member.deleted);
    if !removed {
        return;
    }
    let result = state.config.update(|settings| {
        // Only clear if the designation is still the removed node.
        if settings.cluster.primary_node_id.trim() == primary {
            settings.cluster.primary_node_id.clear();
            settings.cluster.primary_set_at_ms = now_ms() as i64;
        }
    });
    if let Err(error) = result {
        warn!(%error, "could not clear the removed main node designation");
    }
}

/// Drop a main-node designation carried over from an earlier cluster, stamped as
/// the oldest possible, so the cluster being joined decides who the main node is.
fn ha_forget_designation(state: &AppState) {
    let cluster = state.config.get().cluster;
    if cluster.primary_node_id.is_empty() && cluster.primary_set_at_ms == 0 {
        return;
    }
    let result = state.config.update(|settings| {
        settings.cluster.primary_node_id.clear();
        settings.cluster.primary_set_at_ms = 0;
    });
    if let Err(error) = result {
        warn!(%error, "could not clear the previous main node designation");
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HaDisconnectQuery {
    /// The node id of the single peer to forget. Absent ⇒ leave the whole cluster.
    #[serde(default)]
    node: Option<String>,
}

/// Forget one peer (by node id) or, with no node, leave the cluster entirely. Both
/// leave a roster tombstone and tell the remaining peers (`/api/ha/depart`), so the
/// removal converges across the mesh and the node is not re-added from another
/// node's gossip. The ledger is kept, so a later re-join converges cheaply.
async fn ha_disconnect(
    State(state): State<AppState>,
    identity: Identity,
    Query(query): Query<HaDisconnectQuery>,
) -> StatusCode {
    let at_ms = now_ms();
    match query.node {
        Some(node) if !node.trim().is_empty() => {
            // Inform every peer, the removed one included (it then leaves), then
            // tombstone and drop it locally so the auto-mesh never reconnects to it.
            let mut others: Vec<ha::Peer> = state.ha.peers();
            if !others
                .iter()
                .any(|peer| peer.peer_node_id.as_deref() == Some(node.as_str()))
            {
                let url = state
                    .ha
                    .roster()
                    .get(node.as_str())
                    .filter(|member| !member.deleted && !member.url.is_empty())
                    .map(|member| member.url.clone());
                if let Some(url) = url {
                    others.push(ha::Peer {
                        url,
                        added_at_ms: at_ms,
                        peer_node_id: Some(node.clone()),
                        peer_version: None,
                        last_sync_ms: None,
                        last_error: None,
                    });
                }
            }
            state.ha.disconnect(&node);
            {
                let _guard = ha_sync_guard();
                ha_clear_removed_primary(&state);
            }
            let broadcast_state = state.clone();
            let departed = node.clone();
            tokio::task::spawn_blocking(move || {
                ha_broadcast_depart(&broadcast_state, &departed, at_ms, &others);
            });
            justdns_journal::info(justdns_journal::Area::Ha, "remove-node")
                .detail(format!(
                    "node {node} removed from the cluster by {}",
                    identity.username
                ))
                .record();
            record(
                &state,
                AuditEntry::success(&identity.username, "ha.disconnect"),
            );
        }
        _ => {
            // Leaving: tell every current peer we are going before we forget them, so
            // they drop us at once instead of waiting to time out against a gone node.
            let self_id = state.ha.node_id();
            let peers = state.ha.peers();
            state.ha.leave();
            {
                let _guard = ha_sync_guard();
                ha_forget_designation(&state);
            }
            let broadcast_state = state.clone();
            tokio::task::spawn_blocking(move || {
                ha_broadcast_depart(&broadcast_state, &self_id, at_ms, &peers);
            });
            record(&state, AuditEntry::success(&identity.username, "ha.leave"));
        }
    }
    StatusCode::NO_CONTENT
}

/// Run a mesh sync immediately (the "Sync now" button). Syncs every peer and runs
/// auto-mesh; per-peer outcomes are recorded for the status view.
async fn ha_sync_now(State(state): State<AppState>) -> Result<StatusCode, (StatusCode, String)> {
    if !state.ha.enabled() || state.ha.peers().is_empty() {
        return Err((
            StatusCode::CONFLICT,
            "HA is not enabled and meshed".to_owned(),
        ));
    }
    let state_for_sync = state.clone();
    tokio::task::spawn_blocking(move || sync_mesh(&state_for_sync))
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// What the System page shows about updates: the running and latest versions,
/// whether an upgrade exists, the changelog to preview, whether the sidecar is
/// present (one-click vs. guided fallback), a pre-filled persistent backup path,
/// and the sidecar's latest progress. Optional fields are omitted when unset, so
/// the UI types them as optional with defaults.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateView {
    current_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    latest_version: Option<String>,
    update_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_notes_de: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    checked_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    updater_present: bool,
    /// Whether the running sidecar can pull pre-release (`-rc`) versions. `false` for
    /// an older sidecar, so the beta channel can warn before a doomed update instead
    /// of leaving the request to fail silently.
    updater_rc_capable: bool,
    /// Sidecar pflegt sich selbst; `false` = alter Updater, einmal erneuern.
    updater_self_update: bool,
    /// Container-ID dieses JustDNS (Hostname), für den Befehl zum Dazustellen.
    #[serde(skip_serializing_if = "Option::is_none")]
    container_id: Option<String>,
    /// Unraid: kein Updater-Vorschlag.
    unraid: bool,
    default_backup_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<UpdateProgress>,
    /// The release channel this node follows (`stable` or `beta`).
    channel: UpdateChannel,
    /// GitHub-Limit erreicht: naechster Versuch ab (ms seit Epoch).
    #[serde(skip_serializing_if = "Option::is_none")]
    rate_limited_until_ms: Option<u64>,
    /// Dieser Stand ist zu alt fuer den direkten Sprung: die geprüfte
    /// Zwischenstufe, die ein Update statt der neuesten Version installiert.
    #[serde(skip_serializing_if = "Option::is_none")]
    next_step: Option<String>,
    /// Dasselbe fuer den ganzen Cluster: die niedrigste Stufe, die irgendein
    /// Node braucht. Weicht von `next_step` ab, wenn ein *anderer* Node der
    /// aelteste ist, und ist das Ziel, das ein Cluster-Update wirklich nimmt.
    #[serde(skip_serializing_if = "Option::is_none")]
    cluster_next_step: Option<String>,
}

pub(crate) fn update_view(checker: &UpdateChecker) -> UpdateView {
    let check = checker.snapshot();
    UpdateView {
        current_version: check.current,
        latest_version: check.latest,
        update_available: check.update_available,
        release_notes: check.notes,
        release_notes_de: check.notes_de,
        release_url: check.release_url,
        checked_at_ms: check.checked_at_ms,
        error: check.error,
        updater_present: checker.updater_present(),
        updater_rc_capable: checker.updater_supports_rc(),
        updater_self_update: checker.updater_supports("selfupdate"),
        container_id: update::container_id().map(|id| format!("{id:012x}")),
        unraid: update::on_unraid(),
        default_backup_path: checker.default_backup_path(),
        progress: checker.progress(),
        channel: check.channel,
        rate_limited_until_ms: check.rate_limited_until_ms,
        next_step: check.next_step,
        cluster_next_step: None,
    }
}

/// Wie [`update_view`], aber mit dem Cluster-Ziel: die niedrigste geprüfte Stufe,
/// die irgendein Node im Cluster braucht. Nur die Hauptnode kann das rechnen, weil
/// nur sie die Stände aller Nodes kennt, und nur dort wird es gebraucht.
pub(crate) fn update_view_with_cluster(state: &AppState) -> UpdateView {
    let mut view = update_view(&state.update);
    let Some(latest) = view.latest_version.clone().filter(|_| view.update_available) else {
        return view;
    };
    let versions: Vec<String> = std::iter::once(state.update.current_version().to_owned())
        .chain(
            state
                .ha
                .peers()
                .into_iter()
                .filter_map(|peer| peer.peer_version),
        )
        .collect();
    let target = update::cluster_target(versions.iter().map(String::as_str), &latest);
    view.cluster_next_step = (target != latest).then_some(target);
    view
}

/// The cached update status (no network call). Admin-only.
async fn get_update(State(state): State<AppState>) -> Json<UpdateView> {
    Json(update_view_with_cluster(&state))
}

/// Force a fresh check against GitHub now. The HTTP client is blocking, so the
/// check runs on a blocking thread. Admin-only.
async fn check_update(
    State(state): State<AppState>,
) -> Result<Json<UpdateView>, (StatusCode, String)> {
    let worker = state.update.clone();
    tokio::task::spawn_blocking(move || worker.refresh())
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    Ok(Json(update_view_with_cluster(&state)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartUpdate {
    /// Where to write the safety backup. Must be inside the data volume so it
    /// survives the container recreate.
    backup_path: String,
    /// Optional backup password. Empty: sealed with the node master key.
    #[serde(default)]
    password: String,
}

/// Sealer purpose of a pre-update backup without password.
const UPDATE_BACKUP_PURPOSE: &str = "update-backup";

/// The shared core of every one-click update, whether triggered locally by an
/// admin or remotely by the primary node over the HA channel. Validates the
/// backup path, refuses when there is nothing to update to or no sidecar is
/// present, writes the encrypted safety backup to the persistent volume,
/// then asks the sidecar to pull the latest release. Returns the target version on
/// success. `requested_by` is recorded by the sidecar and names who asked (an admin
/// username, or `ha:<node>` for a remote trigger). Does **not** write an audit
/// entry — the caller does, so the action is named in its own terms.
fn perform_update(
    state: &AppState,
    backup_path: &std::path::Path,
    password: &str,
    requested_by: &str,
    target_override: Option<&str>,
) -> Result<String, (StatusCode, String)> {
    let result = perform_update_steps(state, backup_path, password, requested_by, target_override);
    match &result {
        Ok(target) => justdns_journal::ok(justdns_journal::Area::Updater, "start")
            .detail(format!(
                "backup written, sidecar asked for {target} (by {requested_by})"
            ))
            .record(),
        Err((code, message)) => justdns_journal::fail(justdns_journal::Area::Updater, "start")
            .detail(format!("refused ({code}): {message}"))
            .record(),
    }
    result
}

fn perform_update_steps(
    state: &AppState,
    backup_path: &std::path::Path,
    password: &str,
    requested_by: &str,
    target_override: Option<&str>,
) -> Result<String, (StatusCode, String)> {
    let checker = &state.update;
    // A cluster-wide update pins one target version for every node (passed in), so a
    // release appearing mid-run cannot split the cluster across two versions. A plain
    // single-node update takes the latest release the checker knows.
    let target = match target_override {
        Some(version) => version.to_owned(),
        None => {
            let check = checker.snapshot();
            if !check.update_available {
                return Err((
                    StatusCode::CONFLICT,
                    "no newer release is available".to_owned(),
                ));
            }
            match check.latest.clone() {
                Some(latest) => latest,
                None => {
                    return Err((
                        StatusCode::CONFLICT,
                        "no newer release is available".to_owned(),
                    ));
                }
            }
        }
    };

    // Von einem alten Stand aus wird nur ein geprüfter Sprung gestellt: liegt
    // dieser Node unter der aeltesten geprüften Stufe fuer einen Direktsprung,
    // geht es zuerst auf die naechste Stufe. Ein einzelner Node wird still
    // umgelenkt (derselbe Knopf, kleineres Ziel). Im Verband ist das Ziel fest
    // vorgegeben: dort wird abgelehnt statt umgelenkt, sonst stuende der Verband
    // auf zwei Versionen.
    let target = match checker.step_to(&target).staged() {
        None => target,
        Some(step) if target_override.is_none() => step.to_owned(),
        Some(step) if step == target => target,
        Some(step) => {
            return Err((
                StatusCode::CONFLICT,
                format!(
                    "this node runs {} and must be updated to {step} first; the jump \
                     straight to {target} is not a tested path",
                    checker.current_version()
                ),
            ));
        }
    };

    if !update::is_valid_release(&target) {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("'{target}' is not a valid release version"),
        ));
    }

    // Never install something that is not newer than what runs here. A pinned
    // target comes from the managing node, which may have lowered it to the step
    // an *older* node in the cluster needs; this node must refuse it instead of
    // rolling itself back onto data the older release cannot read.
    let current = checker.current_version().to_owned();
    if update::release_at_least(&current, &target) == Some(true) && current != target {
        return Err((
            StatusCode::CONFLICT,
            format!("this node already runs {current}, which is newer than {target}"),
        ));
    }

    if !checker.is_within_data(backup_path) {
        return Err((
            StatusCode::BAD_REQUEST,
            format!(
                "the backup must be saved under {} so it survives the update",
                checker.data_dir().display()
            ),
        ));
    }

    // Without the sidecar nothing can be recreated; refuse before writing a backup
    // the server cannot act on. The UI shows the guided command for this case.
    if !checker.updater_present() {
        return Err((
            StatusCode::CONFLICT,
            "the updater sidecar is not running on this install".to_owned(),
        ));
    }

    // A pre-release (-rc) can only be pulled by a sidecar new enough to accept the
    // suffix; an older one rejects the request as "invalid version" without a word
    // back, which on a cluster leaves the rollout waiting on a node that never
    // returns. Refuse up front with an actionable message instead of queuing a
    // request this sidecar would silently drop. A follower raises the same error,
    // so the primary's rollout aborts in seconds rather than after the node timeout.
    if update::is_prerelease(&target) && !checker.updater_supports_rc() {
        return Err((
            StatusCode::CONFLICT,
            "this node's updater sidecar is too old for pre-release (-rc) versions; \
             refresh the justdns-updater image and recreate the sidecar, then retry"
                .to_owned(),
        ));
    }

    // Safety backup first, never plaintext on disk: admin password if given,
    // else the node master key (restorable on this node without password).
    let backup = build_backup(state).map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error))?;
    let json = serde_json::to_vec_pretty(&backup)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    let sealed = if password.is_empty() {
        state.sealer.seal(UPDATE_BACKUP_PURPOSE, &json)
    } else {
        justdns_secret::seal_backup(password, &json)
    };
    if let Some(parent) = backup_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    }
    std::fs::write(backup_path, &sealed)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;

    checker
        .request_update(&target, requested_by)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    Ok(target)
}

/// Start a one-click update: validate the backup path, write the safety backup to
/// the persistent volume, then ask the sidecar to pull the latest release and
/// recreate the JustDNS container. Refuses when there is nothing to update to or
/// no sidecar is present (the UI then offers the guided command). Admin-only.
async fn start_update(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<StartUpdate>,
) -> Result<Json<UpdateView>, (StatusCode, String)> {
    // Only a new file under <data>/backups/; never an overwrite or a symlink.
    let path = state
        .update
        .user_backup_path(&body.backup_path)
        .map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    // The safety backup is password-sealed (Argon2id), and the update check
    // itself does file I/O: run the whole thing on the blocking pool.
    let for_task = state.clone();
    let password = body.password.clone();
    let requested_by = identity.username.clone();
    let started =
        match blocking(move || perform_update(&for_task, &path, &password, &requested_by, None))
            .await
        {
            Ok(inner) => inner,
            Err(error) => Err(error),
        };
    let target = audit_failure(&state, &identity.username, "update.start", None, started)?;
    record(
        &state,
        AuditEntry::success(&identity.username, "update.start").target(&target),
    );
    Ok(Json(update_view_with_cluster(&state)))
}

/// The body of `PUT /api/update/channel`: the channel to switch this node to.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetChannel {
    channel: UpdateChannel,
}

/// Switch this node's release channel (stable/beta) and refresh against GitHub so
/// the available-update view reflects the new channel at once. The channel is
/// per node (stored on the node's own data volume) and never synced across the
/// cluster, so a single node can run beta. Admin-only.
async fn set_update_channel(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<SetChannel>,
) -> Result<Json<UpdateView>, (StatusCode, String)> {
    state
        .update
        .set_channel(body.channel)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    let checker = state.update.clone();
    tokio::task::spawn_blocking(move || checker.refresh())
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    record(
        &state,
        AuditEntry::success(&identity.username, "update.channel").target(body.channel.as_str()),
    );
    Ok(Json(update_view_with_cluster(&state)))
}

/// A lighter poll than `GET /api/update`: just the running version (so the UI can
/// see when the new container is up) and the sidecar's progress. Admin-only.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateStatusView {
    current_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<UpdateProgress>,
}

async fn update_status(State(checker): State<Arc<UpdateChecker>>) -> Json<UpdateStatusView> {
    Json(UpdateStatusView {
        current_version: checker.current_version().to_owned(),
        progress: checker.progress(),
    })
}

/// Return the current settings so the dashboard can show them.
async fn get_settings(identity: Identity, State(config): State<ConfigStore>) -> Json<Settings> {
    let mut settings = config.get();
    // The webhook URL is a write-only credential (a Slack/Discord webhook URL, or a
    // Telegram bot token). Only an administrator — who may change it — ever receives
    // its value; a lower-privileged reader gets it blanked.
    if !identity.role.at_least(Role::Admin) {
        redact_settings_secrets(&mut settings);
    }
    Json(settings)
}

/// Blank the write-only secret fields in a settings snapshot (the notification
/// webhook URL and the Prometheus metrics token), for any copy that leaves the
/// admin trust boundary.
pub(crate) fn redact_settings_secrets(settings: &mut Settings) {
    for method in &mut settings.notifications.methods {
        method.webhook.url = String::new();
        method.mail.password = String::new();
    }
    settings.notifications.webhook_url = String::new();
    settings.metrics_token = String::new();
    // The auto-backup share and backup passwords are write-only secrets too.
    settings.backup_sync.password = String::new();
    settings.backup_sync.backup_password = String::new();
}

/// How many notification methods one instance may hold. Generous for a home or
/// small office, and a bound on what the evaluator walks every minute.
const MAX_METHODS: usize = 20;
/// How many addresses one mail method may write to.
const MAX_MAIL_RECIPIENTS: usize = 20;

/// Tidy the method list of an incoming settings block and carry the write-only
/// secrets over.
///
/// The dashboard never receives a webhook URL or a mail password back (see
/// [`redact_settings_secrets`]), so it sends them back empty when they are
/// unchanged. An empty secret therefore means "keep what is stored", matched up
/// by method id — exactly how the single webhook URL has always behaved. A
/// method without an id, or with one that is already taken, gets a fresh one.
fn sanitize_methods(next: &mut Notifications, current: &Notifications) -> Result<(), String> {
    if next.methods.len() > MAX_METHODS {
        return Err(format!("at most {MAX_METHODS} notification methods"));
    }
    // An older dashboard, or a script, knows only the single webhook field. When
    // it arrives changed, that is a deliberate edit and belongs on the first
    // webhook method — without this it would be overwritten by the mirror on the
    // next save and silently lost. An unchanged value is only the client echoing
    // back what it read, which must not resurrect a method just deleted.
    let legacy = next.webhook_url.trim().to_owned();
    if !legacy.is_empty() && legacy != current.webhook_url.trim() {
        let format = next.webhook_format;
        let chat_id = next.telegram_chat_id.clone();
        match next
            .methods
            .iter_mut()
            .find(|m| m.kind == MethodKind::Webhook)
        {
            Some(method) => {
                method.webhook.url = legacy;
                method.webhook.format = format;
                method.webhook.telegram_chat_id = chat_id;
            }
            None => next.methods.push(justdns_config::Method {
                id: String::new(),
                enabled: true,
                label: String::new(),
                kind: MethodKind::Webhook,
                webhook: justdns_config::WebhookMethod {
                    format,
                    url: legacy,
                    telegram_chat_id: chat_id,
                },
                mail: justdns_config::MailMethod::default(),
            }),
        }
    }
    let mut taken: std::collections::HashSet<String> = std::collections::HashSet::new();
    for method in &mut next.methods {
        let stored = {
            let id = method.id.trim();
            (!id.is_empty())
                .then(|| current.methods.iter().find(|m| m.id == id))
                .flatten()
        };
        if method.webhook.url.trim().is_empty() {
            method.webhook.url = stored.map(|m| m.webhook.url.clone()).unwrap_or_default();
        }
        if method.mail.password.is_empty() {
            method.mail.password = stored.map(|m| m.mail.password.clone()).unwrap_or_default();
        }

        method.id = method.id.trim().to_owned();
        if method.id.is_empty() || !taken.insert(method.id.clone()) {
            let mut fresh = new_method_id();
            while !taken.insert(fresh.clone()) {
                fresh = new_method_id();
            }
            method.id = fresh;
        }

        method.label = method.label.trim().to_owned();
        method.mail.host = method.mail.host.trim().to_owned();
        method.mail.user = method.mail.user.trim().to_owned();
        method.mail.from = method.mail.from.trim().to_owned();
        method.mail.from_name = method.mail.from_name.trim().to_owned();
        method.mail.subject_prefix = method.mail.subject_prefix.trim().to_owned();
        if method.mail.port == 0 {
            method.mail.port = 587;
        }
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        method.mail.to = method
            .mail
            .to
            .iter()
            .map(|address| address.trim().to_owned())
            .filter(|address| !address.is_empty() && seen.insert(address.to_ascii_lowercase()))
            .take(MAX_MAIL_RECIPIENTS)
            .collect();
        if method.kind == MethodKind::Mail
            && method.enabled
            && method.mail.to.is_empty()
        {
            return Err("a switched-on mail method needs at least one recipient".to_owned());
        }
    }
    Ok(())
}

/// A short random id for a new method. Random rather than counted, so two nodes
/// of a cluster adding a method at the same time do not end up with the same id.
fn new_method_id() -> String {
    let mut bytes = [0u8; 6];
    let _ = getrandom::fill(&mut bytes);
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("m-{hex}")
}

/// Replace the settings. The new values take effect at once (IPv6 live); a
/// failure to write them to disk is reported so the UI knows the change was
/// not saved durably.
async fn put_settings(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<Settings>, (StatusCode, String)> {
    let Some(changes) = body.as_object().cloned() else {
        return Err((
            StatusCode::BAD_REQUEST,
            "settings must be a JSON object".to_owned(),
        ));
    };
    // Only the fields the request carries change; everything it leaves out keeps
    // its stored value instead of falling back to a default. A client that only
    // knows part of the settings (an older UI, a script) can then never switch
    // off a protection it did not send. The auto-backup config and the main node
    // designation have their own endpoints and are never changed here.
    let dhcp_was_enabled = state.config.get().modules.just_dhcp.enabled;
    let mut failure = None;
    let mut changed = Vec::new();
    state
        .config
        .update(|current| {
            let Ok(serde_json::Value::Object(mut merged)) = serde_json::to_value(&*current) else {
                failure = Some("settings could not be read".to_owned());
                return;
            };
            let legacy_only = !changes.contains_key("portal");
            merged.extend(changes);
            // Ein alter Client schickt den alten Namen. Beide Namen zugleich sind
            // fuer serde ein doppeltes Feld, der ganze PUT wuerde scheitern.
            if let Some(legacy) = merged.remove("blockPage")
                && legacy_only
            {
                merged.insert("portal".to_owned(), legacy);
            }
            match serde_json::from_value::<Settings>(serde_json::Value::Object(merged)) {
                Ok(_) if failure.is_some() => {}
                Ok(settings) if justdns_schedule::validate_tz(&settings.timezone).is_err() => {
                    failure = Some(format!("unknown time zone: {}", settings.timezone));
                }
                Ok(mut settings) => {
                    let before = current.clone();
                    sanitize_phishing(&mut settings.phishing);
                    if let Err(error) =
                        sanitize_methods(&mut settings.notifications, &current.notifications)
                    {
                        failure = Some(error);
                        return;
                    }
                    settings.backup_sync = std::mem::take(&mut current.backup_sync);
                    settings.cluster = std::mem::take(&mut current.cluster);
                    settings.forwarding = std::mem::take(&mut current.forwarding);
                    settings.home = std::mem::take(&mut current.home);
                    *current = settings;
                    changed = changed_settings_fields(&before, current);
                }
                Err(error) => failure = Some(error.to_string()),
            }
        })
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    if let Some(error) = failure {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, error));
    }
    let mut entry = AuditEntry::success(&identity.username, "settings.update");
    if !changed.is_empty() {
        entry = entry.detail(audit_fields(&changed));
    }
    record(&state, entry);

    // DHCP-Server stoppen/starten wenn der Modul-Schalter sich aendert.
    let dhcp_now_enabled = state.config.get().modules.just_dhcp.enabled;
    if dhcp_now_enabled != dhcp_was_enabled {
        let mut cfg: justdns_dhcp::DhcpConfig = (**state.dhcp.config()).clone();
        cfg.enabled = dhcp_now_enabled;
        state.dhcp.save_config(&cfg);
        state.dhcp.server().reload_config();
        if dhcp_now_enabled && !state.dhcp.is_running() {
            let dhcp = state.dhcp.clone();
            tokio::spawn(async move {
                if dhcp.start().await {
                    dhcp.run_loop().await;
                }
            });
        } else if !dhcp_now_enabled {
            state.dhcp.stop();
        }
    }

    // A module server without a server IP: fill it from this node's own cluster
    // address, so module names resolve to the right node.
    autofill_portal_ips(&state);
    Ok(Json(state.config.get()))
}

/// Which methods a test should go to: one by id, or every method in the list
/// when the id is left out.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct NotificationsTestBody {
    method_id: String,
}

/// What one method made of the test.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NotificationsTestResult {
    id: String,
    name: String,
    ok: bool,
    /// The delivery error, empty when it worked.
    error: String,
}

/// Send a test notification with the **saved** settings, so the admin can see a
/// method work before relying on it. Answers with one entry per method tried;
/// a method that is switched off is still tested, since testing is part of
/// setting it up.
async fn notifications_test(
    State(state): State<AppState>,
    identity: Identity,
    body: Option<Json<NotificationsTestBody>>,
) -> Result<Json<Vec<NotificationsTestResult>>, (StatusCode, String)> {
    let wanted = body.map(|Json(b)| b).unwrap_or_default().method_id;
    let settings = state.config.get();
    let cfg = settings.notifications;
    let methods: Vec<_> = cfg
        .methods
        .iter()
        .filter(|m| wanted.is_empty() || m.id == wanted)
        .cloned()
        .collect();
    if methods.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "no notification method to test".to_owned(),
        ));
    }
    let text = format!(
        "[{}] This is a test notification from JustDNS.",
        settings.instance_name
    );
    // Both clients are blocking, so send off the async runtime.
    let results = tokio::task::spawn_blocking(move || {
        let title = "JustDNS: test notification";
        methods
            .into_iter()
            .map(|method| {
                let result = notify::deliver(&method, "test", title, &text);
                NotificationsTestResult {
                    id: method.id.clone(),
                    name: method.display_name(),
                    ok: result.is_ok(),
                    error: result.err().unwrap_or_default(),
                }
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "the test task failed".to_owned(),
        )
    })?;
    let all_ok = results.iter().all(|r| r.ok);
    record(
        &state,
        if all_ok {
            AuditEntry::success(&identity.username, "notifications.test")
        } else {
            AuditEntry::failure(&identity.username, "notifications.test")
        },
    );
    Ok(Json(results))
}

/// One known mail provider as the dashboard needs it: the name it is picked by
/// and the submission settings it fills in. `custom` carries none, which is how
/// the dashboard knows to leave the fields to the user.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MailProviderView {
    id: &'static str,
    host: &'static str,
    port: u16,
    security: MailSecurity,
}

/// The provider table, so the dashboard fills in host, port and encryption from
/// the same source the sender reads rather than a second copy of its own.
async fn mail_providers() -> Json<Vec<MailProviderView>> {
    Json(
        MailProvider::all()
            .iter()
            .map(|provider| {
                let template = provider.template();
                MailProviderView {
                    id: provider.as_str(),
                    host: template.map(|t| t.host).unwrap_or_default(),
                    port: template.map_or(0, |t| t.port),
                    security: template.map_or(MailSecurity::Starttls, |t| t.security),
                }
            })
            .collect(),
    )
}

/// Merge `domain` into the allow delta of the device `client` resolves to, or
/// of a new device for that single address. Returns the target and whether the
/// entry is new.
fn allow_on_device(
    clients: &ClientStore,
    client: std::net::IpAddr,
    domain: &str,
) -> Result<(String, bool), ClientError> {
    let target = ClientResolver::new(clients.snapshot())
        .resolve(client)
        .map(|device| device.target.clone())
        .unwrap_or_else(|| client.to_string());
    let added = clients.add_device_allow(&target, domain)?;
    Ok((target, added))
}

/// Allow one domain for the device behind a client address.
#[derive(Deserialize)]
struct ClientAllowBody {
    client: String,
    domain: String,
}

/// Where the allow landed.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientAllowResult {
    target: String,
    added: bool,
}

/// `POST /api/clients/allow`: allow a domain only for the device that asked,
/// from the log detail. Creates a device for an unnamed address. Editor.
async fn allow_for_client(
    State(clients): State<ClientStore>,
    Json(body): Json<ClientAllowBody>,
) -> Result<Json<ClientAllowResult>, (StatusCode, String)> {
    let client: std::net::IpAddr = body.client.trim().parse().map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            format!("invalid client address: {}", body.client),
        )
    })?;
    let domain = justdns_filter::parse_allow_rule(body.domain.trim()).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            format!("invalid domain: {}", body.domain),
        )
    })?;
    let (target, added) = allow_on_device(&clients, client, &domain).map_err(client_error)?;
    Ok(Json(ClientAllowResult { target, added }))
}

/// Gerät (`target`) oder Gruppe (`group`), genau eins.
#[derive(Deserialize)]
struct ClientAllowRemoveBody {
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    group: Option<String>,
    domain: String,
}

/// `DELETE /api/clients/allow`: Freigabe eines Geräts oder einer Gruppe
/// entfernen. Editor.
async fn remove_client_allow(
    State(clients): State<ClientStore>,
    Json(body): Json<ClientAllowRemoveBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let domain = body.domain.trim();
    if domain.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "domain is required".to_owned()));
    }
    let removed = match (body.target.as_deref(), body.group.as_deref()) {
        (Some(target), None) => clients.remove_device_allow(target, domain),
        (None, Some(group)) => clients.remove_group_allow(group, domain),
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                "give either target or group".to_owned(),
            ));
        }
    }
    .map_err(client_error)?;
    if removed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err((
            StatusCode::NOT_FOUND,
            format!("{domain} is not allowed there"),
        ))
    }
}

/// Totals for the dashboard.
#[derive(Serialize)]
struct StatsResponse {
    total: u64,
    cache_hits: u64,
    upstream: u64,
    local: u64,
    nxdomain: u64,
    servfail: u64,
    blocked: u64,
    active_clients: u64,
}

async fn stats(State(store): State<Store>) -> Json<StatsResponse> {
    let stats = store.stats();
    let active_clients = store
        .recent(ACTIVE_CLIENT_WINDOW)
        .iter()
        .map(|event| event.client)
        .collect::<HashSet<_>>()
        .len() as u64;

    Json(StatsResponse {
        total: stats.total,
        cache_hits: stats.cache_hits,
        upstream: stats.upstream,
        local: stats.local,
        nxdomain: stats.nxdomain,
        servfail: stats.servfail,
        blocked: stats.blocked,
        active_clients,
    })
}

/// How many top clients the statistics view asks for.
const TOP_CLIENTS: usize = 5;

/// A busiest-client entry with the device name resolved, so the overview can
/// show "Living room TV" rather than a bare address. `name` falls back to the
/// forwarding PTR name and is absent when neither knows the address.
#[derive(Serialize)]
struct NamedClientCount {
    client: String,
    count: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

/// The last-24h figures for the dashboard's statistics: queries handled, how
/// many were blocked, the mean handling time, and the busiest clients. The
/// live query rate is derived on the client from successive `/api/stats` polls,
/// so it is not part of this payload.
#[derive(Serialize)]
struct DayStatsResponse {
    total: u64,
    blocked: u64,
    /// Mean, median and 95th-percentile handling time across every query (cache
    /// hits included, so a cache-heavy day reads fast); the median and p95 keep a
    /// single slow outlier from skewing the picture.
    avg_duration_ms: f64,
    median_duration_ms: f64,
    p95_duration_ms: f64,
    top_clients: Vec<NamedClientCount>,
}

async fn stats_day(
    State(store): State<Store>,
    State(clients): State<ClientStore>,
    State(forwarder): State<Arc<justdns_dns::forward::Forwarder>>,
) -> Json<DayStatsResponse> {
    let day = store.day_stats();
    let resolver = ClientResolver::new(clients.view());
    let top_clients = store
        .top_clients(TOP_CLIENTS)
        .into_iter()
        .map(|entry| NamedClientCount {
            name: resolver
                .name_for(entry.client)
                .map(str::to_owned)
                .or_else(|| forwarder.ptr_name(entry.client)),
            client: entry.client.to_string(),
            count: entry.count,
        })
        .collect();
    Json(DayStatsResponse {
        total: day.total,
        blocked: day.blocked,
        avg_duration_ms: day.avg_duration_ms,
        median_duration_ms: day.median_duration_ms,
        p95_duration_ms: day.p95_duration_ms,
        top_clients,
    })
}

async fn activity(State(store): State<Store>) -> Json<Vec<ActivityBucket>> {
    Json(store.activity())
}

/// How many top domains the per-client view asks for by default, and the most it
/// will return at once.
const DEFAULT_TOP_DOMAINS: usize = 10;
const MAX_TOP_DOMAINS: usize = 50;

#[derive(Deserialize)]
struct TopDomainsParams {
    /// The client address to rank domains for.
    client: String,
    /// How many to return (defaults to [`DEFAULT_TOP_DOMAINS`], capped at
    /// [`MAX_TOP_DOMAINS`]).
    limit: Option<usize>,
}

/// The domains a single client looked up most over the last day, most lookups
/// first. Takes the client address as a query parameter; an unparseable or
/// never-seen client simply yields an empty list.
async fn top_domains(
    State(store): State<Store>,
    Query(params): Query<TopDomainsParams>,
) -> Json<Vec<DomainCount>> {
    let limit = params
        .limit
        .unwrap_or(DEFAULT_TOP_DOMAINS)
        .min(MAX_TOP_DOMAINS);
    match params.client.trim().parse() {
        Ok(client) => Json(store.top_domains_for_client(client, limit)),
        Err(_) => Json(Vec::new()),
    }
}

/// How many resolvers the response-time view returns. A home setup forwards to a
/// handful; this is a generous ceiling.
const TOP_RESOLVERS: usize = 20;

/// The upstream resolvers that answered over the last day, busiest first, each
/// with its answer count and handling-time figures (mean, median, p95). Only
/// forwarded queries count — cache hits, blocks and local answers never reach a
/// resolver — so the list is empty on a cache-only or freshly started instance.
async fn resolvers(State(store): State<Store>) -> Json<Vec<ResolverStat>> {
    Json(store.resolver_stats(TOP_RESOLVERS))
}

// --- Privacy: tracker attribution ---------------------------------------------

/// How many name rows to scan when building the privacy view. Only a fraction of
/// names belong to the tracker catalogue, so scan generously to catch them all.
const TRACKER_SCAN_LIMIT: usize = 200_000;

#[derive(Deserialize)]
struct TrackerParams {
    /// The window to attribute over: `day` (default), `week` or `month`.
    window: Option<String>,
}

/// How many devices and domains a company's drill-down carries at most, busiest
/// first — plenty for the detail view without an unbounded payload.
const COMPANY_TOP_DEVICES: usize = 50;
const COMPANY_TOP_DOMAINS: usize = 40;

/// One company a device (or the whole network) reached, with how many lookups
/// went to it and how many of those the filter blocked versus let through. For a
/// network-wide company the drill-down fields `devices` and `domains` are filled
/// (which devices reached it, which names under it were looked up); for a single
/// device's company they stay empty and are omitted.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct CompanyContact {
    org: String,
    category: String,
    contacts: u64,
    blocked: u64,
    allowed: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    devices: Vec<CompanyDevice>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    domains: Vec<CompanyDomain>,
}

/// One device in a company's drill-down: how much it reached that company.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct CompanyDevice {
    client: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    contacts: u64,
    blocked: u64,
    allowed: u64,
}

/// One name in a company's drill-down: how often that exact domain was looked up.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct CompanyDomain {
    name: String,
    contacts: u64,
    blocked: u64,
    allowed: u64,
}

/// One device's tracker contacts over the window, with its per-company breakdown.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeviceTrackers {
    client: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    contacts: u64,
    blocked: u64,
    allowed: u64,
    companies: Vec<CompanyContact>,
}

/// The privacy dashboard payload: network-wide totals, the companies contacted
/// most, and a per-device breakdown.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrackerReport {
    window: String,
    from_ms: i64,
    to_ms: i64,
    total_contacts: u64,
    total_blocked: u64,
    total_allowed: u64,
    companies: Vec<CompanyContact>,
    devices: Vec<DeviceTrackers>,
}

/// Running total for one company while aggregating a scan.
#[derive(Default)]
struct TrackerAccum {
    category: &'static str,
    contacts: u64,
    blocked: u64,
    allowed: u64,
}

impl TrackerAccum {
    fn add(&mut self, category: &'static str, count: u64, blocked: bool) {
        self.category = category;
        self.contacts += count;
        if blocked {
            self.blocked += count;
        } else {
            self.allowed += count;
        }
    }
}

/// Turn a per-company accumulation into the response rows, busiest company first.
/// Used for a single device's list, so the drill-down fields stay empty.
fn tracker_companies(
    map: std::collections::HashMap<&'static str, TrackerAccum>,
) -> Vec<CompanyContact> {
    let mut companies: Vec<CompanyContact> = map
        .into_iter()
        .map(|(org, a)| CompanyContact {
            org: org.to_string(),
            category: a.category.to_string(),
            contacts: a.contacts,
            blocked: a.blocked,
            allowed: a.allowed,
            devices: Vec::new(),
            domains: Vec::new(),
        })
        .collect();
    companies.sort_by(|a, b| b.contacts.cmp(&a.contacts).then_with(|| a.org.cmp(&b.org)));
    companies
}

/// A network-wide company's running totals plus its drill-down maps: which
/// devices reached it (by client address) and which exact names under it were
/// looked up.
#[derive(Default)]
struct OrgAgg {
    totals: TrackerAccum,
    devices: std::collections::HashMap<String, TrackerAccum>,
    domains: std::collections::HashMap<String, TrackerAccum>,
}

/// Build the network company list from the per-org aggregation, busiest company
/// first, each carrying its busiest devices and domains (capped). Device names
/// are resolved from the client catalogue.
fn network_companies(
    network: std::collections::HashMap<&'static str, OrgAgg>,
    resolver: &ClientResolver,
) -> Vec<CompanyContact> {
    let mut companies: Vec<CompanyContact> = network
        .into_iter()
        .map(|(org, agg)| {
            let mut devices: Vec<CompanyDevice> = agg
                .devices
                .into_iter()
                .map(|(client, a)| {
                    let name = client
                        .parse()
                        .ok()
                        .and_then(|ip| resolver.name_for(ip).map(str::to_owned));
                    CompanyDevice {
                        client,
                        name,
                        contacts: a.contacts,
                        blocked: a.blocked,
                        allowed: a.allowed,
                    }
                })
                .collect();
            devices.sort_by(|a, b| {
                b.contacts
                    .cmp(&a.contacts)
                    .then_with(|| a.client.cmp(&b.client))
            });
            devices.truncate(COMPANY_TOP_DEVICES);

            let mut domains: Vec<CompanyDomain> = agg
                .domains
                .into_iter()
                .map(|(name, a)| CompanyDomain {
                    name,
                    contacts: a.contacts,
                    blocked: a.blocked,
                    allowed: a.allowed,
                })
                .collect();
            domains.sort_by(|a, b| {
                b.contacts
                    .cmp(&a.contacts)
                    .then_with(|| a.name.cmp(&b.name))
            });
            domains.truncate(COMPANY_TOP_DOMAINS);

            CompanyContact {
                org: org.to_string(),
                category: agg.totals.category.to_string(),
                contacts: agg.totals.contacts,
                blocked: agg.totals.blocked,
                allowed: agg.totals.allowed,
                devices,
                domains,
            }
        })
        .collect();
    companies.sort_by(|a, b| b.contacts.cmp(&a.contacts).then_with(|| a.org.cmp(&b.org)));
    companies
}

/// Attribute each device's DNS lookups to the companies behind the names over the
/// chosen window (`day`/`week`/`month`): read the durable log, map every queried
/// name through the compiled tracker catalogue, and aggregate per device and per
/// company — blocked lookups counted apart from the ones that got through.
/// Node-local only. Readable by any signed-in user, like the other stats views.
/// Privacy-Scans ueber Tage: Ergebnis kurz merken, gleichzeitige Aufrufe warten
/// auf denselben Scan statt ihn mehrfach zu starten.
const PRIVACY_CACHE_TTL: Duration = Duration::from_secs(60);

type PrivacySlot = Arc<tokio::sync::Mutex<Option<(Instant, axum::body::Bytes)>>>;

#[derive(Default)]
struct PrivacyCache {
    slots: Mutex<HashMap<String, PrivacySlot>>,
}

impl PrivacyCache {
    /// Je Schluessel eigene Sperre. Scan laeuft als eigener Task: bricht die Anfrage
    /// ab, landet das Ergebnis trotzdem im Cache.
    async fn get_or<T, F, Fut>(&self, key: String, compute: F) -> Response
    where
        T: Serialize + Send + 'static,
        F: FnOnce() -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<Json<T>, StatusCode>> + Send + 'static,
    {
        let slot = {
            let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            slots.entry(key).or_default().clone()
        };
        let task = tokio::spawn(async move {
            let mut cached = slot.lock_owned().await;
            if let Some((at, body)) = cached.as_ref() {
                if at.elapsed() < PRIVACY_CACHE_TTL {
                    return Ok(body.clone());
                }
            }
            let Json(value) = compute().await?;
            let bytes =
                serde_json::to_vec(&value).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            let body = axum::body::Bytes::from(bytes);
            *cached = Some((Instant::now(), body.clone()));
            Ok::<_, StatusCode>(body)
        });
        match task.await {
            Ok(Ok(body)) => ([(header::CONTENT_TYPE, "application/json")], body).into_response(),
            Ok(Err(status)) => status.into_response(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }
}

async fn privacy_trackers(
    State(cache): State<Arc<PrivacyCache>>,
    store: State<Store>,
    clients: State<ClientStore>,
    params: Query<TrackerParams>,
) -> Response {
    let key = format!("trackers:{}", params.window.as_deref().unwrap_or("day"));
    cache
        .get_or(key, || privacy_trackers_scan(store, clients, params))
        .await
}

async fn privacy_trackers_scan(
    State(store): State<Store>,
    State(clients): State<ClientStore>,
    Query(params): Query<TrackerParams>,
) -> Result<Json<TrackerReport>, StatusCode> {
    let window = params.window.as_deref().unwrap_or("day").to_owned();
    let span_ms = match window.as_str() {
        "day" => MS_PER_DAY,
        "week" => 7 * MS_PER_DAY,
        "month" => 30 * MS_PER_DAY,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let to_ms = now_ms() as i64;
    let from_ms = to_ms - span_ms;

    // Fold the scan into the per-device and per-company aggregation while it
    // streams, so the whole (up to TRACKER_SCAN_LIMIT) result never sits in memory
    // beside the aggregation it is being folded into.
    let scan = tokio::task::spawn_blocking(move || {
        let mut per_device: std::collections::HashMap<
            String,
            std::collections::HashMap<&'static str, TrackerAccum>,
        > = std::collections::HashMap::new();
        let mut network: std::collections::HashMap<&'static str, OrgAgg> =
            std::collections::HashMap::new();
        let mut total_contacts = 0u64;
        let mut total_blocked = 0u64;
        let mut total_allowed = 0u64;
        store.tracker_scan_each(from_ms, to_ms, TRACKER_SCAN_LIMIT, |row| {
            let Some(tracker) = justdns_filter::classify_tracker(&row.name) else {
                return;
            };
            total_contacts += row.count;
            if row.blocked {
                total_blocked += row.count;
            } else {
                total_allowed += row.count;
            }
            per_device
                .entry(row.client.clone())
                .or_default()
                .entry(tracker.org)
                .or_default()
                .add(tracker.category, row.count, row.blocked);
            let org = network.entry(tracker.org).or_default();
            org.totals.add(tracker.category, row.count, row.blocked);
            org.devices.entry(row.client.clone()).or_default().add(
                tracker.category,
                row.count,
                row.blocked,
            );
            org.domains.entry(row.name.clone()).or_default().add(
                tracker.category,
                row.count,
                row.blocked,
            );
        })?;
        Ok::<_, justdns_store::StoreError>((
            per_device,
            network,
            total_contacts,
            total_blocked,
            total_allowed,
        ))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let (per_device, network, total_contacts, total_blocked, total_allowed) = scan;

    let resolver = ClientResolver::new(clients.view());

    let mut devices: Vec<DeviceTrackers> = per_device
        .into_iter()
        .map(|(client, orgs)| {
            let companies = tracker_companies(orgs);
            let contacts = companies.iter().map(|c| c.contacts).sum();
            let blocked = companies.iter().map(|c| c.blocked).sum();
            let allowed = companies.iter().map(|c| c.allowed).sum();
            let name = client
                .parse()
                .ok()
                .and_then(|ip| resolver.name_for(ip).map(str::to_owned));
            DeviceTrackers {
                client,
                name,
                contacts,
                blocked,
                allowed,
                companies,
            }
        })
        .collect();
    devices.sort_by(|a, b| {
        b.contacts
            .cmp(&a.contacts)
            .then_with(|| a.client.cmp(&b.client))
    });

    Ok(Json(TrackerReport {
        window,
        from_ms,
        to_ms,
        total_contacts,
        total_blocked,
        total_allowed,
        companies: network_companies(network, &resolver),
        devices,
    }))
}

/// The busiest companies the surveillance graph keeps, so a large network still
/// renders as a legible profile rather than an unreadable hairball.
const GRAPH_TOP_COMPANIES: usize = 80;

/// How often the background worker recomputes the surveillance graph while the
/// module is on. The profile shifts slowly, so a few minutes between snapshots
/// is plenty and keeps the scan off the hot path.
const GRAPH_REFRESH: Duration = Duration::from_secs(5 * 60);

/// Fold one scan row into the per-company aggregation behind the surveillance
/// graph: classify the queried name, and when it belongs to a tracker company,
/// add its contacts to that company's totals and to the reaching device. Names
/// outside the catalogue are ignored. Shared by the background worker (folding a
/// streamed scan row by row) and [`build_surveillance_graph`] (folding a row
/// slice in tests), so both attribute a scan identically.
fn fold_graph_row(
    network: &mut HashMap<&'static str, OrgAgg>,
    row: &justdns_store::TrackerScanRow,
) {
    let Some(tracker) = justdns_filter::classify_tracker(&row.name) else {
        return;
    };
    let org = network.entry(tracker.org).or_default();
    org.totals.add(tracker.category, row.count, row.blocked);
    org.devices.entry(row.client.clone()).or_default().add(
        tracker.category,
        row.count,
        row.blocked,
    );
}

/// Shape the per-company/per-device aggregation into the bipartite surveillance
/// graph: one node per device, one per tracker company, and a weighted edge
/// wherever a device reached a company. The company set is capped to the busiest
/// few so the view stays readable; devices follow from the kept edges. Pure — it
/// reads nothing but the aggregation handed in.
fn graph_from_network(
    network: HashMap<&'static str, OrgAgg>,
    resolver: &ClientResolver,
    window: String,
) -> privacy_module::SurveillanceGraph {
    let mut orgs: Vec<(&'static str, OrgAgg)> = network.into_iter().collect();
    orgs.sort_by(|a, b| {
        b.1.totals
            .contacts
            .cmp(&a.1.totals.contacts)
            .then_with(|| a.0.cmp(b.0))
    });
    orgs.truncate(GRAPH_TOP_COMPANIES);

    let mut nodes: Vec<privacy_module::GraphNode> = Vec::new();
    let mut links: Vec<privacy_module::GraphLink> = Vec::new();
    let mut device_totals: HashMap<String, u64> = HashMap::new();

    for (org, agg) in &orgs {
        nodes.push(privacy_module::GraphNode {
            id: format!("org:{org}"),
            kind: "company",
            label: org.to_string(),
            category: agg.totals.category.to_string(),
            contacts: agg.totals.contacts,
        });
        for (client, a) in &agg.devices {
            *device_totals.entry(client.clone()).or_default() += a.contacts;
            links.push(privacy_module::GraphLink {
                source: format!("dev:{client}"),
                target: format!("org:{org}"),
                contacts: a.contacts,
                blocked: a.blocked,
            });
        }
    }

    let company_count = orgs.len();
    let device_count = device_totals.len();
    for (client, contacts) in device_totals {
        let label = client
            .parse()
            .ok()
            .and_then(|ip| resolver.name_for(ip).map(str::to_owned))
            .unwrap_or_else(|| client.clone());
        nodes.push(privacy_module::GraphNode {
            id: format!("dev:{client}"),
            kind: "device",
            label,
            category: String::new(),
            contacts,
        });
    }

    privacy_module::SurveillanceGraph {
        generated_ms: now_ms(),
        window,
        device_count,
        company_count,
        nodes,
        links,
    }
}

/// Fold a slice of scan rows into the surveillance graph in one shot. The
/// background worker instead streams rows through [`fold_graph_row`] so it never
/// holds the whole scan in memory; this row-slice form stays for unit tests.
#[cfg(test)]
fn build_surveillance_graph(
    rows: &[justdns_store::TrackerScanRow],
    resolver: &ClientResolver,
    window: String,
) -> privacy_module::SurveillanceGraph {
    let mut network: HashMap<&'static str, OrgAgg> = HashMap::new();
    for row in rows {
        fold_graph_row(&mut network, row);
    }
    graph_from_network(network, resolver, window)
}

/// Recompute the surveillance graph in the background while the module is on,
/// caching each snapshot so the API serves it instantly. Parks on a cheap sleep
/// while the module is off (and drops any stale snapshot), so a node that never
/// opts in does no scanning.
fn spawn_graph_worker(
    runtime: privacy_module::PrivacyRuntime,
    store: Store,
    clients: ClientStore,
    config: ConfigStore,
) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(25)).await;
        loop {
            if !config.get().modules.privacy.enabled {
                runtime.clear_graph();
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
            let to_ms = now_ms() as i64;
            let from_ms = to_ms - 7 * MS_PER_DAY;
            let scan_store = store.clone();
            // Fold the scan into the per-company aggregation on the blocking thread,
            // streaming each row in so the whole (up to TRACKER_SCAN_LIMIT) result
            // never sits in memory beside the aggregation — the peak that OOM'd the
            // node when the module was on.
            let folded = tokio::task::spawn_blocking(move || {
                let mut network: HashMap<&'static str, OrgAgg> = HashMap::new();
                scan_store
                    .tracker_scan_each(from_ms, to_ms, TRACKER_SCAN_LIMIT, |row| {
                        fold_graph_row(&mut network, &row);
                    })
                    .map(|()| network)
            })
            .await;
            if let Ok(Ok(network)) = folded {
                let resolver = ClientResolver::new(clients.view());
                let graph = graph_from_network(network, &resolver, "week".to_string());
                runtime.store_graph(graph);
            }
            tokio::time::sleep(GRAPH_REFRESH).await;
        }
    });
}

/// The cached surveillance graph. Returns an empty graph (never an error) until
/// the first background snapshot lands, so the UI can render a clean empty state
/// right after the module is switched on. Readable by any signed-in user.
async fn privacy_graph(State(state): State<AppState>) -> Json<privacy_module::SurveillanceGraph> {
    match state.privacy.graph() {
        Some(graph) => Json((*graph).clone()),
        None => Json(privacy_module::SurveillanceGraph {
            generated_ms: 0,
            window: "week".to_string(),
            device_count: 0,
            company_count: 0,
            nodes: Vec::new(),
            links: Vec::new(),
        }),
    }
}

/// The chaff status and its own recent log: the live on/off switch and intensity
/// (from the synced settings) plus the node-local decoy total and the newest
/// decoy lookups. These never appear in the DNS query log — this is their only
/// record. Readable by any signed-in user.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChaffStatus {
    enabled: bool,
    intensity: u32,
    total: u64,
    entries: Vec<privacy_module::ChaffEntry>,
}

async fn privacy_chaff(State(state): State<AppState>) -> Json<ChaffStatus> {
    let privacy = state.config.get().modules.privacy;
    Json(ChaffStatus {
        enabled: privacy.enabled,
        intensity: privacy.chaff_intensity,
        total: state.privacy.chaff_total(),
        entries: state.privacy.recent_chaff(200),
    })
}

/// Block request from the privacy dashboard: a whole company by `org` (every
/// domain the catalogue attributes to it) or a single `domain`. Exactly one is
/// expected; `org` wins if both are sent. With `client` (a device address) the
/// block applies to that one device's own policy instead of the global list.
#[derive(Deserialize)]
struct PrivacyBlockBody {
    #[serde(default)]
    org: Option<String>,
    #[serde(default)]
    domain: Option<String>,
    /// Optional provenance tag for a single-domain block (the company it was
    /// blocked from); ignored for a company block, which tags with the org name,
    /// and ignored for a per-device block, which has no note.
    #[serde(default)]
    note: Option<String>,
    /// When set, the block targets this device's own policy (by its address)
    /// rather than the global block list.
    #[serde(default)]
    client: Option<String>,
}

/// How many entries a block action newly added (a re-block adds nothing).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PrivacyBlockResult {
    added: usize,
}

/// Act on what the privacy dashboard shows: add a whole company's catalogue
/// domains (or a single domain) to the block list. A content change, so
/// Editor-gated like the other list edits, and idempotent — re-blocking simply
/// adds nothing. Without `client` it adds to the global block list (company-wide
/// blocks tag each entry with the company name); with `client` it adds to that
/// one device's own policy instead.
async fn privacy_block(
    State(lists): State<ListStore>,
    State(clients): State<ClientStore>,
    Json(body): Json<PrivacyBlockBody>,
) -> Result<Json<PrivacyBlockResult>, (StatusCode, String)> {
    let org = body.org.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let domain = body
        .domain
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let client = body
        .client
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    // Resolve which domains this request blocks (and, for the global list, the
    // note each entry carries), independent of where they land.
    let (domains, note): (Vec<&str>, Option<&str>) = if let Some(org) = org {
        let catalogue = justdns_filter::tracker_domains_for_org(org)
            .ok_or((StatusCode::NOT_FOUND, format!("unknown company: {org}")))?;
        (catalogue.to_vec(), Some(org))
    } else if let Some(domain) = domain {
        if justdns_filter::parse_rule(domain).is_none() {
            return Err((StatusCode::BAD_REQUEST, format!("invalid domain: {domain}")));
        }
        let note = body
            .note
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        (vec![domain], note)
    } else {
        return Err((
            StatusCode::BAD_REQUEST,
            "either org or domain is required".to_owned(),
        ));
    };

    let added = if let Some(client) = client {
        clients
            .add_device_blocks(client, &domains)
            .map_err(client_error)?
    } else {
        lists.add_blocks(&domains, note).map_err(list_error)?
    };

    Ok(Json(PrivacyBlockResult { added }))
}

/// How many (client, answer addresses) groups the "where answers resolve" scan
/// reads at most over its window (busiest first), and how many networks / devices
/// the drill-downs carry, enough for the view without an unbounded payload.
const NETWORK_SCAN_LIMIT: usize = 50_000;
const NETWORK_TOP: usize = 60;
const NETWORK_TOP_DEVICES: usize = 50;

/// One destination network the answers resolved into (an ASN, or a country-only
/// bucket when the database knew the country but not the network), with how many
/// resolved contacts went to it over the window. `devices` is filled for the
/// network-wide list and left empty inside a single device's breakdown.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct NetworkContact {
    #[serde(skip_serializing_if = "Option::is_none")]
    asn: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    org: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    country: Option<String>,
    contacts: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    devices: Vec<NetworkDevice>,
}

/// One device in a network's drill-down: how many of its answers resolved there.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct NetworkDevice {
    client: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    contacts: u64,
}

/// One device's outward destinations over the window: its total resolved contacts
/// and the networks it reached most.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeviceNetworks {
    client: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    contacts: u64,
    networks: Vec<NetworkContact>,
}

/// The "where your devices phone home" payload: the network-wide destinations and
/// a per-device breakdown, grouped by the country and ASN each answer address
/// resolves into.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NetworkReport {
    window: String,
    from_ms: i64,
    to_ms: i64,
    total_contacts: u64,
    networks: Vec<NetworkContact>,
    devices: Vec<DeviceNetworks>,
}

/// Running totals for one network while aggregating a scan: total contacts and,
/// for the network-wide list, which devices reached it.
#[derive(Default)]
struct NetAccum {
    contacts: u64,
    devices: std::collections::HashMap<std::net::IpAddr, u64>,
}

/// Running totals for one device: total contacts and the networks it reached.
#[derive(Default)]
struct DeviceNetAccum {
    contacts: u64,
    networks: std::collections::HashMap<GeoInfo, u64>,
}

/// Where the network answers resolve to — the geo counterpart of
/// `privacy_trackers`, grouped by the country and ASN of each answer address
/// rather than by the queried name. Returns 404 when no GeoIP database is loaded,
/// so the UI can hide the section. Readable by any signed-in user, like the rest
/// of the query log.
async fn privacy_networks(
    State(cache): State<Arc<PrivacyCache>>,
    store: State<Store>,
    clients: State<ClientStore>,
    geo: State<Option<Arc<GeoDb>>>,
    params: Query<TrackerParams>,
) -> Response {
    let key = format!("networks:{}", params.window.as_deref().unwrap_or("day"));
    cache
        .get_or(key, || privacy_networks_scan(store, clients, geo, params))
        .await
}

async fn privacy_networks_scan(
    State(store): State<Store>,
    State(clients): State<ClientStore>,
    State(geo): State<Option<Arc<GeoDb>>>,
    Query(params): Query<TrackerParams>,
) -> Result<Json<NetworkReport>, StatusCode> {
    let Some(db) = geo else {
        return Err(StatusCode::NOT_FOUND);
    };
    let window = params.window.as_deref().unwrap_or("day").to_owned();
    let span_ms = match window.as_str() {
        "day" => MS_PER_DAY,
        "week" => 7 * MS_PER_DAY,
        "month" => 30 * MS_PER_DAY,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let to_ms = now_ms() as i64;
    let from_ms = to_ms - span_ms;

    // Counts per (client, answer addresses), grouped in SQL; geo lookups run
    // after the reader lock is released. Blocking read, off the executor.
    let store_for_read = store.clone();
    let rows = match tokio::task::spawn_blocking(move || {
        store_for_read.address_counts(from_ms, to_ms, NETWORK_SCAN_LIMIT)
    })
    .await
    {
        Ok(Ok(rows)) => rows,
        Ok(Err(error)) => {
            warn!(%error, "network attribution scan failed");
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        Err(error) => {
            warn!(%error, "network attribution scan task panicked");
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };

    let resolver = ClientResolver::new(clients.view());
    let mut per_network: std::collections::HashMap<GeoInfo, NetAccum> =
        std::collections::HashMap::new();
    let mut per_device: std::collections::HashMap<std::net::IpAddr, DeviceNetAccum> =
        std::collections::HashMap::new();
    let mut total_contacts = 0u64;

    for row in &rows {
        let client = row.client;
        let hits = row.count;
        // One query counts once per distinct network it resolved into, so a name
        // answered by several addresses in one ASN is not over-counted (matching
        // the per-query tracker view and the log's own network badges).
        for info in distinct_networks(&db, &row.addresses) {
            total_contacts += hits;
            let net = per_network.entry(info.clone()).or_default();
            net.contacts += hits;
            *net.devices.entry(client).or_default() += hits;
            let dev = per_device.entry(client).or_default();
            dev.contacts += hits;
            *dev.networks.entry(info).or_default() += hits;
        }
    }

    let name_for = |ip: std::net::IpAddr| resolver.name_for(ip).map(str::to_owned);

    let mut networks: Vec<NetworkContact> = per_network
        .into_iter()
        .map(|(info, acc)| {
            let mut devices: Vec<NetworkDevice> = acc
                .devices
                .into_iter()
                .map(|(ip, contacts)| NetworkDevice {
                    name: name_for(ip),
                    client: ip.to_string(),
                    contacts,
                })
                .collect();
            devices.sort_by(|a, b| {
                b.contacts
                    .cmp(&a.contacts)
                    .then_with(|| a.client.cmp(&b.client))
            });
            devices.truncate(NETWORK_TOP_DEVICES);
            NetworkContact {
                asn: info.asn,
                org: info.org,
                country: info.country,
                contacts: acc.contacts,
                devices,
            }
        })
        .collect();
    networks.sort_by(|a, b| b.contacts.cmp(&a.contacts).then_with(|| a.asn.cmp(&b.asn)));
    networks.truncate(NETWORK_TOP);

    let mut devices: Vec<DeviceNetworks> = per_device
        .into_iter()
        .map(|(ip, acc)| {
            let mut nets: Vec<NetworkContact> = acc
                .networks
                .into_iter()
                .map(|(info, contacts)| NetworkContact {
                    asn: info.asn,
                    org: info.org,
                    country: info.country,
                    contacts,
                    devices: Vec::new(),
                })
                .collect();
            nets.sort_by(|a, b| b.contacts.cmp(&a.contacts).then_with(|| a.asn.cmp(&b.asn)));
            nets.truncate(NETWORK_TOP);
            DeviceNetworks {
                name: name_for(ip),
                client: ip.to_string(),
                contacts: acc.contacts,
                networks: nets,
            }
        })
        .collect();
    devices.sort_by(|a, b| {
        b.contacts
            .cmp(&a.contacts)
            .then_with(|| a.client.cmp(&b.client))
    });
    devices.truncate(NETWORK_TOP_DEVICES);

    Ok(Json(NetworkReport {
        window,
        from_ms,
        to_ms,
        total_contacts,
        networks,
        devices,
    }))
}

#[derive(Deserialize)]
struct QueryParams {
    limit: Option<usize>,
    /// Optional case-insensitive filter on the queried name, client address or
    /// device name.
    q: Option<String>,
    /// Optional filter to answers that resolve into one country (ISO 3166-1
    /// alpha-2, case-insensitive). Needs a GeoIP database; without one it matches
    /// nothing.
    country: Option<String>,
    /// Optional filter to answers that resolve into one network, by ASN number.
    asn: Option<u32>,
}

/// A logged query with its client's device name resolved, so the log can show
/// who made it. `device_name` is absent when no device matches the address. The
/// query event's own fields are flattened in, so the shape is the plain event
/// plus one optional field.
#[derive(Serialize)]
struct NamedQueryEvent {
    #[serde(flatten)]
    event: QueryEvent,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_name: Option<String>,
    /// The node this row came from: empty for this node's own queries, a peer's
    /// node id for one pulled over the HA mesh. Omitted when empty, so the hot
    /// query feed (always local) and an older client both read it as this node.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    origin: String,
    /// The distinct countries and networks the answer addresses resolve to, in
    /// first-seen order. Filled on the read path only when a GeoIP database is
    /// loaded; empty (and omitted) otherwise, so the column simply stays blank.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    networks: Vec<GeoInfo>,
    /// Whether one of this row's networks is watched for this client (global, or
    /// its group/device delta). A read-path marker for the log highlight; omitted
    /// when false, so an unwatched row and an older client both read it as off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    watched: bool,
    /// The client's PTR name from a Conditional Forwarding network rule; only
    /// looked up when no device names the client. Runtime only, never stored.
    #[serde(rename = "ptrName")]
    ptr_name: Option<String>,
}

/// The PTR name for a row whose client has no device name.
fn ptr_name_for(
    forwarder: &justdns_dns::forward::Forwarder,
    device_name: &Option<String>,
    client: IpAddr,
) -> Option<String> {
    if device_name.is_some() {
        None
    } else {
        forwarder.ptr_name(client)
    }
}

/// Enrich a query's answer addresses with their country and network, dropping
/// duplicates so a name that resolves to several addresses in one network shows
/// that network once. Empty when no database is loaded or every address is
/// private/unknown.
fn geo_networks(geo: &Option<Arc<GeoDb>>, addresses: &[std::net::IpAddr]) -> Vec<GeoInfo> {
    match geo {
        Some(db) => distinct_networks(db, addresses),
        None => Vec::new(),
    }
}

/// The distinct countries/networks a set of addresses resolves into, in first-seen
/// order, dropping duplicates so a name answered by several addresses in the same
/// network counts that network once. Shared by the log enrichment and the
/// "phone home" aggregation so both treat one query as one contact per network.
fn distinct_networks(db: &GeoDb, addresses: &[std::net::IpAddr]) -> Vec<GeoInfo> {
    let mut out: Vec<GeoInfo> = Vec::new();
    for ip in addresses {
        if let Some(info) = db.lookup(*ip) {
            if !out.contains(&info) {
                out.push(info);
            }
        }
    }
    out
}

/// Whether any answer address of `event` matches the requested country and/or
/// ASN. With neither facet set it always matches; with a database absent it never
/// does (the facets cannot be evaluated).
fn event_matches_geo(
    geo: &Option<Arc<GeoDb>>,
    event: &QueryEvent,
    country: Option<&str>,
    asn: Option<u32>,
) -> bool {
    if country.is_none() && asn.is_none() {
        return true;
    }
    let Some(db) = geo else {
        return false;
    };
    event.addresses.iter().any(|ip| {
        let Some(info) = db.lookup(*ip) else {
            return false;
        };
        let country_ok = country.is_none_or(|want| {
            info.country
                .as_deref()
                .is_some_and(|have| have.eq_ignore_ascii_case(want))
        });
        let asn_ok = asn.is_none_or(|want| info.asn == Some(want));
        country_ok && asn_ok
    })
}

/// How many recent events to scan when a search includes device names: the whole
/// hot ring, so a device-name match reaches as far back as a name/address match.
const QUERY_SCAN_LIMIT: usize = 100_000;

/// One cluster node as the query-log explorer shows it: the stable id plus the
/// host a person recognises it by, so the origin badge reads as a server name
/// instead of a cryptic id prefix.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NodeInfo {
    id: String,
    /// The host of the node's advertised address (`dns-02`, `192.168.20.6`),
    /// empty when the node has not advertised one yet.
    label: String,
    /// `true` for the node serving this request, so the UI can mark it as this
    /// server.
    #[serde(rename = "self")]
    is_self: bool,
}

/// The cluster roster resolved to display labels for the query-log explorer.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NodesResponse {
    self_id: String,
    nodes: Vec<NodeInfo>,
}

/// Resolve the HA roster to display labels so the Protokoll explorer can show
/// which server answered a query. Readable by any signed-in user — like
/// `/api/queries` itself — because it exposes only node ids and reachable
/// hostnames, never the sync key or peer health. The local node is always
/// present (even before it has advertised an address) and flagged as self.
async fn nodes(State(state): State<AppState>) -> Json<NodesResponse> {
    let self_id = state.ha.node_id();
    let mut nodes: Vec<NodeInfo> = state
        .ha
        .roster()
        .into_iter()
        .filter(|(_, member)| !member.deleted)
        .map(|(id, member)| {
            let is_self = id == self_id;
            NodeInfo {
                label: ha::host_label(&member.url),
                id,
                is_self,
            }
        })
        .collect();
    if !nodes.iter().any(|node| node.is_self) {
        nodes.push(NodeInfo {
            id: self_id.clone(),
            label: String::new(),
            is_self: true,
        });
    }
    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    Json(NodesResponse { self_id, nodes })
}

async fn queries(
    State(store): State<Store>,
    State(forwarder): State<Arc<justdns_dns::forward::Forwarder>>,
    State(clients): State<ClientStore>,
    State(config): State<ConfigStore>,
    State(geo): State<Option<Arc<GeoDb>>>,
    Query(params): Query<QueryParams>,
) -> Json<Vec<NamedQueryEvent>> {
    let limit = params
        .limit
        .unwrap_or(DEFAULT_QUERY_LIMIT)
        .min(MAX_QUERY_LIMIT);
    let devices = clients.view();
    let groups_list = clients.groups();
    let global_watch = config.get().geo_watch;
    let watch_active =
        geo.is_some() && geo_watch::anything_watched(&global_watch, &devices, &groups_list);
    let groups_map: std::collections::HashMap<String, _> =
        groups_list.into_iter().map(|g| (g.id.clone(), g)).collect();
    let resolver = ClientResolver::new(devices);
    let mut watcher =
        geo_watch::WatchResolver::new(&global_watch, &resolver, &groups_map, watch_active);

    let needle = params
        .q
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned);
    let country = params.country.as_deref().map(str::to_owned);
    let has_geo_filter = country.is_some() || params.asn.is_some();
    let asn = params.asn;

    // Read from DuckDB so the live feed includes queries answered by every
    // node in the cluster, not only this node's in-memory ring.  Geo and
    // device-name filters still run in the web layer because DuckDB does not
    // know about them; when they are active we over-fetch and trim here.
    let scan_limit = if has_geo_filter || needle.is_some() {
        QUERY_SCAN_LIMIT
    } else {
        limit
    };
    let filter = QueryFilter {
        before: None,
        start_ms: None,
        end_ms: None,
        sources: Vec::new(),
        transports: Vec::new(),
        record_type: None,
        response_code: None,
        resolver: None,
        origin: None,
        clients: None,
        // Der Suchbegriff bleibt hier draussen: er trifft auch Geraetenamen, und
        // die kennt nur die Web-Schicht. Dafuer wird ueber QUERY_SCAN_LIMIT
        // Zeilen geholt und unten gefiltert.
        needle: None,
        phishing: None,
        block_list: None,
        exclude_domains: Vec::new(),
        limit: scan_limit,
    };
    let store_for_read = store.clone();
    let rows =
        match tokio::task::spawn_blocking(move || store_for_read.history(&filter)).await {
            Ok(Ok((rows, _))) => rows,
            // Sonst zeigt das Protokoll wortlos nichts an, und niemand erfaehrt,
            // dass der Lesezugriff und nicht die Filterung leer ausging.
            Ok(Err(error)) => {
                warn!(%error, "query log read failed, showing an empty list");
                Vec::new()
            }
            Err(error) => {
                warn!(%error, "query log read did not finish, showing an empty list");
                Vec::new()
            }
        };

    let needle_lc = needle.map(|n| n.to_lowercase());
    let named = rows
        .into_iter()
        .filter(|row| match &needle_lc {
            Some(n) => {
                row.event.name.to_lowercase().contains(n)
                    || row.event.client.to_string().contains(n)
                    || resolver
                        .name_for(row.event.client)
                        .is_some_and(|name| name.to_lowercase().contains(n))
            }
            None => true,
        })
        .filter(|row| {
            event_matches_geo(&geo, &row.event, country.as_deref(), asn)
        })
        .take(limit)
        .map(|row| {
            let networks = geo_networks(&geo, &row.event.addresses);
            let watched = watcher.watched(row.event.client, &networks);
            let device_name = resolver.name_for(row.event.client).map(str::to_owned);
            NamedQueryEvent {
                ptr_name: ptr_name_for(&forwarder, &device_name, row.event.client),
                device_name,
                watched,
                event: row.event,
                origin: row.origin,
                networks,
            }
        })
        .collect();
    Json(named)
}

/// Identifies one log entry whose decision trace the drawer wants: its time,
/// client, name and record type, exactly as the row carries them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TraceParams {
    at_ms: i64,
    client: String,
    name: String,
    record_type: u16,
}

/// The decision trace for one log entry, read from the durable log on demand
/// when its detail drawer opens. The trace is stored only on disk (never in the
/// hot ring), so this blocking DuckDB read runs on a blocking thread. Returns
/// `null` when the row has no stored trace or no row matches.
async fn query_trace(
    State(store): State<Store>,
    Query(params): Query<TraceParams>,
) -> Json<Option<QueryTrace>> {
    let trace = tokio::task::spawn_blocking(move || {
        store.trace_for(
            params.at_ms,
            &params.client,
            &params.name,
            params.record_type,
        )
    })
    .await
    .ok()
    .and_then(Result::ok)
    .flatten();
    Json(trace)
}

/// Query parameters for the history explorer. All optional; omitting every one
/// returns the newest page of the whole log. `source` is a comma-separated list
/// of source labels (OR). `beforeMs`+`beforeRow` together are the keyset cursor
/// from a previous page's `nextBefore`; either one alone is ignored.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryParams {
    before_ms: Option<i64>,
    before_row: Option<i64>,
    start_ms: Option<i64>,
    end_ms: Option<i64>,
    source: Option<String>,
    /// Comma-separated transport labels (`plain`, `dot`, `doh`), OR-matched;
    /// absent matches every transport.
    transport: Option<String>,
    record_type: Option<u16>,
    response_code: Option<u16>,
    resolver: Option<String>,
    /// Filter to one node: empty is this node's own rows, a node id a peer's,
    /// absent every node. Lets the explorer narrow the unioned view.
    origin: Option<String>,
    /// Filter to one named device, by its `target` (an address or CIDR range).
    device: Option<String>,
    /// Filter to one device group, by its stable `id`. `device` wins if both are
    /// set. Both resolve, via the device catalogue, to the set of client
    /// addresses to match.
    group: Option<String>,
    q: Option<String>,
    /// Keep only phishing hits: `"any"`, `"warn"` or `"block"`. Absent or an
    /// unknown value applies no phishing constraint.
    phishing: Option<String>,
    /// Keep only rows blocked by this list key (subscription id, preset key or
    /// `"own"`). Absent applies no constraint.
    block_list: Option<String>,
    /// Comma-separated domains to hide from results (suffix match).
    exclude_domains: Option<String>,
    limit: Option<usize>,
}

/// A keyset cursor returned to the client so "load older" can continue exactly
/// where the page ended. Mirrors the store's `(at_ms, rowid)`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryCursor {
    at_ms: i64,
    row: i64,
}

/// The history explorer's payload: a page of events (newest first, device names
/// resolved) and, when more may follow, the cursor for the next page. A missing
/// `nextBefore` means this was the last page.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryResponse {
    rows: Vec<NamedQueryEvent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_before: Option<HistoryCursor>,
}

/// Comma-separated source labels (OR); unknown parts are dropped.
fn parse_sources(raw: Option<&str>) -> Vec<QuerySource> {
    raw.map(|raw| {
        raw.split(',')
            .filter_map(|part| QuerySource::from_label(part.trim()))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default()
}

/// Comma-separated transport labels (OR); unknown parts are dropped.
fn parse_transports(raw: Option<&str>) -> Vec<QueryTransport> {
    raw.map(|raw| {
        raw.split(',')
            .filter_map(|part| QueryTransport::from_label(part.trim()))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default()
}

/// `any`, `warn` or `block`; anything else applies no phishing constraint.
fn parse_phishing(raw: Option<&str>) -> Option<PhishingFilter> {
    match raw?.trim() {
        "any" => Some(PhishingFilter::Any),
        "warn" => Some(PhishingFilter::Warn),
        "block" => Some(PhishingFilter::Block),
        _ => None,
    }
}

/// Comma-separated domain list for exclusion; empty parts are dropped.
pub(crate) fn parse_exclude_domains(raw: Option<&str>) -> Vec<String> {
    raw.map(|raw| {
        raw.split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect()
    })
    .unwrap_or_default()
}

/// A device- or group-filter names clients the catalogue knows, but a device
/// may be a CIDR range, so every observed client address is resolved through the
/// same most-specific-wins matcher the log's name column uses and those that
/// belong to the requested device or group are kept. `device` wins over `group`.
/// The resulting `client IN (…)` set keeps keyset pagination exact; an empty set
/// (no observed client belongs) makes the result honestly empty. `None` when
/// neither filter is set.
async fn resolve_client_filter(
    store: &Store,
    clients: &ClientStore,
    device_target: Option<String>,
    group_id: Option<String>,
) -> Option<Vec<String>> {
    if device_target.is_none() && group_id.is_none() {
        return None;
    }
    let resolver = ClientResolver::new(clients.view());
    let store_for_clients = store.clone();
    // Uncapped scan (cached ~60s in the store), matched while streaming.
    let matched = match tokio::task::spawn_blocking(move || {
        store_for_clients.clients_matching(|client| {
            let Ok(ip) = client.parse::<std::net::IpAddr>() else {
                return false;
            };
            match resolver.resolve(ip) {
                Some(device) => match (&device_target, &group_id) {
                    (Some(target), _) => &device.target == target,
                    (None, Some(group)) => device.group.as_deref() == Some(group.as_str()),
                    (None, None) => false,
                },
                None => false,
            }
        })
    })
    .await
    {
        Ok(Ok(list)) => list,
        Ok(Err(error)) => {
            warn!(%error, "distinct-clients scan for device filter failed");
            Vec::new()
        }
        Err(error) => {
            warn!(%error, "distinct-clients scan task panicked");
            Vec::new()
        }
    };
    Some(matched)
}

/// Filtered, paginated read over the **full durable history** in DuckDB — the
/// explorer behind `/protokoll`. Unlike `/api/queries` (the hot ring), this can
/// page back past the in-memory window. The DuckDB read runs on a blocking
/// thread so a large scan never stalls the async runtime; device names are
/// resolved afterwards from the client store, as in `queries`.
async fn queries_history(
    State(store): State<Store>,
    State(forwarder): State<Arc<justdns_dns::forward::Forwarder>>,
    State(clients): State<ClientStore>,
    State(config): State<ConfigStore>,
    State(geo): State<Option<Arc<GeoDb>>>,
    Query(params): Query<HistoryParams>,
) -> Json<HistoryResponse> {
    let limit = params
        .limit
        .unwrap_or(DEFAULT_QUERY_LIMIT)
        .clamp(1, MAX_QUERY_LIMIT);

    // The cursor needs both halves; a lone one is meaningless, so ignore it.
    let before: Option<Cursor> = match (params.before_ms, params.before_row) {
        (Some(at_ms), Some(row)) => Some((at_ms, row)),
        _ => None,
    };
    let sources = parse_sources(params.source.as_deref());
    let trimmed = |value: Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let client_filter =
        resolve_client_filter(&store, &clients, trimmed(params.device), trimmed(params.group))
            .await;
    let phishing = parse_phishing(params.phishing.as_deref());

    let filter = QueryFilter {
        before,
        start_ms: params.start_ms,
        end_ms: params.end_ms,
        sources,
        transports: parse_transports(params.transport.as_deref()),
        record_type: params.record_type,
        response_code: params.response_code,
        resolver: trimmed(params.resolver),
        origin: params.origin,
        clients: client_filter,
        needle: trimmed(params.q),
        phishing,
        block_list: trimmed(params.block_list),
        exclude_domains: parse_exclude_domains(params.exclude_domains.as_deref()),
        limit,
    };

    // DuckDB reads are blocking; keep them off the async executor.
    let store_for_read = store.clone();
    let (events, next) =
        match tokio::task::spawn_blocking(move || store_for_read.history(&filter)).await {
            Ok(Ok(page)) => page,
            Ok(Err(error)) => {
                warn!(%error, "history query failed");
                (Vec::new(), None)
            }
            Err(error) => {
                warn!(%error, "history query task panicked");
                (Vec::new(), None)
            }
        };

    let devices = clients.view();
    let groups_list = clients.groups();
    let global_watch = config.get().geo_watch;
    let watch_active =
        geo.is_some() && geo_watch::anything_watched(&global_watch, &devices, &groups_list);
    let groups_map: std::collections::HashMap<String, _> =
        groups_list.into_iter().map(|g| (g.id.clone(), g)).collect();
    let resolver = ClientResolver::new(devices);
    let mut watcher =
        geo_watch::WatchResolver::new(&global_watch, &resolver, &groups_map, watch_active);
    let rows = events
        .into_iter()
        .map(|row| {
            let networks = geo_networks(&geo, &row.event.addresses);
            let watched = watcher.watched(row.event.client, &networks);
            let device_name = resolver.name_for(row.event.client).map(str::to_owned);
            NamedQueryEvent {
                ptr_name: ptr_name_for(&forwarder, &device_name, row.event.client),
                device_name,
                watched,
                event: row.event,
                origin: row.origin,
                networks,
            }
        })
        .collect();

    Json(HistoryResponse {
        rows,
        next_before: next.map(|(at_ms, row)| HistoryCursor { at_ms, row }),
    })
}

#[derive(Deserialize)]
struct DnssecParams {
    /// Optional filter to one verdict: `secure`, `insecure`, `bogus` or
    /// `indeterminate`. Anything else (or absent) returns every validated entry.
    status: Option<String>,
    limit: Option<usize>,
}

/// The DNSSEC page's payload: the lifetime counts for the four verdicts (the
/// counter cards) and the most recent validated entries (the table), newest
/// first, optionally filtered to one verdict. Only answers logged while
/// validation was on carry a verdict; everything else is left out of `recent`.
#[derive(Serialize)]
struct DnssecResponse {
    secure: u64,
    insecure: u64,
    bogus: u64,
    indeterminate: u64,
    recent: Vec<NamedQueryEvent>,
}

async fn dnssec(
    State(store): State<Store>,
    State(forwarder): State<Arc<justdns_dns::forward::Forwarder>>,
    State(clients): State<ClientStore>,
    State(config): State<ConfigStore>,
    State(geo): State<Option<Arc<GeoDb>>>,
    Query(params): Query<DnssecParams>,
) -> Json<DnssecResponse> {
    let stats = store.stats();
    let limit = params
        .limit
        .unwrap_or(DEFAULT_QUERY_LIMIT)
        .min(MAX_QUERY_LIMIT);
    let want = params.status.as_deref().and_then(DnssecStatus::from_label);
    let devices = clients.view();
    let groups_list = clients.groups();
    let global_watch = config.get().geo_watch;
    let watch_active =
        geo.is_some() && geo_watch::anything_watched(&global_watch, &devices, &groups_list);
    let groups_map: std::collections::HashMap<String, _> =
        groups_list.into_iter().map(|g| (g.id.clone(), g)).collect();
    let resolver = ClientResolver::new(devices);
    let mut watcher =
        geo_watch::WatchResolver::new(&global_watch, &resolver, &groups_map, watch_active);

    // Scan the hot ring newest-first for entries that carry a verdict, keeping
    // those matching the requested one (or all, when none is asked for).
    let recent = store
        .recent(QUERY_SCAN_LIMIT)
        .into_iter()
        .filter(|event| event.dnssec.is_some())
        .filter(|event| want.is_none_or(|w| event.dnssec == Some(w)))
        .take(limit)
        .map(|event| {
            let networks = geo_networks(&geo, &event.addresses);
            let watched = watcher.watched(event.client, &networks);
            let device_name = resolver.name_for(event.client).map(str::to_owned);
            NamedQueryEvent {
                ptr_name: ptr_name_for(&forwarder, &device_name, event.client),
                device_name,
                watched,
                event,
                origin: String::new(),
                networks,
            }
        })
        .collect();

    Json(DnssecResponse {
        secure: stats.dnssec_secure,
        insecure: stats.dnssec_insecure,
        bogus: stats.dnssec_bogus,
        indeterminate: stats.dnssec_indeterminate,
        recent,
    })
}

/// The unauthenticated liveness probe: enough for a Docker HEALTHCHECK or an
/// external monitor to confirm the server is up, without leaking the version
/// (which is admin-only, in `/api/diag`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthResponse {
    status: &'static str,
    uptime_secs: u64,
    /// Stale critical loops or components flagged down; 503 when non-empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    failing: Vec<&'static str>,
    /// Upstream-Erreichbarkeit `ok`/`fail`/`unknown`. Nur Hinweis fuer den
    /// Updater, beeinflusst den Statuscode nicht.
    upstream: &'static str,
}

async fn health(State(status): State<Arc<RuntimeStatus>>) -> (StatusCode, Json<HealthResponse>) {
    let report = liveness::global().report();
    let failing = report.failing;
    let upstream = match report.upstream {
        Some(true) => "ok",
        Some(false) => "fail",
        None => "unknown",
    };
    let code = if failing.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let body = HealthResponse {
        status: if failing.is_empty() { "ok" } else { "degraded" },
        uptime_secs: status.uptime_secs(),
        failing,
        upstream,
    };
    (code, Json(body))
}

#[derive(Deserialize)]
struct LogParams {
    /// Keep only entries at or above this level (`error`/`warn`/`info`/…). Absent
    /// returns every captured level.
    level: Option<String>,
    limit: Option<usize>,
}

/// The most recent diagnostic log events, newest first, optionally filtered to a
/// minimum level. Admin-only (gated by `required_role`).
async fn system_logs(
    State(logs): State<LogBuffer>,
    Query(params): Query<LogParams>,
) -> Json<Vec<LogRecord>> {
    let limit = params.limit.unwrap_or(DEFAULT_LOG_LIMIT).min(MAX_LOG_LIMIT);
    Json(logs.snapshot(params.level.as_deref(), limit))
}

/// The active log verbosity (`normal`/`debug`/`trace`, or `custom`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LogLevelResponse {
    level: String,
}

/// The verbosity an admin asks the engine to switch to.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LogLevelRequest {
    level: String,
}

/// Report the active log verbosity. Admin-only (gated by [`required_role`]).
async fn get_log_level(State(control): State<Arc<LogLevelControl>>) -> Json<LogLevelResponse> {
    Json(LogLevelResponse {
        level: control.current(),
    })
}

/// Raise or lower the live log verbosity without a restart. Admin-only. The
/// change is deliberately **not** persisted: a restart returns to the shipping
/// default, so a forgotten debug session cannot quietly keep filling the disk.
async fn set_log_level(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<LogLevelRequest>,
) -> Response {
    match state.log_level.set(&request.level) {
        Ok(()) => {
            // An audit line, since raising verbosity can expose more detail in
            // the diagnostic log; the change itself is also worth a log event.
            record(
                &state,
                AuditEntry::success(&identity.username, "logs.level")
                    .detail(format!("level={}", request.level)),
            );
            info!(level = %request.level, "log verbosity changed at runtime");
            Json(LogLevelResponse {
                level: state.log_level.current(),
            })
            .into_response()
        }
        Err(error) => (StatusCode::BAD_REQUEST, error).into_response(),
    }
}

/// Which DNS listeners are up. Plain UDP/TCP are up whenever the process serves;
/// DoT/DoH reflect whether the encrypted endpoints are configured on.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Listeners {
    udp: bool,
    tcp: bool,
    dot: bool,
    doh: bool,
    ipv6: bool,
}

/// When the subscribed feeds were last refreshed and whether it failed.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FeedsInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    last_refresh: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_error: Option<String>,
}

/// Rule counts across the active block/allow sets.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListCounts {
    allow: usize,
    custom: usize,
}

/// The admin diagnostics snapshot behind the System page's status tiles.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiagResponse {
    version: String,
    uptime_secs: u64,
    listeners: Listeners,
    feeds: FeedsInfo,
    cache_entries: u64,
    lists: ListCounts,
    active_clients: u64,
    /// The active log verbosity (`normal`/`debug`/`trace`/`custom`), so the
    /// System page can show and offer to change it.
    log_level: String,
}

/// A runtime snapshot for the System page: version, uptime, listener and feed
/// health, cache size, list sizes and how many clients are currently active.
/// Admin-only.
async fn diag(
    State(status): State<Arc<RuntimeStatus>>,
    State(blocker): State<Arc<Blocker>>,
    State(cache): State<DnsCache>,
    State(store): State<Store>,
    State(log_level): State<Arc<LogLevelControl>>,
) -> Json<DiagResponse> {
    let (udp, tcp, dot, doh) = status.listeners();
    let feed = status.feed();
    let active_clients = store
        .recent(ACTIVE_CLIENT_WINDOW)
        .iter()
        .map(|event| event.client)
        .collect::<HashSet<_>>()
        .len() as u64;

    Json(DiagResponse {
        version: status.version().to_string(),
        uptime_secs: status.uptime_secs(),
        listeners: Listeners { udp, tcp, dot, doh, ipv6: status.listen_ipv6() },
        feeds: FeedsInfo {
            last_refresh: feed.last_refresh,
            last_error: feed.last_error,
        },
        cache_entries: cache.len(),
        lists: ListCounts {
            allow: blocker.allow_len(),
            custom: blocker.custom_len(),
        },
        active_clients,
        log_level: log_level.current(),
    })
}

/// How many upstream resolvers to include in the metrics. Bounded, though the
/// configured upstreams keep the real count small anyway.
const RESOLVER_METRICS_LIMIT: usize = 20;

/// The Prometheus scrape endpoint. Off (404) unless a bearer token is set; when
/// set, the scraper must present it as `Authorization: Bearer <token>`. The token
/// is managed in the dashboard (stored in the encrypted config); an install that
/// still sets the `JUSTDNS_METRICS_TOKEN` environment variable keeps working as a
/// fallback when no token is configured in the UI. A scraper cannot hold a login
/// session, so this carries its own token check rather than sitting behind the
/// auth guard. The figures come from the same in-memory handles the diagnostics
/// endpoint reads, so a scrape never touches DuckDB.
async fn metrics(State(state): State<AppState>, headers: HeaderMap) -> Response {
    // The UI-managed token (live config) wins; the startup env token is the
    // fallback. `configured` is kept alive so `expected` can borrow it.
    let configured = state.config.get().metrics_token;
    let configured = configured.trim();
    let expected = if !configured.is_empty() {
        configured
    } else if let Some(env_token) = state.metrics_token.as_deref() {
        env_token
    } else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let provided = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or("");
    let matches = metrics::token_matches(expected, provided);
    // Good again only after 10 min without a bad scrape (mixed scrapers).
    static LAST_BAD_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = justdns_journal::now_ms();
    if !matches {
        LAST_BAD_MS.store(now, std::sync::atomic::Ordering::Relaxed);
    }
    let quiet = now.saturating_sub(LAST_BAD_MS.load(std::sync::atomic::Ordering::Relaxed))
        >= 10 * 60 * 1000;
    if !matches || quiet {
        justdns_journal::transition(
            justdns_journal::Area::Metrics,
            "scrape",
            matches,
            "token",
            if matches {
                "metrics scrape with valid token again"
            } else if provided.is_empty() {
                "metrics scrape without token"
            } else {
                "metrics scrape with wrong token"
            },
        );
    }
    if !matches {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
        )
            .into_response();
    }

    let stats = state.store.stats();
    let day = state.store.day_stats();
    let resolvers = state.store.resolver_stats(RESOLVER_METRICS_LIMIT);
    let active_clients = state
        .store
        .recent(ACTIVE_CLIENT_WINDOW)
        .iter()
        .map(|event| event.client)
        .collect::<HashSet<_>>()
        .len() as u64;
    let (udp, tcp, dot, doh) = state.status.listeners();
    let feed = state.status.feed();
    let feed_last_refresh_unix = feed
        .last_refresh
        .as_deref()
        .and_then(|ts| chrono::DateTime::parse_from_rfc3339(ts).ok())
        .map(|dt| dt.timestamp());
    let feed_ok = feed
        .last_refresh
        .as_ref()
        .map(|_| feed.last_error.is_none());

    let now_ms = crate::now_ms() as i64;
    let list_hits_24h = state
        .store
        .list_hits(now_ms - 86_400_000, now_ms, 64)
        .unwrap_or_default();
    let body = metrics::render(&metrics::Snapshot {
        version: state.status.version(),
        uptime_secs: state.status.uptime_secs(),
        stats: &stats,
        day: &day,
        resolvers: &resolvers,
        cache_entries: state.cache.len(),
        lists: metrics::ListSizes {
            allow: state.blocker.allow_len() as u64,
            custom: state.blocker.custom_len() as u64,
        },
        active_clients,
        listeners: (udp, tcp, dot, doh),
        feed_last_refresh_unix,
        feed_ok,
        blocked_by_list: &list_hits_24h,
    });

    ([(header::CONTENT_TYPE, metrics::CONTENT_TYPE)], body).into_response()
}

/// Serve the requested asset, falling back to `index.html` for client-side
/// routes (any path without a file extension) so the SPA can handle them.
async fn static_handler(uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let gzip = accepts_gzip(&headers);

    if let Some(response) = serve_asset(path, gzip) {
        return response;
    }

    // A path with no extension is a client route, not a missing file.
    if !last_segment_has_extension(path) {
        if let Some(response) = serve_asset("index.html", gzip) {
            return response;
        }
    }

    StatusCode::NOT_FOUND.into_response()
}

fn serve_asset(path: &str, gzip: bool) -> Option<Response> {
    let file = Assets::get(path)?;
    let content_type = file.metadata.mimetype();
    let cache = asset_cache_control(path);
    if gzip && compressible(content_type) && file.data.len() >= GZIP_MIN_BYTES {
        if let Some(body) = gzipped_asset(path, &file.data) {
            return Some(
                (
                    [
                        (header::CONTENT_TYPE, content_type.to_owned()),
                        (header::CACHE_CONTROL, cache.to_owned()),
                        (header::CONTENT_ENCODING, "gzip".to_owned()),
                        (header::VARY, "Accept-Encoding".to_owned()),
                    ],
                    body,
                )
                    .into_response(),
            );
        }
    }
    Some(
        (
            [
                (header::CONTENT_TYPE, content_type.to_owned()),
                (header::CACHE_CONTROL, cache.to_owned()),
                (header::VARY, "Accept-Encoding".to_owned()),
            ],
            file.data,
        )
            .into_response(),
    )
}

/// Kleinere Assets lohnen gzip nicht.
const GZIP_MIN_BYTES: usize = 1024;

fn accepts_gzip(headers: &HeaderMap) -> bool {
    // Expliziter gzip-Eintrag schlaegt "*".
    let mut gzip = None;
    let mut star = None;
    for part in headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
    {
        let mut fields = part.split(';');
        let name = fields.next().unwrap_or("").trim();
        let q = fields
            .filter_map(|field| field.trim().strip_prefix("q="))
            .find_map(|q| q.trim().parse::<f32>().ok())
            .unwrap_or(1.0);
        if name.eq_ignore_ascii_case("gzip") {
            gzip = Some(q);
        } else if name == "*" {
            star = Some(q);
        }
    }
    gzip.or(star).is_some_and(|q| q > 0.0)
}

fn compressible(content_type: &str) -> bool {
    content_type.starts_with("text/")
        || content_type.contains("javascript")
        || content_type.contains("json")
        || content_type.contains("svg")
        || content_type.contains("manifest")
}

/// gzip je Asset einmal erzeugen, danach aus dem Speicher. Assets sind im Binary
/// fest, der Inhalt aendert sich pro Pfad nie.
fn gzipped_asset(path: &str, data: &[u8]) -> Option<axum::body::Bytes> {
    use std::io::Write as _;
    static CACHE: std::sync::OnceLock<std::sync::Mutex<HashMap<String, axum::body::Bytes>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().ok()?.get(path) {
        return Some(hit.clone());
    }
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
    encoder.write_all(data).ok()?;
    let body = axum::body::Bytes::from(encoder.finish().ok()?);
    cache.lock().ok()?.insert(path.to_owned(), body.clone());
    Some(body)
}

/// The `Cache-Control` for a served asset. The app shell and the service worker
/// must always be revalidated, so a new release is picked up at once instead of a
/// stale copy keeping the installed PWA pinned to an old version (the cause of a
/// phone still showing a months-old version). Content-hashed build assets never
/// change under their name, so they are cached hard; everything else gets a short
/// day cache.
fn asset_cache_control(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    if path == "index.html"
        || name == "sw.js"
        || name == "registerSW.js"
        || name.ends_with(".webmanifest")
        || name == "manifest.json"
    {
        "no-cache"
    } else if path.starts_with("assets/") || name.starts_with("workbox-") {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=86400"
    }
}

fn last_segment_has_extension(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .is_some_and(|segment| segment.contains('.'))
}

// -- JustGeo API --------------------------------------------------------

async fn justgeo_status(
    State(holder): State<Option<Arc<justdns_geoip::GeoDbHolder>>>,
) -> axum::response::Response {
    match holder {
        Some(h) => axum::Json(h.status()).into_response(),
        None => (StatusCode::OK, axum::Json(justdns_geoip::GeoDbStatus::default())).into_response(),
    }
}

async fn justgeo_reload(
    State(state): State<AppState>,
    identity: Identity,
) -> axum::response::Response {
    let holder = state.geo_holder.clone();
    match holder {
        Some(h) => match h.reload() {
            Ok(()) => {
                record(&state, AuditEntry::success(&identity.username, "justgeo.reload"));
                (StatusCode::OK, "reloaded").into_response()
            }
            Err(e) => {
                record(
                    &state,
                    AuditEntry::failure(&identity.username, "justgeo.reload").detail(&e),
                );
                (StatusCode::INTERNAL_SERVER_ERROR, e).into_response()
            }
        },
        None => (StatusCode::NOT_FOUND, "no geoip database configured").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::{AtomicU32, Ordering};

    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use justdns_store::QuerySource;
    use tower::ServiceExt;

    fn open_problem(action: &str) -> bool {
        justdns_journal::global()
            .problems(0)
            .iter()
            .any(|e| e.action == action)
    }

    #[test]
    fn journal_audit_skips_user_input_errors() {
        journal_audit(&AuditEntry::failure("u1", "account.password").target("u1"));
        journal_audit(&AuditEntry::failure("u1", "mfa.enable").target("u1"));
        assert!(!open_problem("account.password"));
        assert!(!open_problem("mfa.enable"));
        // Drosselung bleibt trotz spaeterem Fehlversuch offen.
        journal_audit(&AuditEntry::failure("system", "login.throttled").detail("address"));
        journal_audit(&AuditEntry::failure("system", "login.failure").detail("password"));
        assert!(open_problem("login.throttle"));
    }

    #[test]
    fn journal_audit_token_create_success_clears_failure() {
        journal_audit(&AuditEntry::failure("u1", "token.create").detail("HTTP 500: store"));
        assert!(open_problem("token.create"));
        journal_audit(
            &AuditEntry::success("u1", "token.create")
                .target("ha")
                .detail("viewer"),
        );
        assert!(!open_problem("token.create"));
    }

    /// Leerer Blocker für die Handler-Tests.
    fn test_blocker() -> Arc<Blocker> {
        Arc::new(Blocker::new())
    }

    /// doubleclick.net auf die eigene Blockliste.
    async fn block_doubleclick(app: &Router, cookie: &str) {
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/lists/block")
                    .header("content-type", "application/json")
                    .header("cookie", cookie)
                    .body(Body::from(r#"{"domain":"doubleclick.net"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    /// A throwaway config store backed by a unique temp file.
    fn test_config() -> ConfigStore {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "justdns-web-config-{}-{}.json",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        ConfigStore::load(
            path,
            Settings::default(),
            &justdns_secret::Sealer::ephemeral(),
        )
        .unwrap()
    }

    /// A throwaway user store backed by a unique temp file (no admin yet).
    fn test_users() -> UserStore {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "justdns-web-auth-{}-{}.json",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        UserStore::load(path, &justdns_secret::Sealer::ephemeral()).unwrap()
    }

    /// A throwaway list store backed by a unique temp directory, pushing its
    /// (empty) merged sets into `blocker` so the two share one engine.
    fn test_lists(blocker: Arc<Blocker>) -> ListStore {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let base = std::env::temp_dir().join(format!(
            "justdns-web-lists-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        ListStore::load(base.join("lists.json"), base.join("cache"), blocker).unwrap()
    }

    /// A throwaway rewrite store backed by a unique temp file, with its own
    /// empty live table.
    fn test_rewrites_with(rewriter: Arc<justdns_rewrite::Rewriter>) -> RewriteStore {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "justdns-web-rewrites-{}-{}.json",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        RewriteStore::load(path, rewriter).unwrap()
    }

    /// A throwaway client (device) store backed by a unique temp file.
    fn test_clients() -> ClientStore {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "justdns-web-clients-{}-{}.json",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        ClientStore::load(path).unwrap()
    }

    /// A throwaway schedule store backed by a unique temp file.
    fn test_schedules() -> ScheduleStore {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "justdns-web-schedules-{}-{}.json",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        ScheduleStore::load(path).unwrap()
    }

    /// A throwaway audit log backed by a unique temp file.
    fn test_audit() -> AuditStore {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "justdns-web-audit-{}-{}.log",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        AuditStore::load(path).unwrap()
    }

    #[test]
    fn ios_dot_profile_carries_hostname_and_stable_uuids() {
        let p = ios_dot_profile("dns.example.at");
        assert!(p.contains("<string>TLS</string>"), "DoT protocol");
        assert!(p.contains("<string>dns.example.at</string>"), "hostname");
        assert!(
            p.contains("com.apple.dnsSettings.managed"),
            "managed DNS payload"
        );
        // Deterministic for a given hostname (iOS replaces in place on re-download).
        assert_eq!(p, ios_dot_profile("dns.example.at"));
        // A different hostname yields different UUIDs, so the profiles differ.
        assert_ne!(p, ios_dot_profile("dns.other.at"));
        // The hostname is XML-escaped.
        let e = ios_dot_profile("a&b<c");
        assert!(e.contains("a&amp;b&lt;c"), "xml-escaped hostname");
    }

    #[test]
    fn aggregate_simulation_counts_newly_blocked_and_collateral() {
        use justdns_filter::DomainSet;
        use justdns_store::TrackerScanRow;

        let candidate = DomainSet::from_rules("ads.test\ntracker.test\n");
        // The user explicitly allows tracker.test, so a candidate hit there is
        // collateral, not a clean win.
        let allow = DomainSet::from_rules("tracker.test\n");
        let resolver = ClientResolver::new(test_clients().view());

        let rows = vec![
            TrackerScanRow {
                client: "10.0.0.1".into(),
                name: "ads.test.".into(),
                blocked: false,
                count: 5,
            },
            // A sub-domain of a candidate rule, on another device.
            TrackerScanRow {
                client: "10.0.0.2".into(),
                name: "sub.ads.test.".into(),
                blocked: false,
                count: 2,
            },
            // Already blocked today: no change, must be skipped.
            TrackerScanRow {
                client: "10.0.0.1".into(),
                name: "ads.test.".into(),
                blocked: true,
                count: 9,
            },
            // An allowed name the candidate would block: collateral.
            TrackerScanRow {
                client: "10.0.0.1".into(),
                name: "tracker.test.".into(),
                blocked: false,
                count: 3,
            },
            // Not on the candidate: ignored.
            TrackerScanRow {
                client: "10.0.0.3".into(),
                name: "example.com.".into(),
                blocked: false,
                count: 4,
            },
        ];

        let out = aggregate_simulation(&rows, &candidate, &allow, &resolver, 24, 2, false);
        assert_eq!(
            out.scanned_queries, 23,
            "every row counts toward the scan total"
        );
        assert_eq!(
            out.would_block_queries, 7,
            "5 + 2 newly blocked; collateral (tracker.test) and already-blocked are excluded"
        );
        assert_eq!(out.affected_domains, 2, "collateral domain not counted");
        assert_eq!(out.affected_devices, 2);
        assert_eq!(out.top_domains[0].name, "ads.test");
        assert_eq!(out.top_domains[0].count, 5);
        assert_eq!(
            out.top_domains[0].rule, "ads.test",
            "a sub-domain is attributed to the parent rule"
        );
        assert_eq!(
            out.collateral.len(),
            1,
            "only the allowed name is collateral"
        );
        assert_eq!(out.collateral[0].name, "tracker.test");
        assert_eq!(out.collateral[0].count, 3);
    }

    #[test]
    fn surveillance_graph_aggregates_and_caps_companies() {
        use justdns_store::TrackerScanRow;

        let resolver = ClientResolver::new(test_clients().view());
        let rows = vec![
            // Two devices reach Google (doubleclick), one of them reaches Amazon.
            TrackerScanRow {
                client: "10.0.0.1".into(),
                name: "doubleclick.net.".into(),
                blocked: false,
                count: 10,
            },
            // A sub-domain still attributes to Google; this device's lookups were
            // blocked.
            TrackerScanRow {
                client: "10.0.0.2".into(),
                name: "ads.doubleclick.net.".into(),
                blocked: true,
                count: 4,
            },
            TrackerScanRow {
                client: "10.0.0.1".into(),
                name: "amazon-adsystem.com.".into(),
                blocked: false,
                count: 3,
            },
            // A name outside the tracker catalogue is ignored entirely.
            TrackerScanRow {
                client: "10.0.0.3".into(),
                name: "example.com.".into(),
                blocked: false,
                count: 99,
            },
        ];

        let graph = build_surveillance_graph(&rows, &resolver, "week".to_string());

        // Google and Amazon are the two companies; only the two devices that
        // reached them appear — the uncatalogued name brings in no device.
        assert_eq!(graph.company_count, 2);
        assert_eq!(graph.device_count, 2);
        assert!(
            graph.nodes.iter().all(|n| n.id != "dev:10.0.0.3"),
            "a device that only hit an uncatalogued name never appears"
        );

        let google = graph
            .nodes
            .iter()
            .find(|n| n.id == "org:Google")
            .expect("a Google company node");
        assert_eq!(google.kind, "company");
        assert_eq!(google.category, "advertising");
        assert_eq!(google.contacts, 14, "both devices' Google contacts sum");

        let google_blocked: u64 = graph
            .links
            .iter()
            .filter(|l| l.target == "org:Google")
            .map(|l| l.blocked)
            .sum();
        assert_eq!(
            google_blocked, 4,
            "only device .2's Google lookups were blocked"
        );
    }

    fn test_state(store: Store) -> AppState {
        let blocker = test_blocker();
        let config = test_config();
        let users = test_users();
        let audit = test_audit();
        static PORT_COUNTER: AtomicU32 = AtomicU32::new(0);
        let rewriter = Arc::new(justdns_rewrite::Rewriter::new());
        let rewrites = test_rewrites_with(rewriter.clone());
        let zones = justzone::ZoneService::load(
            std::env::temp_dir().join(format!(
                "justdns-web-zones-{}-{}.json",
                std::process::id(),
                PORT_COUNTER.fetch_add(1, Ordering::Relaxed)
            )),
            config.clone(),
            rewriter.clone(),
            Arc::new(justdns_zone::Zones::new()),
        );
        let home = home::HomeService::new(
            config.clone(),
            users.clone(),
            audit.clone(),
            rewriter.clone(),
        );
        let port = justport::PortService::load(
            std::env::temp_dir().join(format!(
                "justdns-web-justport-{}-{}.json",
                std::process::id(),
                PORT_COUNTER.fetch_add(1, Ordering::Relaxed)
            )),
            config.clone(),
            rewriter,
            home.clone(),
        );
        let config_for_acme = config.clone();
        AppState {
            store,
            config,
            lists: test_lists(blocker.clone()),
            rewrites,
            clients: test_clients(),
            schedules: test_schedules(),
            cache: DnsCache::new(100),
            upstreams: justdns_dns::router::SharedRouter::new(
                justdns_dns::router::Router::from_config(
                    &justdns_dns::upstream::UpstreamConfig {
                        mode: justdns_dns::upstream::UpstreamMode::Racing,
                        upstreams: Vec::new(),
                        rules: Vec::new(),
                        recursive: None,
                    },
                    Arc::new(std::sync::atomic::AtomicBool::new(false)),
                ),
            ),
            privacy_cache: Arc::default(),
            blocker,
            users,
            sessions: SessionStore::new(justdns_auth::DEFAULT_SESSION_TTL),
            oidc_states: Arc::new(oidc_web::OidcStateStore::new()),
            audit,
            throttle: LoginThrottle::new(),
            peer_auth_throttle: LoginThrottle::new(),
            ip_throttle: LoginThrottle::with_limit(MAX_IP_LOGIN_ATTEMPTS),
            token_throttle: LoginThrottle::with_limit(MAX_TOKEN_FAILURES),
            token_seen: api_tokens::TokenSeen::default(),
            cookie_secure: false,
            certs: None,
            cert_reload: None,
            dot_port: 853,
            doh_port: 8443,
            logs: LogBuffer::new(100),
            status: RuntimeStatus::new("test".into()),
            log_level: LogLevelControl::disabled("normal"),
            metrics_token: None,
            update: Arc::new(UpdateChecker::from_env("v0.0.0-test")),
            ha: Arc::new(ha::Ha::from_env_at(
                &test_ha_dir(),
                "v0.0.0-test",
                justdns_secret::Sealer::ephemeral(),
            )),
            vip: Arc::new(vip::VipManager::new()),
            sealer: justdns_secret::Sealer::ephemeral(),
            reports: test_reports(),
            cluster_update: Arc::new(Mutex::new(ClusterUpdate::default())),
            export_busy: Arc::default(),
            export_starts: Arc::default(),
            peer_seen: Arc::default(),
            geo: None,
            geo_holder: None,
            privacy: privacy_module::PrivacyRuntime::new(),
            forwarder: Arc::new(justdns_dns::forward::Forwarder::new()),
            forward_tests: forwarding::TestLimiter::default(),
            home,
            port,
            zones,
            speed: justspeed::SpeedService::load(std::env::temp_dir().join(format!(
                "justdns-web-justspeed-{}-{}.json",
                std::process::id(),
                PORT_COUNTER.fetch_add(1, Ordering::Relaxed),
            ))),
            connect: test_connect(),
            acme: test_acme(config_for_acme),
            dhcp: justdns_dhcp::DhcpService::load(
                std::env::temp_dir().join(format!(
                    "justdns-web-dhcp-{}-{}.json",
                    std::process::id(),
                    PORT_COUNTER.fetch_add(1, Ordering::Relaxed),
                )),
                std::net::Ipv4Addr::LOCALHOST,
            ),
            remember_key: Arc::new(
                justdns_auth::remember::RememberKey::load_or_create(
                    std::env::temp_dir().join(format!(
                        "justdns-web-remember-{}-{}.key",
                        std::process::id(),
                        PORT_COUNTER.fetch_add(1, Ordering::Relaxed),
                    )),
                )
                .unwrap(),
            ),
            web_https: web_https::WebHttps::new(9443),
            web_port: 8080,
            clock_cache: clock::ClockCache::default(),
        }
    }

    /// A throwaway JustACME service in a unique temp dir.
    fn test_acme(config: ConfigStore) -> Arc<justacme::AcmeService> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "justdns-web-acme-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        justacme::AcmeService::load(
            dir.join("justacme.json"),
            justdns_secret::Sealer::ephemeral(),
            config,
        )
    }

    /// A throwaway JustConnect service in a unique temp dir.
    fn test_connect() -> Arc<connect::ConnectService> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "justdns-web-connect-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        connect::ConnectService::load(
            dir.join("justconnect.json"),
            dir.join("justconnect-secrets.json"),
            dir.join("justconnect-runs.json"),
            justdns_secret::Sealer::ephemeral(),
        )
    }

    fn test_reports() -> ReportStore {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "justdns-web-reports-{}-{}.json",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        ReportStore::load(&path)
    }

    /// A throwaway directory for the HA state. Without one, the HA manager
    /// would write its state file into the working directory (the code default
    /// when no data dir is set) or wherever a stray `JUSTDNS_DATA_DIR` points —
    /// an untracked `ha.json` in the crate directory after every test run.
    fn test_ha_dir() -> std::path::PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "justdns-web-ha-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A router whose data API is already unlocked, plus the `Cookie` header
    /// value that unlocks it: the state carries an admin and a live session for
    /// them. Handler tests that predate the login guard attach this cookie.
    fn app_and_cookie(store: Store) -> (Router, String) {
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let token = state.sessions.create("admin");
        (router(state.clone()), format!("{SESSION_COOKIE}={token}"))
    }

    fn sample(client: Ipv4Addr, name: &str, source: QuerySource) -> QueryEvent {
        QueryEvent {
            transport: None,
            at_ms: 1_700_000_000_000,
            client: IpAddr::V4(client),
            name: name.to_owned(),
            record_type: 1,
            response_code: 0,
            source,
            duration_ms: 5,
            answers: 1,
            addresses: Vec::new(),
            resolver: None,
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: None,
            reason: None,
            trace: None,
        }
    }

    async fn body_of(response: Response) -> String {
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    async fn bytes_of(response: Response) -> Vec<u8> {
        to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec()
    }

    async fn get(store: Store, path: &str) -> Response {
        let (app, cookie) = app_and_cookie(store);
        app.oneshot(
            Request::get(path)
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn history_filters_and_paginates_over_the_durable_log() {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "justdns-web-history-{}-{}.duckdb",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));

        // Persist events to a file-backed log, then reopen so the history reader
        // sees the fully flushed rows — deterministic, with no reliance on the
        // async writer's flush timing.
        {
            let (store, writer) = Store::open(&path, 100).unwrap();
            let at = |at_ms, client, name, source| {
                let mut event = sample(client, name, source);
                event.at_ms = at_ms;
                event
            };
            store.record(at(
                10,
                Ipv4Addr::new(10, 0, 0, 1),
                "a.example",
                QuerySource::Blocked,
            ));
            store.record(at(
                20,
                Ipv4Addr::new(10, 0, 0, 2),
                "b.example",
                QuerySource::Upstream,
            ));
            store.record(at(
                30,
                Ipv4Addr::new(10, 0, 0, 3),
                "c.example",
                QuerySource::Cache,
            ));
            drop(store);
            writer.await.unwrap();
        }
        let (store, _writer) = Store::open(&path, 100).unwrap();

        // Newest-first page of two: c then b, a left for the next page, and a
        // cursor pointing past b.
        let response = get(store.clone(), "/api/queries/history?limit=2").await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = body_of(response).await;
        assert!(body.contains("c.example"), "{body}");
        assert!(body.contains("b.example"), "{body}");
        assert!(
            !body.contains("a.example"),
            "only two on the first page: {body}"
        );
        assert!(
            body.contains("\"nextBefore\""),
            "a full page carries a cursor: {body}"
        );

        // Filter by source — only the blocked entry, and no cursor on the last page.
        let response = get(store.clone(), "/api/queries/history?source=blocked").await;
        let body = body_of(response).await;
        assert!(body.contains("a.example"), "{body}");
        assert!(!body.contains("b.example"), "{body}");
        assert!(
            !body.contains("\"nextBefore\""),
            "a short final page omits the cursor: {body}"
        );

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("duckdb.wal"));
    }

    #[tokio::test]
    async fn privacy_attributes_names_to_companies() {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "justdns-web-privacy-{}-{}.duckdb",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));

        let now = now_ms() as i64;
        {
            let (store, writer) = Store::open(&path, 100).unwrap();
            let at = |at_ms, client, name, source| {
                let mut event = sample(client, name, source);
                event.at_ms = at_ms;
                event
            };
            // Two Google lookups (one blocked), one Meta lookup that got through,
            // and a non-tracker name that must stay unattributed.
            store.record(at(
                now - 1000,
                Ipv4Addr::new(10, 0, 0, 1),
                "ad.doubleclick.net",
                QuerySource::Blocked,
            ));
            store.record(at(
                now - 2000,
                Ipv4Addr::new(10, 0, 0, 1),
                "pagead2.googlesyndication.com",
                QuerySource::Upstream,
            ));
            store.record(at(
                now - 3000,
                Ipv4Addr::new(10, 0, 0, 2),
                "graph.facebook.com",
                QuerySource::Upstream,
            ));
            store.record(at(
                now - 4000,
                Ipv4Addr::new(10, 0, 0, 2),
                "news.example.com",
                QuerySource::Cache,
            ));
            drop(store);
            writer.await.unwrap();
        }
        let (store, _writer) = Store::open(&path, 100).unwrap();

        let response = get(store.clone(), "/api/privacy/trackers?window=day").await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = body_of(response).await;
        assert!(body.contains("Google"), "{body}");
        assert!(body.contains("Meta"), "{body}");
        assert!(
            !body.contains("news.example.com"),
            "a non-tracker name must not be attributed: {body}"
        );
        // Three tracker lookups in all, one of them blocked.
        assert!(body.contains("\"totalContacts\":3"), "{body}");
        assert!(body.contains("\"totalBlocked\":1"), "{body}");
        assert!(body.contains("\"totalAllowed\":2"), "{body}");

        // Two devices, each with its own company.
        assert!(body.contains("10.0.0.1"), "{body}");
        assert!(body.contains("10.0.0.2"), "{body}");

        // The company drill-down keeps the exact domains that were looked up, so
        // the detail view can list them.
        assert!(body.contains("ad.doubleclick.net"), "{body}");
        assert!(body.contains("pagead2.googlesyndication.com"), "{body}");
        assert!(body.contains("graph.facebook.com"), "{body}");
        assert!(body.contains("\"domains\""), "{body}");

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("duckdb.wal"));
    }

    #[tokio::test]
    async fn privacy_block_adds_a_company_or_a_single_domain() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);

        let post = |path: &'static str, json: &'static str| {
            let app = app.clone();
            let cookie = cookie.clone();
            async move {
                app.oneshot(
                    Request::post(path)
                        .header("content-type", "application/json")
                        .header("cookie", &cookie)
                        .body(Body::from(json))
                        .unwrap(),
                )
                .await
                .unwrap()
            }
        };

        // Block a whole company: every catalogue domain for Google is added.
        let res = post("/api/privacy/block", r#"{"org":"Google"}"#).await;
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("\"added\""), "{body}");
        let first_added: u64 = serde_json::from_str::<serde_json::Value>(&body).unwrap()["added"]
            .as_u64()
            .unwrap();
        assert!(first_added >= 2, "Google has several domains: {body}");

        // The block list now holds a known Google domain.
        let res = post("/api/privacy/block", r#"{"org":"Google"}"#).await;
        let body = body_of(res).await;
        assert!(
            body.contains("\"added\":0"),
            "re-block adds nothing: {body}"
        );

        // A single domain can be blocked on its own.
        let res = post(
            "/api/privacy/block",
            r#"{"domain":"telemetry.example.com"}"#,
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        assert!(body_of(res).await.contains("\"added\":1"));

        // An unknown company is a 404, and an empty body is a 400.
        let res = post("/api/privacy/block", r#"{"org":"NoSuchCo"}"#).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let res = post("/api/privacy/block", r#"{}"#).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // A single domain that does not parse as a host is a 400, not a silent 0.
        let res = post("/api/privacy/block", r#"{"domain":"not a host!!"}"#).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // The custom block list ended up with the Google domains.
        let res = app
            .oneshot(
                Request::get("/api/lists")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(body_of(res).await.contains("doubleclick.net"));
    }

    #[tokio::test]
    async fn privacy_block_can_target_one_device() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);

        let post = |path: &'static str, json: &'static str| {
            let app = app.clone();
            let cookie = cookie.clone();
            async move {
                app.oneshot(
                    Request::post(path)
                        .header("content-type", "application/json")
                        .header("cookie", &cookie)
                        .body(Body::from(json))
                        .unwrap(),
                )
                .await
                .unwrap()
            }
        };
        let get = |path: &'static str| {
            let app = app.clone();
            let cookie = cookie.clone();
            async move {
                app.oneshot(
                    Request::get(path)
                        .header("cookie", &cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap()
            }
        };

        // Block a whole company for one device.
        let res = post(
            "/api/privacy/block",
            r#"{"org":"Google","client":"192.168.20.10"}"#,
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        let added =
            serde_json::from_str::<serde_json::Value>(&body_of(res).await).unwrap()["added"]
                .as_u64()
                .unwrap();
        assert!(added >= 2, "Google has several domains");

        // Re-blocking for the same device adds nothing.
        let res = post(
            "/api/privacy/block",
            r#"{"org":"Google","client":"192.168.20.10"}"#,
        )
        .await;
        assert!(body_of(res).await.contains("\"added\":0"));

        // The device now carries the Google domains in its own policy …
        let devices = body_of(get("/api/clients").await).await;
        assert!(devices.contains("192.168.20.10"), "{devices}");
        assert!(devices.contains("doubleclick.net"), "{devices}");

        // … while the global block list was left untouched.
        let lists = body_of(get("/api/lists").await).await;
        assert!(
            !lists.contains("doubleclick.net"),
            "per-device block must not touch the global list: {lists}"
        );
    }

    #[tokio::test]
    async fn responses_carry_browser_hardening_headers() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);

        fn assert_hardening(headers: &HeaderMap, label: &str) {
            assert_eq!(
                headers.get("x-content-type-options").unwrap(),
                "nosniff",
                "{label}"
            );
            assert_eq!(headers.get("x-frame-options").unwrap(), "DENY", "{label}");
            assert_eq!(
                headers.get("referrer-policy").unwrap(),
                "no-referrer",
                "{label}"
            );
            let perms = headers.get("permissions-policy").unwrap().to_str().unwrap();
            // The modern Topics API is gated by `browsing-topics`, not the
            // retired FLoC `interest-cohort`.
            assert!(perms.contains("browsing-topics=()"), "{label}: {perms}");

            let csp = headers
                .get("content-security-policy")
                .unwrap()
                .to_str()
                .unwrap();
            assert!(csp.contains("default-src 'self'"), "{label}: {csp}");
            assert!(csp.contains("frame-ancestors 'none'"), "{label}: {csp}");
            assert!(csp.contains("object-src 'none'"), "{label}: {csp}");
            // The SPA needs inline styles; fonts are self-hosted; scripts stay strict.
            assert!(
                csp.contains("style-src 'self' 'unsafe-inline'"),
                "{label}: {csp}"
            );
            assert!(!csp.contains("fonts.googleapis.com"), "{label}: {csp}");
            assert!(csp.contains("font-src 'self';"), "{label}: {csp}");
            assert!(csp.contains("script-src 'self';"), "{label}: {csp}");
            assert!(
                !csp.contains("script-src 'self' 'unsafe-inline'"),
                "{label}: {csp}"
            );
        }

        // A public, unauthenticated API response carries the hardening headers.
        let public = app
            .clone()
            .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_hardening(public.headers(), "public /api/health");

        // A protected API response (behind the login guard) carries them too, so
        // moving the layer off the merged router would be caught here.
        let protected = app
            .clone()
            .oneshot(
                Request::get("/api/stats")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(protected.status(), StatusCode::OK);
        assert_hardening(protected.headers(), "protected /api/stats");

        // The static SPA fallback (the dashboard document itself) carries them.
        let spa = app
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(spa.status(), StatusCode::OK);
        assert_hardening(spa.headers(), "static /");
    }

    /// Designate a primary that is not this node, so the node under test behaves as
    /// a read-only follower.
    fn make_follower(state: &AppState) {
        let mut settings = state.config.get();
        settings.cluster.primary_node_id = "some-other-node".to_owned();
        state.config.set(settings).unwrap();
        state.ha.set_enabled(true);
        state
            .ha
            .push_test_peer("some-other-node", "http://10.0.0.9:8080");
    }

    /// Support bundle of a three node cluster: primary peer, this node, one
    /// peer down. Returns the files of the ZIP.
    fn cluster_bundle(
        anonymize: bool,
        primary_part: serde_json::Value,
    ) -> (AppState, std::collections::BTreeMap<String, String>) {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        let mut settings = state.config.get();
        settings.cluster.primary_node_id = "peer-primary-0001".to_owned();
        state.config.set(settings).unwrap();
        state.ha.set_enabled(true);
        state
            .ha
            .push_test_peer("peer-primary-0001", "http://10.0.0.9:8080");
        state
            .ha
            .push_test_peer("peer-down-0002", "http://10.0.0.10:8080");
        let bundle = support::bundle::build_with(
            &state,
            support::bundle::Options {
                hours: 1,
                anonymize,
            },
            |peer: &ha::Peer| {
                if peer.url.ends_with("10.0.0.9:8080") {
                    Ok(primary_part.clone())
                } else {
                    Err("connection refused".to_owned())
                }
            },
        )
        .unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bundle.bytes)).unwrap();
        let mut files = std::collections::BTreeMap::new();
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).unwrap();
            let mut text = String::new();
            std::io::Read::read_to_string(&mut file, &mut text).unwrap();
            files.insert(file.name().unwrap().into_owned(), text);
        }
        (state, files)
    }

    fn peer_part_v2() -> serde_json::Value {
        serde_json::json!({
            "partFormat": 2,
            "summary": { "version": "0.56.0-rc9", "nodeName": "nas-2" },
            "journal": {
                "dns": [{ "area": "dns", "action": "upstream", "detail": "nas-2 slow" }],
                "../evil": [{ "x": 1 }]
            },
            "systemLog": "2026-12-05T14:00:00Z  WARN dns: from 192.168.1.77 on nas-2\n",
            "updaterLog": "2026-12-05T14:00:01Z updater idle\n",
            "updater": { "files": { "updater.json": { "ts": "2026-12-05T14:00:01Z" } } },
            "uiErrors": [],
            "aliases": { "hosts": ["nas-2"], "devices": [], "users": [] }
        })
    }

    #[tokio::test]
    async fn support_bundle_has_a_folder_per_node() {
        let (state, files) = cluster_bundle(true, peer_part_v2());
        let manifest: serde_json::Value = serde_json::from_str(&files["manifest.json"]).unwrap();
        assert_eq!(manifest["bundleFormat"], 2);
        let nodes = manifest["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 3);
        // Primary first, then this node, then the follower that is down.
        assert_eq!(nodes[0]["role"], "primary");
        assert_eq!(nodes[0]["nodeId"], "peer-primary-0001");
        assert_eq!(nodes[0]["reachable"], true);
        assert_eq!(nodes[0]["version"], "0.56.0-rc9");
        assert_eq!(nodes[0]["address"], "node-1");
        assert_ne!(nodes[0]["name"], "nas-2", "peer name anonymized");
        assert_eq!(nodes[1]["local"], true);
        assert_eq!(nodes[1]["role"], "follower");
        assert_eq!(nodes[1]["nodeId"], state.ha.node_id());
        assert_eq!(nodes[2]["role"], "follower");
        assert_eq!(nodes[2]["reachable"], false);
        assert!(
            nodes[2]["error"]
                .as_str()
                .unwrap()
                .contains("connection refused")
        );

        let primary = nodes[0]["folder"].as_str().unwrap();
        assert_eq!(primary, "nodes/1-primary-peer-pri");
        let log = &files[&format!("{primary}/logs/system.log")];
        assert!(log.contains("WARN dns"));
        assert!(!log.contains("nas-2") && !log.contains("192.168.1.77"));
        assert!(files.contains_key(&format!("{primary}/journal/dns.jsonl")));
        assert!(files.contains_key(&format!("{primary}/updater/updater.log")));
        assert!(files.contains_key(&format!("{primary}/state/updater.json")));
        assert!(files.contains_key(&format!("{primary}/node.json")));
        assert!(!files.keys().any(|k| k.contains("evil")));

        let local = nodes[1]["folder"].as_str().unwrap();
        assert!(files.contains_key(&format!("{local}/state/settings.json")));
        assert!(files.contains_key(&format!("{local}/logs/system.log")));

        // Down: only the node manifest, with the reason.
        let down = nodes[2]["folder"].as_str().unwrap();
        let in_down: Vec<_> = files.keys().filter(|k| k.starts_with(down)).collect();
        assert_eq!(in_down, vec![&format!("{down}/node.json")]);
        let info: serde_json::Value =
            serde_json::from_str(&files[&format!("{down}/node.json")]).unwrap();
        assert_eq!(info["reachable"], false);
        assert!(!files.keys().any(|k| k.starts_with("queries/")));
    }

    #[tokio::test]
    async fn support_bundle_reads_older_peer_parts() {
        let part = serde_json::json!({
            "summary": { "version": "0.55.0", "nodeName": "nas-2" },
            "journal": {},
            "log": ["2026-12-05T14:00:00Z  INFO old ring line"],
            "uiErrors": []
        });
        let (_, files) = cluster_bundle(false, part);
        let manifest: serde_json::Value = serde_json::from_str(&files["manifest.json"]).unwrap();
        let primary = &manifest["nodes"][0];
        assert_eq!(primary["address"], "http://10.0.0.9:8080");
        assert_eq!(primary["name"], "nas-2");
        let log = &files["nodes/1-primary-peer-pri/logs/system.log"];
        assert!(log.starts_with("# older node version"));
        assert!(log.contains("old ring line"));
    }

    #[tokio::test]
    async fn integration_summary_hides_admin_parts_from_viewers() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let (viewer, _) = state
            .users
            .create_token("admin", "ha", Role::Viewer, 1)
            .unwrap();
        let (admin, _) = state
            .users
            .create_token("admin", "ha-admin", Role::Admin, 1)
            .unwrap();
        let app = router(state.clone());
        let read = |token: String| {
            let app = app.clone();
            async move {
                let res = send(
                    &app,
                    Request::get("/api/integration")
                        .header("authorization", format!("Bearer {token}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await;
                assert_eq!(res.status(), StatusCode::OK);
                let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
                    .await
                    .unwrap();
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
            }
        };
        let seen = read(viewer).await;
        assert_eq!(seen["isPrimary"], true);
        assert_eq!(seen["day"]["total"], 0);
        assert!(seen["problems"].is_u64());
        assert!(seen.get("update").is_none());
        let seen = read(admin).await;
        assert!(seen["update"]["current"].is_string());
        assert_eq!(seen["update"]["clusterRunning"], false);
    }

    #[tokio::test]
    async fn api_tokens_authenticate_and_stay_bounded() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let app = router(state.clone());
        let bearer = |method: Method, path: &str, token: &str| {
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"seconds":60}"#))
                .unwrap()
        };

        // Session alone is not enough: the password is re-checked.
        let res = send(
            &app,
            Request::post("/api/account/tokens")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(r#"{"name":"Home Assistant","role":"viewer"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // Created through the session, shown once.
        let res = send(
            &app,
            Request::post("/api/account/tokens")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(
                    r#"{"name":"Home Assistant","role":"viewer","password":"hunter2hunter2"}"#,
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CREATED);
        let body: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(res.into_body(), 1 << 20)
                .await
                .unwrap(),
        )
        .unwrap();
        let viewer = body["token"].as_str().unwrap().to_owned();
        assert!(viewer.starts_with("jdns_"));
        assert_eq!(state.audit.recent(1)[0].action, "token.create");

        // Reads work, writes above the token role do not.
        assert_eq!(
            send(&app, bearer(Method::GET, "/api/stats", &viewer))
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            send(&app, bearer(Method::POST, "/api/blocking/pause", &viewer))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        // Account and user management stay session-only.
        assert_eq!(
            send(&app, bearer(Method::GET, "/api/account/tokens", &viewer))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(&app, bearer(Method::GET, "/api/users", &viewer))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        // Wrong token: 401.
        assert_eq!(
            send(&app, bearer(Method::GET, "/api/stats", "jdns_nope"))
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );

        // Admin token may pause.
        let (admin_token, info) = state
            .users
            .create_token("admin", "ha-admin", Role::Admin, 1)
            .unwrap();
        assert_eq!(
            send(
                &app,
                bearer(Method::POST, "/api/blocking/pause", &admin_token)
            )
            .await
            .status(),
            StatusCode::OK
        );

        // Follower gate applies to tokens too.
        make_follower(&state);
        assert_eq!(
            send(
                &app,
                bearer(Method::POST, "/api/blocking/resume", &admin_token)
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );
        let mut settings = state.config.get();
        settings.cluster.primary_node_id = String::new();
        state.config.set(settings).unwrap();

        // Revoked: 401.
        state.users.revoke_token("admin", &info.id).unwrap();
        assert_eq!(
            send(&app, bearer(Method::GET, "/api/stats", &admin_token))
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn account_info_counts_own_tokens() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let app = router(state.clone());
        let read = || {
            let app = app.clone();
            let cookie = cookie.clone();
            async move {
                let res = send(
                    &app,
                    Request::get("/api/account")
                        .header("cookie", &cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await;
                assert_eq!(res.status(), StatusCode::OK);
                let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
                    .await
                    .unwrap();
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
            }
        };
        let seen = read().await;
        assert_eq!(seen["username"], "admin");
        assert_eq!(seen["tokenCount"], 0);
        assert_eq!(seen["mfaEnabled"], false);
        state
            .users
            .create_token("admin", "a", Role::Viewer, 1)
            .unwrap();
        state
            .users
            .create_token("admin", "b", Role::Admin, 2)
            .unwrap();
        assert_eq!(read().await["tokenCount"], 2);
    }

    #[tokio::test]
    async fn token_failures_are_throttled() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let app = router(state.clone());
        let mut last = StatusCode::OK;
        for _ in 0..(MAX_TOKEN_FAILURES + 2) {
            last = send(
                &app,
                Request::get("/api/stats")
                    .header("authorization", "Bearer jdns_wrong")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .status();
        }
        assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
        assert!(
            state
                .audit
                .recent(5)
                .iter()
                .any(|e| e.action == "token.auth_failed")
        );
        // A valid token still passes from the locked address (scheme any case).
        let (good, _) = state
            .users
            .create_token("admin", "ha", Role::Viewer, 1)
            .unwrap();
        let ok = send(
            &app,
            Request::get("/api/stats")
                .header("authorization", format!("bearer {good}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .status();
        assert_eq!(ok, StatusCode::OK);
    }

    #[tokio::test]
    async fn node_without_peers_is_writable_despite_stale_primary() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        let mut settings = state.config.get();
        settings.cluster.primary_node_id = "some-other-node".to_owned();
        state.config.set(settings).unwrap();
        assert!(
            cluster_role(&state).is_primary,
            "a removed node must not lock itself out"
        );
    }

    #[tokio::test]
    async fn a_partial_settings_save_keeps_everything_it_did_not_send() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        state
            .config
            .update(|s| {
                s.phishing.enabled = true;
                s.cluster.primary_node_id = "keep-me".into();
            })
            .unwrap();
        let app = router(state.clone());
        let put = |body: &'static str| {
            Request::put("/api/settings")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(body))
                .unwrap()
        };
        let res = send(
            &app,
            put(r#"{"ipv6":true,"cluster":{"primaryNodeId":"","primarySetAtMs":9}}"#),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        let saved = state.config.get();
        assert!(saved.ipv6, "the sent field changed");
        assert!(saved.phishing.enabled, "an unsent protection stays on");
        assert_eq!(
            saved.cluster.primary_node_id, "keep-me",
            "the designation is not changed here"
        );
        let entry = &state.audit.recent(1)[0];
        assert_eq!(entry.action, "settings.update");
        assert_eq!(
            entry.detail.as_deref(),
            Some("ipv6=true"),
            "names only what changed"
        );

        let res = send(&app, put(r#"{"timezone":"Mars/Olympus"}"#)).await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_ne!(state.config.get().timezone, "Mars/Olympus");
    }

    #[test]
    fn changed_settings_fields_names_paths_without_secret_values() {
        let before = Settings::default();
        let mut after = before.clone();
        after.phishing.enabled = true;
        after.notifications.webhook_url = "https://secret.example/hook".into();
        after.backup_sync.last_run_ms = 42;
        let changed = changed_settings_fields(&before, &after);
        assert!(changed.contains(&"phishing.enabled=true".to_owned()));
        assert!(changed.contains(&"notifications.webhookUrl".to_owned()));
        assert!(!changed.iter().any(|f| f.contains("secret")));
        assert!(!changed.iter().any(|f| f.starts_with("backupSync")));
        assert!(changed_settings_fields(&before, &before).is_empty());

        let many: Vec<String> = (0..40).map(|i| format!("field{i}.name")).collect();
        let text = audit_fields(&many);
        assert!(text.chars().count() <= justdns_audit::MAX_FIELD_CHARS);
        assert!(text.ends_with(char::is_numeric), "{text}");
    }

    #[tokio::test]
    async fn restart_is_admin_only_and_a_follower_may_restart_itself() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("viewer", "hunter2hunter2", justdns_auth::Role::Viewer, false)
            .unwrap();
        let admin = cookie_for(&state, "admin");
        let viewer = cookie_for(&state, "viewer");
        make_follower(&state);
        let app = router(state.clone());

        let res = send(
            &app,
            Request::post("/api/restart")
                .header("content-type", "application/json")
                .header("cookie", &viewer)
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        let res = send(
            &app,
            Request::post("/api/restart")
                .header("content-type", "application/json")
                .header("cookie", &admin)
                .body(Body::from(r#"{"nodes":["someone-else"]}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        let res = send(
            &app,
            Request::get("/api/restart")
                .header("cookie", &admin)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn purging_the_query_log_is_admin_only_and_primary_only() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "a.example",
            QuerySource::Cache,
        ));
        let state = test_state(store.clone());
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("viewer", "hunter2hunter2", justdns_auth::Role::Viewer, false)
            .unwrap();
        let admin = cookie_for(&state, "admin");
        let viewer = cookie_for(&state, "viewer");
        let app = router(state.clone());

        let purge = |cookie: String, body: &'static str| {
            let app = app.clone();
            async move {
                send(
                    &app,
                    Request::post("/api/queries/purge")
                        .header("content-type", "application/json")
                        .header("cookie", cookie)
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
            }
        };

        // A viewer may not clear the log.
        let res = purge(viewer, r#"{"keepDays":0}"#).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(store.recent(10).len(), 1, "nothing cleared");

        // Out of range.
        let res = purge(admin.clone(), r#"{"keepDays":4000}"#).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // The admin on the primary clears the whole log.
        let res = purge(admin, r#"{"keepDays":0}"#).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert!(store.recent(10).is_empty(), "the hot view is cleared at once");
    }

    #[tokio::test]
    async fn a_follower_refuses_to_purge_the_query_log() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "a.example",
            QuerySource::Cache,
        ));
        let state = test_state(store.clone());
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let admin = cookie_for(&state, "admin");
        make_follower(&state);
        let app = router(state.clone());

        let res = send(
            &app,
            Request::post("/api/queries/purge")
                .header("content-type", "application/json")
                .header("cookie", &admin)
                .body(Body::from(r#"{"keepDays":0}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(store.recent(10).len(), 1, "a follower clears nothing");
    }

    #[tokio::test]
    async fn a_purge_a_peer_missed_stays_pending_until_it_is_caught_up() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        assert_eq!(state.ha.pending_purge("peer-1"), None);

        state.ha.set_pending_purge("peer-1", 1_000);
        state.ha.set_pending_purge("peer-1", 2_000);
        assert_eq!(state.ha.pending_purge("peer-1"), Some(2_000));
        // An older cutoff never displaces a newer one.
        state.ha.set_pending_purge("peer-1", 500);
        assert_eq!(state.ha.pending_purge("peer-1"), Some(2_000));

        // An acknowledgement for an older cutoff leaves the newer one pending.
        state.ha.clear_pending_purge("peer-1", 1_000);
        assert_eq!(state.ha.pending_purge("peer-1"), Some(2_000));
        state.ha.clear_pending_purge("peer-1", 2_000);
        assert_eq!(state.ha.pending_purge("peer-1"), None);
    }

    #[tokio::test]
    async fn a_changed_ipv6_listener_is_a_pending_restart() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        assert!(restart::pending(&state).is_empty());
        let mut settings = state.config.get();
        settings.listen_ipv6 = !state.status.listen_ipv6();
        state.config.set(settings).unwrap();
        assert_eq!(restart::pending(&state), vec!["listenIpv6"]);
    }

    #[tokio::test]
    async fn follower_blocks_writes_but_allows_reads_ha_and_account() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        make_follower(&state);
        let app = router(state.clone());

        // A config write is refused with a follower hint.
        let res = send(
            &app,
            Request::put("/api/settings")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(r#"{"ipv6":true}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert!(
            body_of(res).await.contains("read-only follower"),
            "follower hint missing"
        );

        // Reads still work — a follower is a full, viewable dashboard.
        let res = send(
            &app,
            Request::get("/api/settings")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        // The HA control plane stays writable (repair / take over a dead primary):
        // taking over as primary from this follower is accepted, not gated. (This
        // is also the failover path.)
        let res = send(
            &app,
            Request::post("/api/ha/primary")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(format!(
                    r#"{{"nodeId":"{}"}}"#,
                    state.ha.node_id()
                )))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
    }

    #[test]
    fn plan_follower_classifies_by_version() {
        assert_eq!(plan_follower(None, "v0.29.0"), NodeUpdatePlan::Unreachable);
        assert_eq!(
            plan_follower(Some("v0.29.0"), "v0.29.0"),
            NodeUpdatePlan::Skip
        );
        assert_eq!(
            plan_follower(Some("v0.28.0"), "v0.29.0"),
            NodeUpdatePlan::Update
        );
        // A node ahead of the target is skipped, never downgraded.
        assert_eq!(
            plan_follower(Some("v0.30.0"), "v0.29.0"),
            NodeUpdatePlan::Skip
        );
    }

    fn hello_with(version: &str, update: Option<ha::HelloUpdate>) -> ha::Hello {
        ha::Hello {
            node_id: "b".into(),
            version: version.into(),
            updater: None,
            now_ms: None,
            update,
        }
    }

    fn report(phase: &str, target: &str, at: u64) -> ha::HelloUpdate {
        ha::HelloUpdate {
            phase: phase.into(),
            target_version: Some(target.into()),
            updated_at_ms: Some(at),
            message: Some(format!("{phase} msg")),
        }
    }

    #[test]
    fn follower_wait_reads_hello_report_and_inbound_contact() {
        let target = "v0.56.0-rc17";
        let t0 = 1_000_000;
        // Zurück unter der Adresse.
        let back = hello_with(target, None);
        assert_eq!(
            judge_follower_wait(Some(&back), None, None, target, None, t0, t0 + 5_000),
            FollowerWait::Back
        );
        // Rollback nach dem Start: sofort abbrechen.
        let rolled = hello_with("v0.56.0-rc16", Some(report("rolled_back", target, t0 + 9)));
        assert_eq!(
            judge_follower_wait(Some(&rolled), None, None, target, Some(5), t0, t0 + 5_000),
            FollowerWait::Failed("rolled_back msg".into())
        );
        // Alter Fehlschlag (gleich wie vor dem Start) zählt nicht.
        let old = hello_with("v0.56.0-rc16", Some(report("failed", target, 5)));
        assert_eq!(
            judge_follower_wait(Some(&old), None, None, target, Some(5), t0, t0 + 5_000),
            FollowerWait::Wait
        );
        // Fehlschlag für eine andere Version zählt nicht.
        let other = hello_with("v0.56.0-rc16", Some(report("failed", "v0.55.0", t0 + 9)));
        assert_eq!(
            judge_follower_wait(Some(&other), None, None, target, None, t0, t0 + 5_000),
            FollowerWait::Wait
        );
        // Laufendes Update: warten.
        let pulling = hello_with("v0.56.0-rc16", Some(report("recreating", target, t0 + 9)));
        assert_eq!(
            judge_follower_wait(Some(&pulling), None, None, target, None, t0, t0 + 5_000),
            FollowerWait::Wait
        );

        // Nicht erreichbar, meldet sich aber mit neuer Version von anderer IP.
        let seen = PeerSeen {
            at_ms: t0 + 70_000,
            since_ms: t0 + 10_000,
            version: target.into(),
            ip: Some("192.168.178.3".parse().unwrap()),
        };
        assert_eq!(
            judge_follower_wait(None, Some(&seen), None, target, None, t0, t0 + 75_000),
            FollowerWait::Moved(Some("192.168.178.3".into()))
        );
        // Erst kurz da: noch auf die Adresse warten.
        assert_eq!(
            judge_follower_wait(None, Some(&seen), None, target, None, t0, t0 + 30_000),
            FollowerWait::Wait
        );
        // Kontakt vor dem Start oder alte Version zählt nicht.
        let early = PeerSeen {
            since_ms: t0 - 1,
            ..seen.clone()
        };
        assert_eq!(
            judge_follower_wait(None, Some(&early), None, target, None, t0, t0 + 75_000),
            FollowerWait::Wait
        );
        let stale = PeerSeen {
            version: "v0.56.0-rc16".into(),
            ..seen.clone()
        };
        assert_eq!(
            judge_follower_wait(None, Some(&stale), None, target, None, t0, t0 + 75_000),
            FollowerWait::Wait
        );
        // Gleiche IP wie die Cluster-Adresse: kein Umzug, weiter warten.
        let same: IpAddr = "192.168.178.3".parse().unwrap();
        assert_eq!(
            judge_follower_wait(None, Some(&seen), Some(same), target, None, t0, t0 + 75_000),
            FollowerWait::Wait
        );
        let old_ip: IpAddr = "192.168.178.2".parse().unwrap();
        assert_eq!(
            judge_follower_wait(
                None,
                Some(&seen),
                Some(old_ip),
                target,
                None,
                t0,
                t0 + 75_000
            ),
            FollowerWait::Moved(Some("192.168.178.3".into()))
        );
        // Kontakt längst abgerissen: nicht als zurück werten.
        assert_eq!(
            judge_follower_wait(None, Some(&seen), None, target, None, t0, t0 + 600_000),
            FollowerWait::Wait
        );
        // Auftrag verworfen (leere Zielversion): sofort abbrechen.
        let rejected = hello_with("v0.56.0-rc16", Some(report("failed", "", t0 + 9)));
        assert_eq!(
            judge_follower_wait(Some(&rejected), None, None, target, None, t0, t0 + 5_000),
            FollowerWait::Failed("failed msg".into())
        );
        assert_eq!(url_ip("http://192.168.178.2:8080"), Some(old_ip));
        assert_eq!(
            url_ip("https://[fd00::2]:8443/x"),
            Some("fd00::2".parse().unwrap())
        );
        assert_eq!(url_ip("http://dns2.lan:8080"), None);
    }

    #[tokio::test]
    async fn peer_contact_records_version_and_address() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        let mut headers = HeaderMap::new();
        headers.insert(header::USER_AGENT, "justdns/v0.56.0-rc17".parse().unwrap());
        let ip: IpAddr = "192.168.178.3".parse().unwrap();
        note_peer_seen(&state, "node-b", &headers, Some(ip));
        let first = peer_seen(&state, "node-b").unwrap();
        assert_eq!(first.version, "v0.56.0-rc17");
        assert_eq!(first.ip, Some(ip));
        note_peer_seen(&state, "node-b", &headers, Some(ip));
        let again = peer_seen(&state, "node-b").unwrap();
        assert_eq!(again.since_ms, first.since_ms);
        note_peer_seen(&state, "", &headers, Some(ip));
        assert!(peer_seen(&state, "").is_none());
    }

    #[test]
    fn precheck_blocks_only_on_problems() {
        let ok = NodeCheck::Done {
            report: update::UpdateCheckReport {
                ok: true,
                warnings: vec!["low disk".to_owned()],
                ..Default::default()
            },
        };
        assert_eq!(precheck_blocker(&ok), None);
        let bad = NodeCheck::Done {
            report: update::UpdateCheckReport {
                ok: false,
                problems: vec!["image not found".to_owned(), "no socket".to_owned()],
                ..Default::default()
            },
        };
        assert_eq!(
            precheck_blocker(&bad).as_deref(),
            Some("image not found; no socket")
        );
        assert!(precheck_blocker(&NodeCheck::NoUpdater).is_some());
        assert_eq!(precheck_blocker(&NodeCheck::Unsupported), None);
        assert_eq!(precheck_blocker(&NodeCheck::Pending), None);
    }

    #[test]
    fn node_check_wire_format() {
        let pending = serde_json::to_value(NodeCheck::Pending).unwrap();
        assert_eq!(pending, serde_json::json!({"state": "pending"}));
        let done: NodeCheck = serde_json::from_value(serde_json::json!({
            "state": "done",
            "report": {"token": "cu1", "ok": true}
        }))
        .unwrap();
        assert!(
            matches!(done, NodeCheck::Done { ref report } if report.ok && report.token == "cu1")
        );
        assert!(check_token_ok("cu1733400000000"));
        assert!(!check_token_ok(""));
        assert!(!check_token_ok("a/b"));
        assert!(!check_token_ok(&"x".repeat(65)));
    }

    #[test]
    fn updater_blocker_reads_hello_state() {
        let ready = ha::HelloUpdater {
            present: true,
            rc: true,
            ..Default::default()
        };
        let no_rc = ha::HelloUpdater {
            present: true,
            rc: false,
            ..Default::default()
        };
        let missing = ha::HelloUpdater {
            present: false,
            rc: false,
            ..Default::default()
        };
        // Older node without updater state: unknown, not blocked.
        assert_eq!(updater_blocker(None, "v0.56.0-rc4"), None);
        assert_eq!(updater_blocker(Some(ready), "v0.56.0-rc4"), None);
        assert_eq!(updater_blocker(Some(missing), "v0.56.0"), Some("noUpdater"));
        assert_eq!(
            updater_blocker(Some(no_rc), "v0.56.0-rc4"),
            Some("updaterNoRc")
        );
        // Stable target needs no rc support.
        assert_eq!(updater_blocker(Some(no_rc), "v0.56.0"), None);
    }

    #[test]
    fn updater_hint_from_follower_refusal() {
        assert_eq!(
            updater_hint_from_error(
                "http status 409: the updater sidecar is not running on this install"
            ),
            Some("noUpdater")
        );
        assert_eq!(
            updater_hint_from_error(
                "http status 409: this node's updater sidecar is too old for pre-release (-rc) versions; refresh"
            ),
            Some("updaterNoRc")
        );
        assert_eq!(updater_hint_from_error("http status 409"), None);
    }

    #[tokio::test]
    async fn cluster_update_is_refused_on_a_follower() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        make_follower(&state);
        let app = router(state.clone());

        let res = send(
            &app,
            Request::post("/api/ha/cluster-update")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(r#"{"password":"hunter2hunter2"}"#))
                .unwrap(),
        )
        .await;
        // A follower is not the primary, so it cannot drive a cluster-wide update.
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            state.cluster_update.lock().unwrap().phase,
            ClusterUpdatePhase::Idle,
            "no run should have been recorded"
        );
    }

    #[tokio::test]
    async fn cluster_update_conflicts_without_an_updater() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        // This node is the primary by default (no primary id set), but the test build
        // has no updater sidecar, so a cluster update cannot start — and nothing is
        // triggered.
        let app = router(state.clone());

        let res = send(
            &app,
            Request::post("/api/ha/cluster-update")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(r#"{"password":"hunter2hunter2"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CONFLICT);
        assert!(
            body_of(res).await.contains("updater sidecar"),
            "expected the updater-absent conflict"
        );
        assert_eq!(
            lock_cluster(&state).phase,
            ClusterUpdatePhase::Idle,
            "no run should have been reserved"
        );
    }

    #[tokio::test]
    async fn primary_node_can_write_and_status_reports_role() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        // Make *this* node the primary.
        let mut settings = state.config.get();
        settings.cluster.primary_node_id = state.ha.node_id();
        state.config.set(settings).unwrap();
        let app = router(state.clone());

        // Status reflects the role.
        let body = body_of(
            send(
                &app,
                Request::get("/api/ha/status")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await,
        )
        .await;
        assert!(body.contains("\"isPrimary\":true"), "{body}");
        assert!(
            body.contains(&format!("\"primaryNodeId\":\"{}\"", state.ha.node_id())),
            "{body}"
        );

        // The primary may write config.
        let res = send(
            &app,
            Request::put("/api/settings")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(r#"{"ipv6":true}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn set_primary_refuses_unknown_node() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let app = router(state.clone());

        // An unknown node id would lock the whole cluster read-only — refuse it.
        let res = send(
            &app,
            Request::post("/api/ha/primary")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(r#"{"nodeId":"ghost-node"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // This node's own id is accepted.
        let res = send(
            &app,
            Request::post("/api/ha/primary")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(format!(
                    r#"{{"nodeId":"{}"}}"#,
                    state.ha.node_id()
                )))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            state.config.get().cluster.primary_node_id,
            state.ha.node_id()
        );
    }

    #[tokio::test]
    async fn node_config_round_trips_on_the_local_node() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let node_id = state.ha.node_id();
        let app = router(state.clone());

        // Set this node's identity fields through the managing endpoint.
        let res = send(
            &app,
            Request::put(format!("/api/ha/nodes/{node_id}/config"))
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(
                    r#"{"instanceName":"Keller-Node","hostname":"dns2.example.org","dotCertId":"","dohCertId":"","serverIpv4":"10.0.0.9","serverIpv6":""}"#,
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);

        // The live settings now carry the node-local fields.
        let settings = state.config.get();
        assert_eq!(settings.instance_name, "Keller-Node");
        assert_eq!(settings.encrypted_dns.hostname, "dns2.example.org");
        assert_eq!(settings.portal.server_ipv4, "10.0.0.9");

        // And reading them back through the endpoint matches.
        let body = body_of(
            send(
                &app,
                Request::get(format!("/api/ha/nodes/{node_id}/config"))
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await,
        )
        .await;
        assert!(body.contains("\"hostname\":\"dns2.example.org\""), "{body}");
        assert!(body.contains("\"serverIpv4\":\"10.0.0.9\""), "{body}");
    }

    #[tokio::test]
    async fn node_config_rejects_an_invalid_server_ip() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let node_id = state.ha.node_id();
        let app = router(state.clone());

        let res = send(
            &app,
            Request::put(format!("/api/ha/nodes/{node_id}/config"))
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(
                    r#"{"instanceName":"Keller-Node","hostname":"","dotCertId":"","dohCertId":"","serverIpv4":"not-an-ip","serverIpv6":""}"#,
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // The bad push left the live settings untouched.
        assert_ne!(state.config.get().instance_name, "Keller-Node");
    }

    /// A router whose `/metrics` endpoint is configured with `token` (or off when
    /// `None`). No session is needed — the endpoint is public and gates itself.
    fn metrics_app(store: Store, token: Option<&str>) -> Router {
        let mut state = test_state(store);
        state.metrics_token = token.map(Arc::from);
        router(state)
    }

    async fn get_metrics(app: Router, authorization: Option<&str>) -> Response {
        let mut request = Request::get("/metrics");
        if let Some(value) = authorization {
            request = request.header("authorization", value);
        }
        app.oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn metrics_is_off_without_a_configured_token() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let response = get_metrics(metrics_app(store, None), Some("Bearer anything")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn metrics_requires_the_right_bearer_token() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let app = metrics_app(store.clone(), Some("s3cr3t-token"));

        // No header at all.
        let response = get_metrics(app.clone(), None).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        // Wrong token.
        let response = get_metrics(app, Some("Bearer nope")).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn metrics_serves_prometheus_text_with_the_token() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "a.example",
            QuerySource::Cache,
        ));
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 2),
            "b.example",
            QuerySource::Upstream,
        ));

        let app = metrics_app(store, Some("s3cr3t-token"));
        let response = get_metrics(app, Some("Bearer s3cr3t-token")).await;
        assert_eq!(response.status(), StatusCode::OK);
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(content_type.contains("version=0.0.4"), "{content_type}");

        let body = body_of(response).await;
        assert!(
            body.contains("# TYPE justdns_queries_total counter"),
            "{body}"
        );
        assert!(body.contains("\njustdns_queries_total 2\n"), "{body}");
        assert!(body.contains("\njustdns_cache_hits_total 1\n"), "{body}");
        assert!(
            body.contains("justdns_dnssec_verdicts_total{verdict=\"secure\"} 0"),
            "{body}"
        );
        assert!(
            body.contains("justdns_listener_up{listener=\"udp\"}"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn metrics_uses_the_token_managed_in_the_config() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        // No env token: the endpoint is driven purely by the UI-managed config
        // token, which starts empty (off) and turns on once set.
        let state = test_state(store);
        assert!(state.metrics_token.is_none());
        let mut settings = state.config.get();
        settings.metrics_token = "ui-managed-token".to_owned();
        state.config.set(settings).unwrap();
        let app = router(state);

        let response = get_metrics(app.clone(), Some("Bearer wrong")).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        let response = get_metrics(app, Some("Bearer ui-managed-token")).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn ha_peer_endpoints_are_closed_by_default() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        // HA is off by default, so the machine-to-machine handshake answers 404 —
        // the sync surface does not exist until the user enables and pairs it.
        // (The enabled+keyed+paired open path and key matching are covered by the
        // ha module's unit tests, which need no live peer.)
        let app = router(state);
        let response = app
            .oneshot(
                Request::get("/api/ha/hello")
                    .header("authorization", "Bearer whatever")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "off ⇒ 404");
    }

    #[tokio::test]
    async fn peer_auth_throttles_repeated_wrong_keys() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        // Open the peer API (enabled + key set) so a wrong token reaches the
        // throttle instead of the closed-API 404.
        state.ha.set_enabled(true);
        state
            .ha
            .set_key(Some("a-sufficiently-long-sync-key".to_owned()));
        let app = router(state);

        // The first MAX_LOGIN_ATTEMPTS wrong tokens are rejected as 401; once the
        // shared budget is spent, further wrong tokens get 429, so the key cannot
        // be brute-forced against the peer API at line rate.
        let mut saw_429 = false;
        for _ in 0..(MAX_LOGIN_ATTEMPTS + 2) {
            let response = app
                .clone()
                .oneshot(
                    Request::get("/api/ha/hello")
                        .header("x-ha-auth", "not-a-valid-token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            if response.status() == StatusCode::TOO_MANY_REQUESTS {
                saw_429 = true;
            } else {
                assert_eq!(
                    response.status(),
                    StatusCode::UNAUTHORIZED,
                    "wrong key is unauthorized until the budget is spent",
                );
            }
        }
        assert!(
            saw_429,
            "a wrong-key flood is eventually throttled with 429"
        );
    }

    #[tokio::test]
    async fn ha_syncs_users_with_mfa_to_a_peer() {
        // Node 1: an admin with MFA enrolled and confirmed.
        let (store1, _w1) = Store::in_memory(100).unwrap();
        let node1 = test_state(store1);
        node1.users.create_admin("admin", "hunter2hunter2").unwrap();
        let secret = justdns_auth::mfa::generate_secret();
        let codes = justdns_auth::mfa::generate_recovery_codes();
        node1.users.begin_mfa("admin", &secret, &codes, None).unwrap();
        node1.users.confirm_mfa("admin").unwrap();

        // The admin, its TOTP secret and all, is emitted as a `user` entry.
        let collections = ha_collections(&node1);
        let entry = collections
            .get("user")
            .and_then(|users| users.get("admin"))
            .expect("the admin is a user collection entry");
        assert_eq!(entry["username"], "admin");
        assert!(
            entry["mfa"]["secret"].is_string(),
            "the TOTP secret travels"
        );
        assert!(entry["mfa"]["confirmed"].as_bool().unwrap());

        // Node 2 starts with its own MFA-less admin of the same name — exactly the
        // reported situation. Applying node 1's merged set adopts the enrolled
        // record, so MFA is now in force on node 2 and node 1's password wins.
        let (store2, _w2) = Store::in_memory(100).unwrap();
        let node2 = test_state(store2);
        node2
            .users
            .create_admin("admin", "node2-local-pass")
            .unwrap();
        assert!(!node2.users.mfa_enabled("admin"), "no MFA on node 2 yet");

        ha_apply(&node2, &collections).unwrap();

        assert!(
            node2.users.mfa_enabled("admin"),
            "MFA propagated from node 1 to node 2"
        );
        assert!(
            node2.users.verify("admin", "hunter2hunter2").is_some(),
            "node 1's password now authenticates on node 2"
        );
        assert!(
            node2.users.verify("admin", "node2-local-pass").is_none(),
            "node 2's old password no longer works after the merge"
        );
    }

    #[tokio::test]
    async fn ha_sync_never_strips_confirmed_mfa_and_both_nodes_converge_on_it() {
        // The reported regression: node A's admin has confirmed MFA, node B's admin
        // (same name) has none, and B's record carries the LATER timestamp — so a
        // plain last-writer-wins hands the win to B and MFA vanishes everywhere.
        let (store_a, _wa) = Store::in_memory(100).unwrap();
        let node_a = test_state(store_a);
        node_a
            .users
            .create_admin("admin", "alpha-pass-1234")
            .unwrap();
        let secret = justdns_auth::mfa::generate_secret();
        let codes = justdns_auth::mfa::generate_recovery_codes();
        node_a.users.begin_mfa("admin", &secret, &codes, None).unwrap();
        node_a.users.confirm_mfa("admin").unwrap();

        let (store_b, _wb) = Store::in_memory(100).unwrap();
        let node_b = test_state(store_b);
        node_b
            .users
            .create_admin("admin", "bravo-pass-1234")
            .unwrap();

        let cols_a = ha_collections(&node_a);
        let cols_b = ha_collections(&node_b);
        // B's admin is the later writer, so the raw merge resolves to B (no MFA).
        let snap_a = ha::SyncSnapshot {
            node_id: "a".into(),
            collections: cols_a.clone(),
            ledger: ha::restamp(&cols_a, &ha::Ledger::new(), "a", 100),
            version: String::new(),
            roster: std::collections::BTreeMap::new(),
            meta: None,
        };
        let snap_b = ha::SyncSnapshot {
            node_id: "b".into(),
            collections: cols_b.clone(),
            ledger: ha::restamp(&cols_b, &ha::Ledger::new(), "b", 200),
            version: String::new(),
            roster: std::collections::BTreeMap::new(),
            meta: None,
        };

        let raw = ha::merge(&snap_a, &snap_b);
        assert!(
            raw.collections["user"]["admin"]["mfa"].is_null(),
            "sanity: raw last-writer-wins would drop MFA (B won)"
        );

        // Reconciliation, run from each node's point of view (local/peer swapped),
        // must restore confirmed MFA — and to the SAME record, so the nodes agree.
        let reconcile = |local: &BTreeMap<String, ha::Collection>,
                         remote: &BTreeMap<String, ha::Collection>| {
            let mut merged = raw.collections.clone();
            ha_reconcile_mfa(&mut merged, local, remote);
            merged
        };
        let from_a = reconcile(&cols_a, &cols_b);
        let from_b = reconcile(&cols_b, &cols_a);

        for merged in [&from_a, &from_b] {
            let admin = &merged["user"]["admin"];
            assert_eq!(admin["mfa"]["secret"], secret, "the TOTP secret is kept");
            assert!(
                admin["mfa"]["confirmed"].as_bool().unwrap(),
                "and confirmed"
            );
            // Non-MFA fields still follow last-writer-wins: B's password remains.
            assert_eq!(
                admin["password_hash"], raw.collections["user"]["admin"]["password_hash"],
                "only MFA is reconciled; the rest stays as the merge decided",
            );
        }
        assert_eq!(
            from_a, from_b,
            "both nodes reconcile to the identical record"
        );

        // Applied on node B, MFA is now actually in force there.
        ha_apply(&node_b, &from_b).unwrap();
        assert!(
            node_b.users.mfa_enabled("admin"),
            "MFA now active on node B"
        );
    }

    #[tokio::test]
    async fn ha_reconcile_leaves_mfa_free_accounts_untouched() {
        // With MFA nowhere, reconciliation must not invent a second factor.
        let (store, _w) = Store::in_memory(100).unwrap();
        let node = test_state(store);
        node.users.create_admin("admin", "plain-pass-1234").unwrap();
        let cols = ha_collections(&node);
        let mut merged = cols.clone();
        ha_reconcile_mfa(&mut merged, &cols, &cols);
        assert!(
            merged["user"]["admin"]["mfa"].is_null(),
            "no MFA is conjured from nothing",
        );
    }

    #[tokio::test]
    async fn ha_apply_without_a_user_collection_leaves_accounts_alone() {
        // A peer that predates user sync sends no `user` collection. Applying such
        // a set must not wipe the node's own accounts.
        let (store, _w) = Store::in_memory(100).unwrap();
        let node = test_state(store);
        node.users.create_admin("admin", "hunter2hunter2").unwrap();
        let mut collections = ha_collections(&node);
        collections.remove("user");
        ha_apply(&node, &collections).unwrap();
        assert!(
            node.users.exists("admin"),
            "accounts survive a userless peer"
        );
    }

    #[tokio::test]
    async fn ha_syncs_api_tokens_apart_from_the_user() {
        let (store_a, _wa) = Store::in_memory(100).unwrap();
        let primary = test_state(store_a);
        primary
            .users
            .create_admin("admin", "hunter2hunter2")
            .unwrap();
        let (secret, info) = primary
            .users
            .create_token("admin", "ha", Role::Viewer, 1)
            .unwrap();
        let cols = ha_collections(&primary);
        // User record as older builds write it; the token on its own key.
        assert!(cols["user"]["admin"].get("tokens").is_none());
        let key = format!("admin/{}", info.id);
        assert!(cols["apiToken"][&key].get("hash").is_some());
        assert!(ha_entity_readable("apiToken", &cols["apiToken"][&key]));

        let (store_b, _wb) = Store::in_memory(100).unwrap();
        let peer = test_state(store_b);
        peer.users.create_admin("admin", "hunter2hunter2").unwrap();
        ha_apply(&peer, &cols).unwrap();
        assert!(peer.users.authenticate_token(&secret).is_some());

        // A newer user record without the token entry (revoke) drops it.
        let mut revoked = cols.clone();
        revoked.remove("apiToken");
        ha_apply(&peer, &revoked).unwrap();
        assert!(peer.users.authenticate_token(&secret).is_none());
    }

    #[tokio::test]
    async fn ha_syncs_the_blocking_pause_across_the_cluster() {
        let (store_a, _wa) = Store::in_memory(100).unwrap();
        let paused = test_state(store_a);
        let (store_b, _wb) = Store::in_memory(100).unwrap();
        let peer = test_state(store_b);

        // Not paused: no entry at all, and applying leaves the peer unpaused.
        let cols = ha_collections(&paused);
        assert!(!cols.contains_key("blockingPause"), "no pause, no entry");
        ha_apply(&peer, &cols).unwrap();
        assert!(peer.config.blocking_pause_until_ms().is_none());

        // A pause armed on one node travels to the peer with the same deadline, so
        // the whole cluster pauses, not just the node the admin clicked.
        let until = paused.config.pause_blocking(600);
        let cols = ha_collections(&paused);
        assert!(
            cols.contains_key("blockingPause"),
            "an active pause is shared"
        );
        ha_apply(&peer, &cols).unwrap();
        assert_eq!(
            peer.config.blocking_pause_until_ms(),
            Some(until),
            "the peer pauses until the same deadline"
        );

        // Resuming on that node drops the entry, so the peer resumes too.
        paused.config.resume_blocking();
        let cols = ha_collections(&paused);
        assert!(
            !cols.contains_key("blockingPause"),
            "resume removes the entry"
        );
        ha_apply(&peer, &cols).unwrap();
        assert!(
            peer.config.blocking_pause_until_ms().is_none(),
            "the peer resumes blocking too"
        );
    }

    #[test]
    fn a_node_at_or_above_the_target_is_never_updated() {
        // Das Cluster-Ziel kann die geprüfte Stufe eines *anderen*, aelteren Nodes
        // sein und damit unter der Version dieses Nodes liegen. Wer schon dort oder
        // darueber steht, wird uebersprungen, nie zurueckgebaut.
        assert_eq!(
            plan_follower(Some("v0.57.3"), "v0.50.0"),
            NodeUpdatePlan::Skip
        );
        assert_eq!(
            plan_follower(Some("v0.50.0"), "v0.50.0"),
            NodeUpdatePlan::Skip
        );
        // Eine Vorabversion muss als "schon darueber" erkannt werden: ueber den
        // reinen Semver-Vergleich fiele sie durch und wuerde zurueckgebaut.
        assert_eq!(
            plan_follower(Some("v0.57.6-rc5"), "v0.50.0"),
            NodeUpdatePlan::Skip
        );
        // Wirklich zurueckliegende Nodes werden aktualisiert.
        assert_eq!(
            plan_follower(Some("v0.42.0"), "v0.50.0"),
            NodeUpdatePlan::Update
        );
        assert_eq!(
            plan_follower(Some("v0.50.0-rc1"), "v0.50.0"),
            NodeUpdatePlan::Update
        );
        // Unlesbare Version: nur ein genauer Treffer gilt als "schon dort".
        assert_eq!(plan_follower(Some("dev"), "v0.50.0"), NodeUpdatePlan::Update);
        assert_eq!(plan_follower(Some("dev"), "dev"), NodeUpdatePlan::Skip);
        assert_eq!(plan_follower(None, "v0.50.0"), NodeUpdatePlan::Unreachable);
    }

    #[tokio::test]
    async fn ha_rejects_a_short_sync_key() {
        let (store, _w) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);
        // The key gates the credential-carrying snapshot, so a short one is refused.
        let short = app
            .clone()
            .oneshot(
                Request::put("/api/ha/key")
                    .header("cookie", &cookie)
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"key":"short"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(short.status(), StatusCode::BAD_REQUEST);

        // Lang genug, aber nur eine Zeichenklasse: die Haertung verlangt zwei.
        let weak = app
            .clone()
            .oneshot(
                Request::put("/api/ha/key")
                    .header("cookie", &cookie)
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"key":"abcdefghijklmnopqrstuvwxyzabcdefgh"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(weak.status(), StatusCode::BAD_REQUEST);

        // A sufficiently long key is accepted.
        let ok = app
            .oneshot(
                Request::put("/api/ha/key")
                    .header("cookie", &cookie)
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"key":"a-long-enough-sync-key-1234567890"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn ha_keeps_instance_name_and_cert_host_node_local() {
        // Node 1 has its own display name and DoT/DoH hostname.
        let (store1, _w1) = Store::in_memory(100).unwrap();
        let node1 = test_state(store1);
        let mut s1 = node1.config.get();
        s1.instance_name = "Node One".into();
        s1.encrypted_dns.hostname = "node1.local".into();
        node1.config.set(s1).unwrap();

        // The synced settings value carries neither the name nor the cert host.
        let collections = ha_collections(&node1);
        let settings = collections
            .get("settings")
            .and_then(|m| m.get("settings"))
            .expect("a settings entry");
        assert_eq!(settings["instanceName"], "");
        assert_eq!(settings["encryptedDns"]["hostname"], "");

        // Node 2 applies node 1's snapshot but keeps its own identity fields — the
        // name and certificate host never cross the sync.
        let (store2, _w2) = Store::in_memory(100).unwrap();
        let node2 = test_state(store2);
        let mut s2 = node2.config.get();
        s2.instance_name = "Node Two".into();
        s2.encrypted_dns.hostname = "node2.local".into();
        node2.config.set(s2).unwrap();
        ha_apply(&node2, &collections).unwrap();
        let got = node2.config.get();
        assert_eq!(got.instance_name, "Node Two");
        assert_eq!(got.encrypted_dns.hostname, "node2.local");
    }

    #[tokio::test]
    async fn ha_shares_the_module_certificate_but_keeps_the_server_ip_local() {
        // Node 1 configures the module web server: the shared fields (certificate and
        // reverse-proxy flag) plus its own node-local server IP.
        let (store1, _w1) = Store::in_memory(100).unwrap();
        let node1 = test_state(store1);
        let mut s1 = node1.config.get();
        s1.portal.behind_reverse_proxy = true;
        s1.portal.cert_id = Some("cert-xyz".into());
        s1.portal.server_ipv4 = "192.168.20.5".into();
        node1.config.set(s1).unwrap();

        // The synced snapshot carries the certificate and the flag, but blanks the
        // node-local server IP.
        let collections = ha_collections(&node1);
        let settings = collections
            .get("settings")
            .and_then(|m| m.get("settings"))
            .expect("a settings entry");
        assert_eq!(settings["portal"]["behindReverseProxy"], true);
        assert_eq!(settings["portal"]["certId"], "cert-xyz");
        assert_eq!(settings["portal"]["serverIpv4"], "");

        // Node 2 has its own server IP. Applying node 1's snapshot adopts the shared
        // certificate and flag, but keeps its own address — each node is reached at
        // its own.
        let (store2, _w2) = Store::in_memory(100).unwrap();
        let node2 = test_state(store2);
        let mut s2 = node2.config.get();
        s2.portal.server_ipv4 = "192.168.20.25".into();
        node2.config.set(s2).unwrap();
        ha_apply(&node2, &collections).unwrap();
        let got = node2.config.get();
        assert!(got.portal.behind_reverse_proxy);
        assert_eq!(got.portal.cert_id.as_deref(), Some("cert-xyz"));
        assert_eq!(got.portal.server_ipv4, "192.168.20.25");
    }

    #[tokio::test]
    async fn ha_module_server_survives_unrelated_settings_change_on_peer() {
        // The module server travels as its own collection entry with an independent
        // timestamp. A peer that changed some *other* setting (so its settings blob
        // is newer and carries a different certificate there) must not repoint this
        // node: `ha_apply` applies the separate entry.
        let (store, _w) = Store::in_memory(100).unwrap();
        let node = test_state(store);
        let mut local = node.config.get();
        local.portal.cert_id = Some("cert-xyz".into());
        local.portal.server_ipv4 = "192.168.20.25".into();
        node.config.set(local).unwrap();

        // An incoming snapshot whose settings blob disagrees but whose own separate
        // entry keeps the selection — the shape a peer produces after an unrelated
        // settings save.
        let mut collections = ha_collections(&node);
        collections
            .get_mut("settings")
            .and_then(|m| m.get_mut("settings"))
            .map(|value| value["portal"]["certId"] = serde_json::Value::Null)
            .expect("a settings entry");

        ha_apply(&node, &collections).unwrap();
        let got = node.config.get();
        assert_eq!(
            got.portal.cert_id.as_deref(),
            Some("cert-xyz"),
            "the separate entry must win over the settings blob"
        );
        assert_eq!(got.portal.server_ipv4, "192.168.20.25");
    }

    #[tokio::test]
    async fn ha_module_server_comes_from_an_old_peers_settings_blob() {
        // Ein Peer, der alt genug ist, den Wert NUR im Settings-Blob zu fuehren
        // (kein eigener Eintrag): Zertifikat und Proxy-Schalter muessen von dort
        // kommen, die eigene Adresse bleibt lokal.
        let (store, _w) = Store::in_memory(100).unwrap();
        let node = test_state(store);
        let mut local = node.config.get();
        local.portal.server_ipv4 = "192.168.20.25".into();
        node.config.set(local).unwrap();

        let mut collections = ha_collections(&node);
        collections.remove("blockPage");
        collections
            .get_mut("settings")
            .and_then(|m| m.get_mut("settings"))
            .map(|value| {
                let settings = value.as_object_mut().expect("a settings object");
                settings.remove("portal");
                settings.insert(
                    "blockPage".to_owned(),
                    serde_json::json!({
                        "enabled": true,
                        "serverIpv4": "10.9.9.9",
                        "certId": "cert-blob",
                        "behindReverseProxy": true
                    }),
                );
            })
            .expect("a settings entry");

        ha_apply(&node, &collections).unwrap();
        let got = node.config.get();
        assert_eq!(got.portal.cert_id.as_deref(), Some("cert-blob"));
        assert!(got.portal.behind_reverse_proxy);
        assert_eq!(got.portal.server_ipv4, "192.168.20.25");
    }

    #[tokio::test]
    async fn ha_module_server_comes_from_an_old_peers_block_page_entry() {
        // Ein aelterer Peer kennt nur "blockPage": Zertifikat und Proxy-Schalter
        // muessen daraus uebernommen werden, die eigene Adresse bleibt lokal.
        let (store, _w) = Store::in_memory(100).unwrap();
        let node = test_state(store);
        let mut local = node.config.get();
        local.portal.server_ipv4 = "192.168.20.25".into();
        node.config.set(local).unwrap();

        let mut collections = ha_collections(&node);
        collections
            .get_mut("settings")
            .and_then(|m| m.get_mut("settings"))
            .map(|value| {
                let settings = value.as_object_mut().expect("a settings object");
                settings.remove("portal");
                settings.insert(
                    "blockPage".to_owned(),
                    serde_json::json!({
                        "enabled": true,
                        "serverIpv4": "10.9.9.9",
                        "certId": "cert-old",
                        "behindReverseProxy": true,
                        "title": "Gesperrt"
                    }),
                );
            })
            .expect("a settings entry");
        if let Some(entities) = collections.get_mut("blockPage") {
            for entry in entities.values_mut() {
                *entry = serde_json::json!({
                    "certId": "cert-old",
                    "behindReverseProxy": true
                });
            }
        }

        ha_apply(&node, &collections).unwrap();
        let got = node.config.get();
        assert_eq!(got.portal.cert_id.as_deref(), Some("cert-old"));
        assert!(got.portal.behind_reverse_proxy);
        assert_eq!(
            got.portal.server_ipv4, "192.168.20.25",
            "die eigene Adresse bleibt node-lokal"
        );
    }

    #[tokio::test]
    async fn ha_primary_survives_unrelated_settings_change_on_peer() {
        // The chosen primary travels as its own "cluster" entry with an independent
        // timestamp. A peer that changed some *other* setting (so its settings blob
        // is newer and happens to carry an empty primary) must not clear this node's
        // primary designation: `ha_apply` applies the separate "cluster" entry.
        let (store, _w) = Store::in_memory(100).unwrap();
        let node = test_state(store);
        let mut local = node.config.get();
        local.cluster.primary_node_id = "primary-node-xyz".into();
        node.config.set(local).unwrap();

        // An incoming snapshot whose settings blob disagrees (primary cleared) but
        // whose own "cluster" entry keeps it — the shape a peer produces after an
        // unrelated settings save.
        let mut collections = ha_collections(&node);
        collections
            .get_mut("settings")
            .and_then(|m| m.get_mut("settings"))
            .map(|value| {
                value["cluster"]["primaryNodeId"] = serde_json::Value::String(String::new())
            })
            .expect("a settings entry");

        ha_apply(&node, &collections).unwrap();
        assert_eq!(
            node.config.get().cluster.primary_node_id,
            "primary-node-xyz",
            "the separate cluster entry must win over the settings blob"
        );
    }

    #[tokio::test]
    async fn ha_primary_falls_back_to_settings_blob_for_old_peer() {
        // A peer too old to emit a separate "cluster" entry carries the primary only
        // inside its settings blob. `ha_apply` must still adopt it from there.
        let (store, _w) = Store::in_memory(100).unwrap();
        let node = test_state(store);

        let mut collections = ha_collections(&node);
        collections.remove("cluster");
        collections
            .get_mut("settings")
            .and_then(|m| m.get_mut("settings"))
            .map(|value| {
                value["cluster"]["primaryNodeId"] =
                    serde_json::Value::String("primary-from-blob".into())
            })
            .expect("a settings entry");

        ha_apply(&node, &collections).unwrap();
        assert_eq!(
            node.config.get().cluster.primary_node_id,
            "primary-from-blob"
        );
    }

    /// A sync snapshot for a node id, with its collections stamped at `stamp`.
    fn snap_at(
        node_id: &str,
        cols: &BTreeMap<String, ha::Collection>,
        stamp: u64,
    ) -> ha::SyncSnapshot {
        ha::SyncSnapshot {
            node_id: node_id.into(),
            collections: cols.clone(),
            ledger: ha::restamp(cols, &ha::Ledger::new(), node_id, stamp),
            version: String::new(),
            roster: std::collections::BTreeMap::new(),
            meta: None,
        }
    }

    #[tokio::test]
    async fn authoritative_primary_follower_mirrors_and_cannot_be_clobbered() {
        // The regression class: a follower whose config is out of date (protections
        // off, no primary learned yet) saved something else, got the newer stamp, and
        // cleared settings cluster-wide. With a primary designated, the primary is
        // authoritative: the follower mirrors it, and the follower's stale config can
        // never win — regardless of stamps.
        let (store_a, _wa) = Store::in_memory(100).unwrap();
        let node_a = test_state(store_a);
        let mut a = node_a.config.get();
        a.cluster.primary_node_id = "a".into();
        a.cluster.primary_set_at_ms = 500;
        a.phishing.enabled = true;
        a.phishing.nrd_enabled = true;
        a.modules.privacy.enabled = true;
        node_a.config.set(a).unwrap();

        // Follower: no primary learned yet, every protection off (defaults).
        let (store_b, _wb) = Store::in_memory(100).unwrap();
        let node_b = test_state(store_b);

        let cols_a = ha_collections(&node_a);
        let cols_b = ha_collections(&node_b);
        let snap_a = snap_at("a", &cols_a, 100); // primary, OLDER stamp
        let snap_b = snap_at("b", &cols_b, 999); // follower, NEWER stamp (its unrelated save)

        // From the follower's view it adopts the primary wholesale, even though its own
        // stamp is newer.
        let from_b = merge_config(&snap_b, &snap_a);
        assert_eq!(
            from_b.collections, cols_a,
            "the follower mirrors the primary's whole config"
        );
        assert_eq!(
            from_b.collections["settings"]["settings"]["phishing"]["enabled"],
            true
        );
        assert_eq!(
            from_b.collections["settings"]["settings"]["phishing"]["nrdEnabled"],
            true
        );
        assert_eq!(
            from_b.collections["settings"]["settings"]["modules"]["privacy"]["enabled"],
            true
        );
        assert_eq!(
            from_b.collections["cluster"]["cluster"]["primaryNodeId"],
            "a"
        );

        // From the primary's view the follower's newer, protections-off config must not
        // touch it.
        let from_a = merge_config(&snap_a, &snap_b);
        assert_eq!(
            from_a.collections, cols_a,
            "the primary keeps its own config; a follower never clobbers it"
        );
        assert_eq!(
            from_a.collections["settings"]["settings"]["phishing"]["enabled"], true,
            "the follower's stale off cannot clear the primary's protection"
        );
    }

    #[tokio::test]
    async fn applying_peer_settings_is_audited_with_the_changed_fields() {
        let (store_a, _wa) = Store::in_memory(100).unwrap();
        let node_a = test_state(store_a);
        node_a.config.update(|s| s.phishing.enabled = true).unwrap();
        let (store_b, _wb) = Store::in_memory(100).unwrap();
        let node_b = test_state(store_b);

        let cols_a = ha_collections(&node_a);
        ha_apply(&node_b, &cols_a).unwrap();
        let entry = node_b
            .audit
            .recent(10)
            .into_iter()
            .find(|e| e.action == "settings.sync")
            .expect("a taken-over settings change is audited");
        assert_eq!(entry.actor, "ha:cluster");
        assert!(entry.detail.unwrap().contains("phishing.enabled=true"));

        // The same state again changes nothing and adds no entry.
        let before = node_b.audit.len();
        ha_apply(&node_b, &cols_a).unwrap();
        assert_eq!(node_b.audit.len(), before);
    }

    #[tokio::test]
    async fn primary_that_lost_its_designation_relearns_it_from_follower() {
        // Primary "a" has no designation locally (lost), follower "b" still names "a".
        let (store_a, _wa) = Store::in_memory(100).unwrap();
        let node_a = test_state(store_a);
        let (store_b, _wb) = Store::in_memory(100).unwrap();
        let node_b = test_state(store_b);
        let mut b = node_b.config.get();
        b.cluster.primary_node_id = "a".into();
        b.cluster.primary_set_at_ms = 500;
        node_b.config.set(b).unwrap();

        let snap_a = snap_at("a", &ha_collections(&node_a), 900);
        let snap_b = snap_at("b", &ha_collections(&node_b), 100);

        let from_a = merge_config(&snap_a, &snap_b);
        assert_eq!(
            from_a.collections["cluster"]["cluster"]["primaryNodeId"],
            "a"
        );
        let from_b = merge_config(&snap_b, &snap_a);
        assert_eq!(
            from_b.collections["cluster"]["cluster"]["primaryNodeId"], "a",
            "the follower keeps the designation instead of mirroring the empty one"
        );
    }

    fn linked_node() -> AppState {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        let link = CertLink {
            cert_id: Some("wild".into()),
            acme_order_id: None,
        };
        state
            .rewrites
            .set_many_with(
                &["nas.example.com".into()],
                &["10.0.0.5".into()],
                &[],
                Some(&link),
            )
            .unwrap();
        let zone: justdns_zone::Zone = serde_json::from_value(serde_json::json!({
            "name": "home.example.com",
            "records": [{"label": "nas", "ips": ["10.0.0.6"], "acmeOrderId": "o1"}]
        }))
        .unwrap();
        state.zones.replace(vec![zone]).unwrap();
        state
    }

    #[tokio::test]
    async fn cert_links_sync_in_their_own_collection() {
        let node1 = linked_node();
        let cols = ha_collections(&node1);
        let rewrite = &cols["rewrite"]["nas.example.com"];
        assert!(
            rewrite.get("certId").is_none(),
            "entity as an older node exports it"
        );
        let zone = &cols["zone"]["home.example.com"];
        assert!(zone["records"][0].get("acmeOrderId").is_none());
        assert_eq!(
            cols["certLink"]["rewrite/nas.example.com"]["certId"],
            "wild"
        );
        assert_eq!(
            cols["certLink"]["zone/home.example.com/nas"]["acmeOrderId"],
            "o1"
        );

        let (store2, _w2) = Store::in_memory(100).unwrap();
        let node2 = test_state(store2);
        ha_apply(&node2, &cols).unwrap();
        let rewrite = node2.rewrites.snapshot().remove(0);
        assert_eq!(rewrite.cert.cert_id.as_deref(), Some("wild"));
        let zone = node2.zones.snapshot().remove(0);
        assert_eq!(zone.records[0].cert.acme_order_id.as_deref(), Some("o1"));

        // Link removed: the entry goes, so does the link on the peer.
        let mut cols = cols;
        cols.remove("certLink");
        ha_apply(&node2, &cols).unwrap();
        assert!(node2.rewrites.snapshot()[0].cert.is_empty());
        assert!(node2.zones.snapshot()[0].records[0].cert.is_empty());
    }

    #[tokio::test]
    async fn upgraded_node_adopts_passed_through_cert_links() {
        let peer = linked_node();
        let (cols, ledger) = ha_refresh(&peer);
        let remote = ha::SyncSnapshot {
            node_id: peer.ha.node_id(),
            collections: cols.clone(),
            ledger: ledger.clone(),
            version: String::new(),
            roster: BTreeMap::new(),
            meta: None,
        };

        // Older node after sync: entities in its stores, links held as foreign.
        let (store, _writer) = Store::in_memory(100).unwrap();
        let node = test_state(store);
        let mut stores = cols.clone();
        let links = stores.remove("certLink").unwrap();
        ha_apply(&node, &stores).unwrap();
        node.ha
            .set_foreign(BTreeMap::from([("certLink".to_owned(), links)]));
        node.ha.set_ledger(ledger);

        // Upgraded: first sync must move the links into the stores.
        sync_peer_config(&node, &remote).unwrap();
        assert_eq!(
            node.rewrites.snapshot()[0].cert.cert_id.as_deref(),
            Some("wild")
        );
        assert_eq!(
            node.zones.snapshot()[0].records[0].cert.acme_order_id.as_deref(),
            Some("o1")
        );
        let (after, _) = ha_refresh(&node);
        assert!(
            after["certLink"].contains_key("rewrite/nas.example.com"),
            "not tombstoned"
        );
    }

    #[tokio::test]
    async fn failed_apply_after_upgrade_keeps_adopted_entities_foreign() {
        let peer = linked_node();
        let (cols, ledger) = ha_refresh(&peer);
        let remote = ha::SyncSnapshot {
            node_id: peer.ha.node_id(),
            collections: cols.clone(),
            ledger: ledger.clone(),
            version: String::new(),
            roster: BTreeMap::new(),
            meta: None,
        };
        let (store, _writer) = Store::in_memory(100).unwrap();
        let node = test_state(store);
        let mut stores = cols.clone();
        let links = stores.remove("certLink").unwrap();
        ha_apply(&node, &stores).unwrap();
        node.ha
            .set_foreign(BTreeMap::from([("certLink".to_owned(), links)]));
        node.ha.set_ledger(ledger);

        // Upgraded, but the apply fails (store write error).
        HA_APPLY_FAIL.with(|fail| fail.set(true));
        let result = sync_peer_config(&node, &remote);
        HA_APPLY_FAIL.with(|fail| fail.set(false));
        assert!(result.is_err());
        assert!(
            node.ha.foreign()["certLink"].contains_key("rewrite/nas.example.com"),
            "still passed through"
        );
        let (after, ledger) = ha_refresh(&node);
        assert!(after["certLink"].contains_key("rewrite/nas.example.com"));
        assert!(
            !ledger["certLink/rewrite/nas.example.com"].deleted,
            "not tombstoned"
        );

        // Next cycle adopts.
        sync_peer_config(&node, &remote).unwrap();
        assert_eq!(
            node.rewrites.snapshot()[0].cert.cert_id.as_deref(),
            Some("wild")
        );
        assert!(!node.ha.foreign().contains_key("certLink"));
    }

    #[tokio::test]
    async fn failed_apply_keeps_entities_that_became_unreadable() {
        let node = linked_node();
        let (cols, ledger) = ha_refresh(&node);
        node.ha.set_ledger(ledger.clone());

        // A newer peer edits the zone with a record this build cannot read.
        let mut theirs = cols.clone();
        theirs.get_mut("zone").unwrap().insert(
            "home.example.com".into(),
            serde_json::json!({"name": "home.example.com", "records": [{"label": "nas", "kind": "future"}]}),
        );
        let remote = ha::SyncSnapshot {
            node_id: "peer".into(),
            ledger: ha::restamp(&theirs, &ledger, "peer", now_ms() + 60_000),
            collections: theirs,
            version: String::new(),
            roster: BTreeMap::new(),
            meta: None,
        };

        // Zones are replaced, then a later store write fails.
        HA_APPLY_FAIL.with(|fail| fail.set(true));
        let result = sync_peer_config(&node, &remote);
        HA_APPLY_FAIL.with(|fail| fail.set(false));
        assert!(result.is_err());
        assert!(node.zones.snapshot().is_empty(), "store already replaced");
        let (after, ledger) = ha_refresh(&node);
        assert!(
            after["zone"].contains_key("home.example.com"),
            "passed through"
        );
        assert!(!ledger["zone/home.example.com"].deleted, "not tombstoned");
    }

    #[test]
    fn cert_links_follow_their_target() {
        let mut merged: BTreeMap<String, ha::Collection> = BTreeMap::new();
        let link = serde_json::json!({"certId": "wild"});
        merged.entry("rewrite".into()).or_default().insert(
            "a.example.com".into(),
            serde_json::json!({"name": "a.example.com", "ips": ["10.0.0.1"]}),
        );
        merged.entry("zone".into()).or_default().insert(
            "z.example.com".into(),
            serde_json::json!({"name": "z.example.com", "records": [{"label": "nas", "kind": "future"}]}),
        );
        let links = merged.entry("certLink".into()).or_default();
        links.insert("rewrite/a.example.com".into(), link.clone());
        links.insert("rewrite/gone.example.com".into(), link.clone());
        links.insert("zone/z.example.com/nas".into(), link.clone());

        let (mut readable, mut foreign) = ha_split_foreign(&merged);
        assert!(foreign["zone"].contains_key("z.example.com"));
        ha_route_cert_links(&mut merged, &mut readable, &mut foreign);
        assert!(readable["certLink"].contains_key("rewrite/a.example.com"));
        assert!(
            foreign["certLink"].contains_key("zone/z.example.com/nas"),
            "link of a foreign zone passes through"
        );
        assert!(
            !merged["certLink"].contains_key("rewrite/gone.example.com"),
            "orphan dropped from the merge"
        );
        assert!(!readable["certLink"].contains_key("rewrite/gone.example.com"));
    }

    #[tokio::test]
    async fn older_node_edit_keeps_cert_links() {
        let node = linked_node();
        let mut cols = ha_collections(&node);
        // Older node: no idea of certLink, passes it through as foreign, and
        // spreads its own edit of the rewrite without cert fields.
        let (readable, foreign) = {
            let mut known = cols.clone();
            let unknown = known.remove("certLink").unwrap();
            (known, BTreeMap::from([("certLink".to_owned(), unknown)]))
        };
        let mut edited = readable;
        edited.get_mut("rewrite").unwrap().insert(
            "nas.example.com".into(),
            serde_json::json!({"name": "nas.example.com", "ips": ["10.0.0.9"]}),
        );
        for (name, entities) in foreign {
            edited.entry(name).or_default().extend(entities);
        }
        cols = edited;

        let (readable, foreign) = ha_split_foreign(&cols);
        assert!(foreign.is_empty(), "certLink is readable here");
        ha_apply(&node, &readable).unwrap();
        let rewrite = node.rewrites.snapshot().remove(0);
        assert_eq!(
            rewrite.ips,
            vec!["10.0.0.9".parse::<std::net::IpAddr>().unwrap()]
        );
        assert_eq!(
            rewrite.cert.cert_id.as_deref(),
            Some("wild"),
            "link survives"
        );
    }

    #[tokio::test]
    async fn unreadable_entities_pass_through_instead_of_being_deleted() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        let mut merged = ha_collections(&state);
        merged
            .entry("futureThing".into())
            .or_default()
            .insert("x".into(), serde_json::json!({"v": 1}));
        merged.entry("rewrite".into()).or_default().insert(
            "bad".into(),
            serde_json::json!({"names": "not-a-list", "unexpected": true}),
        );
        let (readable, foreign) = ha_split_foreign(&merged);
        assert!(
            foreign["futureThing"].contains_key("x"),
            "unknown collection kept aside"
        );
        assert!(
            foreign["rewrite"].contains_key("bad"),
            "unparseable entity kept aside"
        );
        assert!(!readable.contains_key("futureThing"));
        assert!(
            readable.contains_key("settings"),
            "readable config still applies"
        );

        state.ha.set_foreign(foreign);
        let exported = ha_collections(&state);
        assert_eq!(exported["futureThing"]["x"], serde_json::json!({"v": 1}));
        let ledger = ha::restamp(&exported, &ha::Ledger::new(), "me", 5);
        assert!(
            !ledger["futureThing/x"].deleted,
            "the next refresh does not turn it into a deletion"
        );
    }

    #[tokio::test]
    async fn every_synced_collection_is_known_and_readable() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state.config.pause_blocking(60);
        for (name, entities) in ha_collections(&state) {
            assert!(
                HA_KNOWN_COLLECTIONS.contains(&name.as_str()),
                "{name} is synced but missing from HA_KNOWN_COLLECTIONS"
            );
            for (id, value) in entities {
                assert!(
                    ha_entity_readable(&name, &value),
                    "{name}/{id} does not read back"
                );
            }
        }
    }

    #[tokio::test]
    async fn only_one_node_backs_up_without_a_main_node() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.ha.set_enabled(true);
        let me = state.ha.node_id();
        state.ha.push_test_peer("0000-lowest", "http://low");
        assert!(
            !runs_cluster_backup(&state),
            "a lower id elsewhere backs up"
        );
        state.ha.disconnect("0000-lowest");
        state.ha.push_test_peer(&format!("{me}-z"), "http://high");
        assert!(runs_cluster_backup(&state), "this node has the lowest id");
    }

    #[test]
    fn equal_designation_stamps_resolve_the_same_way_on_both_sides() {
        let a = Cluster {
            primary_node_id: "a".into(),
            primary_set_at_ms: 7,
            ..Default::default()
        };
        let b = Cluster {
            primary_node_id: "b".into(),
            primary_set_at_ms: 7,
            ..Default::default()
        };
        assert_ne!(
            remote_designation_wins(&a, &b),
            remote_designation_wins(&b, &a),
            "both nodes must pick the same winner instead of swapping every cycle"
        );
    }

    #[tokio::test]
    async fn a_removed_primary_frees_the_remaining_nodes() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        let mut settings = state.config.get();
        settings.cluster.primary_node_id = "gone".into();
        settings.cluster.primary_set_at_ms = 10;
        state.config.set(settings).unwrap();
        state.ha.set_enabled(true);
        state.ha.push_test_peer("gone", "http://gone");
        state.ha.push_test_peer("other", "http://other");
        assert!(
            !cluster_role(&state).is_primary,
            "follower while the primary is a member"
        );

        state.ha.disconnect("gone");
        assert!(
            cluster_role(&state).is_primary,
            "a tombstoned primary cannot lock the rest"
        );
        ha_clear_removed_primary(&state);
        let cluster = state.config.get().cluster;
        assert!(cluster.primary_node_id.is_empty());
        assert!(
            cluster.primary_set_at_ms > 10,
            "the clearing is newer, so it spreads"
        );
    }

    #[tokio::test]
    async fn consumed_recovery_codes_survive_the_mirror() {
        let (store_a, _wa) = Store::in_memory(100).unwrap();
        let primary = test_state(store_a);
        primary
            .users
            .create_admin("admin", "primary-password")
            .unwrap();
        let (store_b, _wb) = Store::in_memory(100).unwrap();
        let follower = test_state(store_b);
        follower
            .users
            .create_admin("admin", "follower-password")
            .unwrap();
        for node in [&primary, &follower] {
            let mut settings = node.config.get();
            settings.cluster.primary_node_id = "a".into();
            settings.cluster.primary_set_at_ms = 5;
            node.config.set(settings).unwrap();
        }

        let with_codes = |cols: &mut BTreeMap<String, ha::Collection>, codes: &[&str]| {
            cols.get_mut("user").unwrap().get_mut("admin").unwrap()["mfa"] =
                serde_json::json!({"secret": "s", "confirmed": true, "recovery": codes});
        };
        let mut cols_a = ha_collections(&primary);
        with_codes(&mut cols_a, &["h1", "h2", "h3"]);
        let mut cols_b = ha_collections(&follower);
        with_codes(&mut cols_b, &["h1", "h3"]); // h2 used on the follower
        let snap_a = snap_at("a", &cols_a, 100);
        let snap_b = snap_at("b", &cols_b, 900);

        let on_follower = merge_config(&snap_b, &snap_a);
        let admin = &on_follower.collections["user"]["admin"];
        assert_eq!(
            admin["password_hash"], cols_a["user"]["admin"]["password_hash"],
            "the account itself still follows the main node"
        );
        assert_eq!(
            admin["mfa"]["recovery"],
            serde_json::json!(["h1", "h3"]),
            "a recovery code used on the follower stays used"
        );
        let on_primary = merge_config(&snap_a, &snap_b);
        assert_eq!(
            on_primary.collections["user"]["admin"]["mfa"]["recovery"],
            serde_json::json!(["h1", "h3"]),
            "the used code is gone on the main node too"
        );
        assert_eq!(
            on_follower.collections["settings"], snap_a.collections["settings"],
            "admin config still mirrors the primary"
        );
    }

    #[tokio::test]
    async fn no_primary_still_last_writer_wins() {
        // Without a designated primary the cluster stays writable everywhere and syncs
        // by last-writer-wins, exactly as before a primary is chosen. This is why
        // designating a primary is the actual fix for the self-clearing settings.
        let (store_a, _wa) = Store::in_memory(100).unwrap();
        let node_a = test_state(store_a);
        let mut a = node_a.config.get();
        a.phishing.enabled = true; // on, but no primary designated
        node_a.config.set(a).unwrap();

        let (store_b, _wb) = Store::in_memory(100).unwrap();
        let node_b = test_state(store_b); // phishing off, no primary

        let cols_a = ha_collections(&node_a);
        let cols_b = ha_collections(&node_b);
        let snap_a = snap_at("a", &cols_a, 100);
        let snap_b = snap_at("b", &cols_b, 999); // newer

        let from_a = merge_config(&snap_a, &snap_b);
        assert_eq!(
            from_a.collections["settings"]["settings"]["phishing"]["enabled"], false,
            "with no designated primary, the newer write still wins"
        );
    }

    #[tokio::test]
    async fn stats_counts_recorded_queries() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "a.example",
            QuerySource::Cache,
        ));
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 2),
            "b.example",
            QuerySource::Upstream,
        ));

        let response = get(store, "/api/stats").await;
        assert_eq!(response.status(), StatusCode::OK);

        let body = body_of(response).await;
        assert!(body.contains("\"total\":2"), "{body}");
        assert!(body.contains("\"cache_hits\":1"), "{body}");
        assert!(body.contains("\"active_clients\":2"), "{body}");
        assert!(body.contains("\"blocked\":0"), "{body}");
    }

    #[tokio::test]
    async fn top_domains_ranks_a_single_clients_lookups() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let client = Ipv4Addr::new(10, 0, 0, 1);
        store.record(sample(client, "news.example.", QuerySource::Upstream));
        store.record(sample(client, "news.example.", QuerySource::Cache));
        store.record(sample(client, "ads.example.", QuerySource::Upstream));
        // Another client's lookup must not appear in .1's ranking.
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 2),
            "other.example.",
            QuerySource::Upstream,
        ));

        let response = get(store, "/api/stats/top-domains?client=10.0.0.1").await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = body_of(response).await;
        assert!(body.contains("\"domain\":\"news.example.\""), "{body}");
        assert!(body.contains("\"count\":2"), "{body}");
        assert!(body.contains("ads.example."), "{body}");
        assert!(
            !body.contains("other.example."),
            "other client leaked: {body}"
        );
    }

    #[tokio::test]
    async fn top_domains_unknown_client_is_empty() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "news.example.",
            QuerySource::Upstream,
        ));
        // A never-seen client (and a missing/garbled one) yields an empty list.
        let response = get(store, "/api/stats/top-domains?client=10.0.0.9").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body_of(response).await, "[]");
    }

    #[test]
    fn gzip_only_when_accepted() {
        let with = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::ACCEPT_ENCODING, value.parse().unwrap());
            accepts_gzip(&headers)
        };
        assert!(with("gzip, deflate, br"));
        assert!(with("br;q=1.0, GZIP;q=0.5"));
        assert!(with("*"));
        assert!(!with("br"));
        assert!(!with("gzip;q=0"));
        assert!(!with("gzip;q=0, *"));
        assert!(with("br;q=0, *"));
        assert!(!accepts_gzip(&HeaderMap::new()));
    }

    #[test]
    fn gzipped_asset_round_trips() {
        use std::io::Read as _;
        let data = "const x = 1;\n".repeat(500);
        let body = gzipped_asset("test/round-trip.js", data.as_bytes()).unwrap();
        assert!(body.len() < data.len());
        let mut out = String::new();
        flate2::read::GzDecoder::new(&body[..])
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(out, data);
        // Zweiter Aufruf aus dem Cache, gleicher Inhalt.
        assert_eq!(
            gzipped_asset("test/round-trip.js", data.as_bytes()).unwrap(),
            body
        );
    }

    #[tokio::test]
    async fn privacy_cache_reuses_the_result() {
        let cache = PrivacyCache::default();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        for _ in 0..2 {
            let calls = calls.clone();
            let response = cache
                .get_or("k".to_owned(), move || async move {
                    calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Ok(Json(serde_json::json!({ "n": 1 })))
                })
                .await;
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(body_of(response).await, r#"{"n":1}"#);
        }
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        // Fehler werden nicht gemerkt.
        let failed = cache
            .get_or::<serde_json::Value, _, _>("e".to_owned(), || async {
                Err(StatusCode::BAD_REQUEST)
            })
            .await;
        assert_eq!(failed.status(), StatusCode::BAD_REQUEST);
        let slot = cache.slots.lock().unwrap().get("e").cloned().unwrap();
        assert!(slot.lock().await.is_none());
    }

    #[tokio::test]
    async fn privacy_networks_without_a_database_is_404() {
        // No GeoIP database is loaded in tests, so the feature reports itself off
        // and the UI hides the section.
        let (store, _writer) = Store::in_memory(100).unwrap();
        let response = get(store, "/api/privacy/networks").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn queries_carry_no_networks_without_a_database() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "a.example.",
            QuerySource::Upstream,
        ));
        let response = get(store, "/api/queries").await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = body_of(response).await;
        assert!(
            !body.contains("networks"),
            "rows carry no geo column without a database: {body}"
        );
    }

    #[tokio::test]
    async fn queries_country_filter_without_a_database_is_empty() {
        // A geo facet can only match through a database; with none loaded the
        // facet is unsatisfiable, so the filtered feed is honestly empty.
        let (store, _writer) = Store::in_memory(100).unwrap();
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "a.example.",
            QuerySource::Upstream,
        ));
        let response = get(store, "/api/queries?country=US").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body_of(response).await, "[]");
    }

    #[test]
    fn geo_filter_matches_only_with_facets_and_a_database() {
        let event = sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "a.example.",
            QuerySource::Upstream,
        );
        // No facets always matches; any facet without a database never does.
        assert!(event_matches_geo(&None, &event, None, None));
        assert!(!event_matches_geo(&None, &event, Some("US"), None));
        assert!(!event_matches_geo(&None, &event, None, Some(13335)));
        assert!(geo_networks(&None, &event.addresses).is_empty());
    }

    #[tokio::test]
    async fn resolvers_reports_per_upstream_counts() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let answered = |resolver: &str| {
            let mut event = sample(
                Ipv4Addr::new(10, 0, 0, 1),
                "example.com.",
                QuerySource::Upstream,
            );
            event.resolver = Some(resolver.to_owned());
            event
        };
        store.record(answered("dns.quad9.net"));
        store.record(answered("dns.quad9.net"));
        store.record(answered("protective.joindns4.eu"));
        // A cache hit carries no resolver and must not appear.
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "example.com.",
            QuerySource::Cache,
        ));

        let response = get(store, "/api/stats/resolvers").await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = body_of(response).await;
        // Busiest resolver first, with its count; both upstreams present.
        assert!(body.contains("\"resolver\":\"dns.quad9.net\""), "{body}");
        assert!(body.contains("\"count\":2"), "{body}");
        assert!(body.contains("protective.joindns4.eu"), "{body}");
        let quad9 = body.find("dns.quad9.net").unwrap();
        let dns4eu = body.find("protective.joindns4.eu").unwrap();
        assert!(quad9 < dns4eu, "busiest resolver listed first: {body}");
    }

    #[tokio::test]
    async fn resolvers_empty_without_upstream_answers() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "example.com.",
            QuerySource::Cache,
        ));
        let response = get(store, "/api/stats/resolvers").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body_of(response).await, "[]");
    }

    #[tokio::test]
    async fn stats_day_reports_window_blocked_average_and_top_clients() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        // Two queries from .1 (one of them blocked) and one from .2; every sample
        // has a 5 ms handling time, so the mean across all three is 5.
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "a.example",
            QuerySource::Upstream,
        ));
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "ad.doubleclick.net",
            QuerySource::Blocked,
        ));
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 2),
            "b.example",
            QuerySource::Cache,
        ));

        let body = body_of(get(store, "/api/stats/day").await).await;
        assert!(body.contains("\"total\":3"), "{body}");
        assert!(body.contains("\"blocked\":1"), "{body}");
        assert!(body.contains("\"avg_duration_ms\":5"), "{body}");
        // Busiest client first, with its count.
        assert!(
            body.contains("\"client\":\"10.0.0.1\",\"count\":2"),
            "{body}"
        );
        assert!(
            body.contains("\"client\":\"10.0.0.2\",\"count\":1"),
            "{body}"
        );
    }

    /// Local rows at `at_ms` plus peer rows, flushed to the durable log.
    fn seed_dashboard_log(store: &Store, at_ms: i64) {
        let at = |client, name, source, ms| {
            let mut event = sample(client, name, source);
            event.at_ms = at_ms;
            event.duration_ms = ms;
            event
        };
        store.record(at(
            Ipv4Addr::new(10, 0, 0, 1),
            "a.example",
            QuerySource::Upstream,
            10,
        ));
        store.record(at(
            Ipv4Addr::new(10, 0, 0, 1),
            "ad.doubleclick.net",
            QuerySource::Blocked,
            0,
        ));
        store.record(at(
            Ipv4Addr::new(10, 0, 0, 2),
            "b.example",
            QuerySource::Cache,
            2,
        ));
        store.ingest_remote(
            "peer-x",
            &[at(
                Ipv4Addr::new(10, 0, 0, 9),
                "c.example",
                QuerySource::Cache,
                4,
            )],
        );
        store.flush_blocking();
    }

    async fn json_of(app: &Router, cookie: &str, path: &str) -> serde_json::Value {
        let res = app
            .clone()
            .oneshot(
                Request::get(path)
                    .header("cookie", cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        serde_json::from_str(&body_of(res).await).unwrap()
    }

    fn slot_sum(body: &serde_json::Value, field: &str) -> u64 {
        body["slots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|slot| slot[field].as_u64().unwrap())
            .sum()
    }

    #[tokio::test]
    async fn stats_clock_returns_96_quarter_slots_per_node_scope() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let now = now_ms() as i64;
        seed_dashboard_log(&store, now);
        let (app, cookie) = app_and_cookie(store.clone());

        let all = json_of(&app, &cookie, "/api/stats/clock").await;
        let slots = all["slots"].as_array().unwrap();
        assert_eq!(slots.len(), 96);
        let first = slots[0]["slotMs"].as_i64().unwrap();
        let last = slots[95]["slotMs"].as_i64().unwrap();
        assert_eq!(last - first, 95 * 900_000);
        assert_eq!(first % 900_000, 0);
        assert!(last <= now && now < last + 900_000, "current quarter last");
        assert_eq!(all["nodeScope"], "all");
        assert_eq!(all["firstDataMs"].as_i64(), Some(now));
        assert!(all["generatedMs"].as_i64().unwrap() >= now);
        assert_eq!(slot_sum(&all, "total"), 4);
        assert_eq!(slot_sum(&all, "blocked"), 1);
        assert_eq!(slot_sum(&all, "cached"), 2);
        assert_eq!(slot_sum(&all, "upstream"), 1);
        // All four rows share one slot: 3 distinct clients, durations 10, 0, 2, 4.
        let filled = slots
            .iter()
            .find(|slot| slot["total"].as_u64() == Some(4))
            .unwrap();
        assert_eq!(filled["clients"].as_u64(), Some(3));
        assert_eq!(filled["medianMs"].as_f64(), Some(3.0));
        // Empty slots stay null, not 0.
        let empty = slots
            .iter()
            .find(|slot| slot["total"].as_u64() == Some(0))
            .unwrap();
        assert_eq!(empty["upstream"].as_u64(), Some(0));
        assert_eq!(empty["clients"].as_u64(), Some(0));
        assert!(empty["medianMs"].is_null());

        let local = json_of(&app, &cookie, "/api/stats/clock?node=local").await;
        assert_eq!(local["nodeScope"], "local");
        assert_eq!(slot_sum(&local, "total"), 3);
        let peer = json_of(&app, &cookie, "/api/stats/clock?node=peer-x").await;
        assert_eq!(peer["nodeScope"], "peer-x");
        assert_eq!(slot_sum(&peer, "total"), 1);
        // Unknown node ids are refused, never cached.
        for bad in ["ghost", "local2"] {
            let res = send(
                &app,
                Request::get(format!("/api/stats/clock?node={bad}"))
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{bad}");
        }

        // Served from the short cache: a new row is not seen yet.
        let mut extra = sample(
            Ipv4Addr::new(10, 0, 0, 3),
            "d.example",
            QuerySource::Upstream,
        );
        extra.at_ms = now;
        store.record(extra);
        store.flush_blocking();
        let again = json_of(&app, &cookie, "/api/stats/clock").await;
        assert_eq!(slot_sum(&again, "total"), 4);
    }

    #[tokio::test]
    async fn stats_window_figures_cover_the_whole_window() {
        const DAY: i64 = 24 * 60 * 60 * 1_000;
        let (store, _writer) = Store::in_memory(100).unwrap();
        let at = 1_700_000_040_000_i64;
        seed_dashboard_log(&store, at);
        // Zweiter Tag: ein bekanntes und ein neues Geraet.
        for (client, name) in [(1u8, "e.example"), (4, "f.example")] {
            let mut extra = sample(
                Ipv4Addr::new(10, 0, 0, client),
                name,
                QuerySource::Upstream,
            );
            extra.at_ms = at + DAY;
            extra.duration_ms = 4;
            store.record(extra);
        }
        store.flush_blocking();
        let (app, cookie) = app_and_cookie(store);

        // Fenster ueber beide Tage: Geraet 1 zaehlt nur einmal.
        let path = format!(
            "/api/stats/window-figures?from={at}&to={}",
            at + DAY + 1
        );
        let all = json_of(&app, &cookie, &path).await;
        assert_eq!(all["nodeScope"], "all");
        assert_eq!(all["fromMs"].as_i64(), Some(at));
        assert_eq!(all["activeClients"], 4);
        // Dauern 10, 0, 2, 4, 4, 4: Median 4.
        assert_eq!(all["medianMs"].as_f64(), Some(4.0));

        let local = json_of(&app, &cookie, &format!("{path}&node=local")).await;
        assert_eq!(local["nodeScope"], "local");
        assert_eq!(local["activeClients"], 3);

        // `to` ist exklusiv.
        let before = json_of(
            &app,
            &cookie,
            &format!("/api/stats/window-figures?from={}&to={at}", at - 1_000),
        )
        .await;
        assert_eq!(before["activeClients"], 0);
        assert!(before["medianMs"].is_null());

        // Unbekannte Node-IDs werden abgelehnt.
        let res = send(
            &app,
            Request::get("/api/stats/window-figures?node=ghost")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn stats_range_reports_window_totals_median_and_tops() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        // Minute aligned: windows below differ in their cache key.
        let at = 1_700_000_040_000_i64;
        seed_dashboard_log(&store, at);
        let (app, cookie) = app_and_cookie(store);

        let path = format!("/api/stats/range?from={at}&to={}", at + 1);
        let all = json_of(&app, &cookie, &path).await;
        assert_eq!(all["total"], 4);
        assert_eq!(all["blocked"], 1);
        assert_eq!(all["cached"], 2);
        assert_eq!(all["upstream"], 1);
        assert_eq!(all["activeClients"], 3);
        // Durations 10, 0, 2, 4.
        assert_eq!(all["medianMs"].as_f64(), Some(3.0));
        assert_eq!(all["topClients"][0]["client"], "10.0.0.1");
        assert_eq!(all["topClients"][0]["count"], 2);
        assert_eq!(all["topClients"][0]["blocked"], 1);
        assert_eq!(all["topBlocked"][0]["name"], "ad.doubleclick.net");
        assert_eq!(all["topBlocked"][0]["count"], 1);

        let local = json_of(&app, &cookie, &format!("{path}&node=local")).await;
        assert_eq!(local["total"], 3);
        assert_eq!(local["activeClients"], 2);

        // `to` is exclusive.
        let before = json_of(
            &app,
            &cookie,
            &format!("/api/stats/range?from={}&to={at}", at - 1000),
        )
        .await;
        assert_eq!(before["total"], 0);
        assert!(before["medianMs"].is_null());

        // Longer than 24 h is clamped to the last 24 h before `to`.
        let to = at + 1;
        let wide = json_of(&app, &cookie, &format!("/api/stats/range?from=0&to={to}")).await;
        assert_eq!(wide["fromMs"].as_i64(), Some(to - 86_400_000));
        assert_eq!(wide["total"], 4);
    }

    #[tokio::test]
    async fn ha_insights_and_tools_answer_without_a_cluster() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let at = now_ms() as i64 - 60_000;
        seed_dashboard_log(&store, at);
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let app = router(state.clone());

        let body = json_of(&app, &cookie, "/api/ha/insights").await;
        assert_eq!(body["own"]["nodeId"], state.ha.node_id());
        assert_eq!(body["slotMs"], 900_000);
        assert!(body.get("drill").is_none());

        let coverage = json_of(&app, &cookie, "/api/ha/coverage").await;
        assert_eq!(coverage["total"], 3, "{coverage}");
        assert_eq!(coverage["protected"], 0);
        let first = &coverage["devices"][0];
        assert!(first["nodes"][state.ha.node_id()].as_u64().is_some());

        let res = send(
            &app,
            Request::post("/api/ha/drill")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(r#"{"nodeId":"x","seconds":60}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CONFLICT);
        assert!(state.config.drain_until_ms().is_none());

        let res = send(
            &app,
            Request::post("/api/ha/drain")
                .body(Body::from("x"))
                .unwrap(),
        )
        .await;
        assert_eq!(
            res.status(),
            StatusCode::NOT_FOUND,
            "peer API closed while HA is off"
        );
    }

    #[tokio::test]
    async fn cluster_health_reports_own_node_for_admins_only() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("bob", "viewerpass12", Role::Viewer, false)
            .unwrap();
        let admin = cookie_for(&state, "admin");
        let viewer = cookie_for(&state, "bob");
        let app = router(state.clone());

        assert!(matches!(
            required_role(&Method::GET, "/api/cluster/health"),
            Role::Admin
        ));
        let res = send(
            &app,
            Request::get("/api/cluster/health")
                .header("cookie", &viewer)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        let body = json_of(&app, &admin, "/api/cluster/health").await;
        assert_eq!(body["haEnabled"], false);
        let nodes = body["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 1, "{body}");
        let own = &nodes[0];
        assert_eq!(own["isSelf"], true);
        assert_eq!(own["nodeId"], state.ha.node_id());
        assert!(own["updater"]["present"].is_boolean());
        let health = &own["health"];
        assert!(health["runtime"].is_string(), "{body}");
        assert!(health["listeners"]["udp"].is_boolean());
        assert!(health["channel"].is_string());
    }

    #[tokio::test]
    async fn cluster_stats_lists_only_own_node_while_ha_is_off() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let at = 1_700_000_000_000_i64;
        seed_dashboard_log(&store, at);
        let (app, cookie) = app_and_cookie(store);

        let path = format!("/api/cluster/stats?from={}&to={}", at - 1000, at + 1);
        let body = json_of(&app, &cookie, &path).await;
        assert_eq!(body["haEnabled"], false);
        let nodes = body["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 1, "{body}");
        let own = &nodes[0];
        assert_eq!(own["isSelf"], true);
        assert!(!own["nodeId"].as_str().unwrap().is_empty());
        assert_eq!(own["total"], 3);
        assert_eq!(own["blocked"], 1);
        assert_eq!(own["cached"], 1);
        assert_eq!(own["upstream"], 1);
        assert_eq!(own["activeClients"], 2);
        assert_eq!(own["medianMs"].as_f64(), Some(2.0));
        assert_eq!(own["share"].as_f64(), Some(1.0));
        assert_eq!(own["lastRowMs"].as_i64(), Some(at));
        assert!(own.get("role").is_none());
        let hourly = own["hourly"].as_array().unwrap();
        assert_eq!(hourly.len(), 24);
        assert_eq!(
            hourly
                .iter()
                .map(|h| h["total"].as_u64().unwrap())
                .sum::<u64>(),
            3
        );
        assert_eq!(hourly[23]["total"], 3);
        assert_eq!(body["total"], 3);

        // A window without rows still names the node, with its newest row.
        let empty = json_of(&app, &cookie, "/api/cluster/stats?from=0&to=1000").await;
        assert_eq!(empty["nodes"][0]["total"], 0);
        assert_eq!(empty["nodes"][0]["lastRowMs"].as_i64(), Some(at));
        assert_eq!(empty["nodes"][0]["share"].as_f64(), Some(0.0));

        // Full day not hour aligned: 25 buckets, head hour included.
        let from = at - 10;
        assert_ne!(from % 3_600_000, 0);
        let path = format!("/api/cluster/stats?from={from}&to={}", from + 86_400_000);
        let day = json_of(&app, &cookie, &path).await;
        let own = &day["nodes"][0];
        let hourly = own["hourly"].as_array().unwrap();
        assert_eq!(hourly.len(), 25);
        assert_eq!(hourly[0]["hourMs"].as_i64(), Some(from - from % 3_600_000));
        let sum: u64 = hourly.iter().map(|h| h["total"].as_u64().unwrap()).sum();
        assert_eq!(sum, own["total"].as_u64().unwrap());
        assert_eq!(sum, 3);
    }

    #[tokio::test]
    async fn cluster_stats_lists_peers_roles_and_shares_with_ha_on() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let at = 1_700_000_000_000_i64;
        seed_dashboard_log(&store, at);
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let mut settings = state.config.get();
        settings.cluster.primary_node_id = "peer-x".to_owned();
        state.config.set(settings).unwrap();
        state.ha.set_enabled(true);
        state.ha.push_test_peer("peer-x", "http://10.0.0.9:8080");
        state.ha.push_test_peer("peer-y", "http://10.0.0.8:8080/");
        state
            .users
            .add_user("bob", "viewerpass12", Role::Viewer, false)
            .unwrap();
        let cookie = cookie_for(&state, "admin");
        let viewer = cookie_for(&state, "bob");
        let app = router(state);

        let path = format!("/api/cluster/stats?from={}&to={}", at - 1000, at + 1);
        let body = json_of(&app, &cookie, &path).await;
        assert_eq!(body["haEnabled"], true);
        assert_eq!(body["total"], 4);
        let nodes = body["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 3, "{body}");
        let own = &nodes[0];
        assert_eq!(own["isSelf"], true);
        assert_eq!(own["role"], "follower");
        assert_eq!(own["share"].as_f64(), Some(0.75));
        let x = &nodes[1];
        assert_eq!(x["nodeId"], "peer-x");
        assert_eq!(x["name"], "10.0.0.9:8080");
        assert_eq!(x["role"], "primary");
        assert_eq!(x["isSelf"], false);
        assert_eq!(x["total"], 1);
        assert_eq!(x["share"].as_f64(), Some(0.25));
        assert_eq!(x["lastRowMs"].as_i64(), Some(at));
        assert!(x["lastSyncMs"].as_u64().is_some());
        let y = &nodes[2];
        assert_eq!(y["nodeId"], "peer-y");
        assert_eq!(y["name"], "10.0.0.8:8080");
        assert_eq!(y["total"], 0);
        assert!(y["lastRowMs"].is_null());
        assert!(y["medianMs"].is_null());
        assert_eq!(y["hourly"].as_array().unwrap().len(), 24);
        assert_eq!(x["url"], "http://10.0.0.9:8080");

        // Viewers: peer url and sync time hidden, names and own version kept.
        let seen = json_of(&app, &viewer, &path).await;
        let own = &seen["nodes"][0];
        assert!(own["version"].is_string());
        for peer in &seen["nodes"].as_array().unwrap()[1..] {
            assert!(peer.get("url").is_none(), "{peer}");
            assert!(peer.get("version").is_none(), "{peer}");
            assert!(peer.get("lastSyncMs").is_none(), "{peer}");
        }
        assert_eq!(seen["nodes"][1]["name"], "10.0.0.9:8080");

        // A known peer without rows is a valid scope.
        let peer = json_of(&app, &cookie, "/api/stats/clock?node=peer-y").await;
        assert_eq!(peer["nodeScope"], "peer-y");
        assert!(peer["firstDataMs"].is_null());
    }

    #[tokio::test]
    async fn dashboard_aggregates_are_readable_by_viewers_not_anonymous() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("bob", "viewerpass12", Role::Viewer, false)
            .unwrap();
        let cookie = cookie_for(&state, "bob");
        let app = router(state);
        for path in [
            "/api/stats/clock",
            "/api/stats/range?from=0&to=1000",
            "/api/cluster/stats",
        ] {
            let bare = path.split('?').next().unwrap();
            assert!(
                matches!(required_role(&Method::GET, bare), Role::Viewer),
                "{path}"
            );
            let res = send(
                &app,
                Request::get(path)
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK, "{path}");
            let res = send(&app, Request::get(path).body(Body::empty()).unwrap()).await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{path}");
        }
    }

    #[tokio::test]
    async fn queries_respects_the_limit() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        for i in 0..5 {
            store.record(sample(
                Ipv4Addr::new(10, 0, 0, 1),
                &format!("q{i}.example"),
                QuerySource::Upstream,
            ));
        }
        store.flush_blocking();

        let response = get(store, "/api/queries?limit=2").await;
        let body = body_of(response).await;
        assert_eq!(body.matches("\"name\"").count(), 2, "{body}");
    }

    #[tokio::test]
    async fn queries_filter_matches_name_or_client() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 1),
            "news.example",
            QuerySource::Upstream,
        ));
        store.record(sample(
            Ipv4Addr::new(10, 0, 0, 2),
            "shop.other",
            QuerySource::Cache,
        ));
        store.flush_blocking();

        // Match on the queried name, case-insensitively.
        let body = body_of(get(store.clone(), "/api/queries?q=NEWS").await).await;
        assert!(body.contains("news.example"), "{body}");
        assert!(!body.contains("shop.other"), "{body}");

        // Match on the client address.
        let body = body_of(get(store.clone(), "/api/queries?q=0.0.2").await).await;
        assert!(body.contains("shop.other"), "{body}");
        assert!(!body.contains("news.example"), "{body}");

        // A blank filter behaves like no filter.
        let body = body_of(get(store, "/api/queries?q=").await).await;
        assert_eq!(body.matches("\"name\"").count(), 2, "{body}");
    }

    #[tokio::test]
    async fn settings_round_trip() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        // Clone the router (not rebuild it) so PUT and the later GET share one
        // config handle, and reuse one session cookie across the requests.
        let (app, cookie) = app_and_cookie(store);

        let body = body_of(
            app.clone()
                .oneshot(
                    Request::get("/api/settings")
                        .header("cookie", &cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(body.contains("\"ipv6\":false"), "defaults: {body}");

        let put = Request::put("/api/settings")
            .header("content-type", "application/json")
            .header("cookie", &cookie)
            .body(Body::from(
                r#"{"blockAdsTrackers":true,"safeSearch":false,"blockMalware":true,"upstreamMode":"fallback","encryptUpstream":true,"ipv6":true,"queryLog":true,"logRetentionDays":14,"cacheServeStale":false}"#,
            ))
            .unwrap();
        let res = app.clone().oneshot(put).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("\"ipv6\":true"), "echo: {body}");
        assert!(
            body.contains("\"upstreamMode\":\"fallback\""),
            "echo: {body}"
        );

        let body = body_of(
            app.oneshot(
                Request::get("/api/settings")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
        )
        .await;
        assert!(body.contains("\"ipv6\":true"), "persisted: {body}");
        assert!(
            body.contains("\"logRetentionDays\":14"),
            "persisted: {body}"
        );
        // Entfernte Felder aus einer alten UI werden nicht zurueckgegeben.
        assert!(
            !body.contains("blockAdsTrackers") && !body.contains("blockMalware"),
            "entfernte Schalter fallen weg: {body}"
        );
    }

    #[tokio::test]
    async fn classify_reports_the_list_and_rule() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);
        let classify = |name: &'static str| {
            let app = app.clone();
            let cookie = cookie.clone();
            async move {
                body_of(
                    app.oneshot(
                        Request::get(format!("/api/classify?name={name}"))
                            .header("cookie", cookie)
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap(),
                )
                .await
            }
        };

        // Ohne Liste wird alles aufgelöst.
        assert_eq!(classify("ad.doubleclick.net.").await, "null");

        block_doubleclick(&app, &cookie).await;
        // A sub-domain of a listed domain: reports the category and the rule.
        let body = classify("ad.doubleclick.net.").await;
        assert!(body.contains("\"list\":\"custom\""), "{body}");
        assert!(body.contains("\"rule\":\"doubleclick.net\""), "{body}");

        // A name on no list classifies to null.
        assert_eq!(classify("example.com").await, "null");
    }

    #[tokio::test]
    async fn lists_view_includes_the_preset_catalogue() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let body = body_of(get(store, "/api/lists").await).await;
        assert!(body.contains("\"allow\":[]"), "{body}");
        assert!(
            body.contains("hagezi-light"),
            "catalogue is present: {body}"
        );
        assert!(
            body.contains("falsePositive"),
            "FP impact described: {body}"
        );
    }

    #[tokio::test]
    async fn adding_a_subscription_requires_a_name() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);
        let post = |body: &'static str| {
            let app = app.clone();
            let cookie = cookie.clone();
            async move {
                app.oneshot(
                    Request::post("/api/lists/subscriptions")
                        .header("content-type", "application/json")
                        .header("cookie", cookie)
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap()
            }
        };

        // Leerer Name wird abgelehnt.
        let res = post(r#"{"name":"","url":"https://example.invalid/a.txt","kind":"block"}"#).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Nur Leerzeichen zaehlt nicht als Name.
        let res = post(r#"{"name":"   ","url":"https://example.invalid/b.txt","kind":"block"}"#).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Mit Namen geht es durch.
        let res = post(r#"{"name":"Eigene Liste","url":"https://example.invalid/c.txt","kind":"block"}"#).await;
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("Eigene Liste"), "{body}");
    }

    #[tokio::test]
    async fn adding_an_allow_entry_via_the_api_unblocks_live() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        // One app/state across the calls so the allow edit and the later
        // classify share the one blocker.
        let (app, cookie) = app_and_cookie(store);
        block_doubleclick(&app, &cookie).await;

        // doubleclick.net is on the own block list, so it classifies as blocked.
        let body = body_of(
            app.clone()
                .oneshot(
                    Request::get("/api/classify?name=doubleclick.net")
                        .header("cookie", &cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(
            body.contains("\"list\":\"custom\""),
            "blocked first: {body}"
        );

        // Whitelist it through the API (the log's "Whitelisten" button path).
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/lists/allow")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"domain":"doubleclick.net"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(
            body.contains("doubleclick.net"),
            "echoed in the view: {body}"
        );

        // Now it classifies as allowed (the allow set wins).
        let body = body_of(
            app.oneshot(
                Request::get("/api/classify?name=doubleclick.net")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(body, "null", "allow entry wins, live: {body}");
    }

    #[tokio::test]
    async fn adding_a_block_entry_via_the_api_is_rejected_when_invalid() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);
        let res = app
            .oneshot(
                Request::post("/api/lists/block")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"domain":"not a domain"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_note_rides_along_on_add_and_can_be_edited() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);

        // Add a block entry carrying a note.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/lists/block")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"domain":"tracker.test","note":"smart-TV phone-home"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("smart-TV phone-home"), "note echoed: {body}");

        // Edit the note in place via PUT on the same path.
        let res = app
            .oneshot(
                Request::put("/api/lists/block")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"domain":"tracker.test","note":"vendor telemetry"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(
            body.contains("vendor telemetry") && !body.contains("smart-TV"),
            "note replaced: {body}"
        );
    }

    #[tokio::test]
    async fn the_entry_switch_takes_an_entry_out_and_back_in() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);

        let res = app
            .clone()
            .oneshot(
                Request::post("/api/lists/block")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"domain":"ads.test"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("\"enabled\":true"), "active on add: {body}");

        let res = app
            .clone()
            .oneshot(
                Request::put("/api/lists/block/enabled")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"domain":"ads.test","enabled":false}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(
            body.contains("ads.test") && body.contains("\"enabled\":false"),
            "still listed, switched off: {body}"
        );

        let res = app
            .clone()
            .oneshot(
                Request::put("/api/lists/block/enabled")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"domain":"ads.test","enabled":true}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(body_of(res).await.contains("\"enabled\":true"));

        // An entry that is not there is a bad request, not a silent add.
        let res = app
            .oneshot(
                Request::put("/api/lists/allow/enabled")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"domain":"nope.test","enabled":false}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn rewrite_cert_link_is_checked_and_kept() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);
        let send = |method: &str, body: &'static str| {
            Request::builder()
                .method(method)
                .uri("/api/rewrites")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(body))
                .unwrap()
        };

        // Unknown certificate: refused, nothing stored.
        let res = app
            .clone()
            .oneshot(send(
                "POST",
                r#"{"names":["nas.example.com"],"ips":["10.0.0.5"],"cert":{"certId":"nope"}}"#,
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Both kinds at once: refused.
        let res = app
            .clone()
            .oneshot(send(
                "POST",
                r#"{"names":["nas.example.com"],"ips":["10.0.0.5"],"cert":{"certId":"a","acmeOrderId":"b"}}"#,
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // No link: fine, and the field stays out of the JSON.
        let res = app
            .clone()
            .oneshot(send(
                "POST",
                r#"{"names":["nas.example.com"],"ips":["10.0.0.5"],"cert":{}}"#,
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(!body.contains("certId"), "{body}");

        // Picker data is readable.
        let res = app
            .clone()
            .oneshot(
                Request::get("/api/cert-options")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("\"canRequest\":false"), "{body}");
    }

    #[tokio::test]
    async fn rewrites_round_trip_through_the_api() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);

        // Empty to start with.
        let body = body_of(
            app.clone()
                .oneshot(
                    Request::get("/api/rewrites")
                        .header("cookie", &cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(body.contains("\"rewrites\":[]"), "{body}");

        // Add two names at once sharing one address; both come back normalised.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/rewrites")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"names":["NAS.home.","PiHole.home"],"ips":["192.168.20.5"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("\"nas.home\""), "normalised + echoed: {body}");
        assert!(body.contains("\"pihole.home\""), "second name: {body}");
        assert!(body.contains("192.168.20.5"), "{body}");
        assert!(
            body.contains("\"enabled\":true"),
            "enabled by default: {body}"
        );

        // A bad IP is refused.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/rewrites")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"names":["x.home"],"ips":["nope"]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Disable one of them; it stays listed but is marked off.
        let res = app
            .clone()
            .oneshot(
                Request::put("/api/rewrites/enabled")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"name":"nas.home","enabled":false}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("\"enabled\":false"), "disabled: {body}");

        // Rename it; the old name is gone, the new one is present.
        let res = app
            .clone()
            .oneshot(
                Request::put("/api/rewrites")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"oldName":"nas.home","name":"storage.home","ips":["192.168.20.9"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("\"storage.home\""), "renamed: {body}");
        assert!(!body.contains("\"nas.home\""), "old name gone: {body}");

        // Delete both; the view is empty again.
        for name in ["storage.home", "pihole.home"] {
            let res = app
                .clone()
                .oneshot(
                    Request::delete("/api/rewrites")
                        .header("content-type", "application/json")
                        .header("cookie", &cookie)
                        .body(Body::from(format!(r#"{{"name":"{name}"}}"#)))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
        }
        let body = body_of(
            app.oneshot(
                Request::get("/api/rewrites")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
        )
        .await;
        assert!(body.contains("\"rewrites\":[]"), "{body}");
    }

    #[tokio::test]
    async fn address_objects_round_trip_and_guard_their_deletion() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);

        // Create an address object.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/aliases")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"name":"reverse-proxy","ips":["192.168.20.9"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("\"reverse-proxy\""), "object listed: {body}");

        // Point a rewrite at it with no address of its own.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/rewrites")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"names":["blog.home"],"aliases":["reverse-proxy"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("\"blog.home\""), "{body}");
        assert!(body.contains("\"aliases\":[\"reverse-proxy\"]"), "{body}");

        // A reference to an object that does not exist is refused.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/rewrites")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"names":["x.home"],"aliases":["ghost"]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Deleting an object that is still in use is refused with 409, and the
        // message names the rewrite that still points at it.
        let res = app
            .clone()
            .oneshot(
                Request::delete("/api/aliases")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"name":"reverse-proxy"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CONFLICT);
        let body = body_of(res).await;
        assert!(
            body.contains("blog.home"),
            "names the referencing rewrite: {body}"
        );

        // Changing the object's address updates what the rewrite resolves to.
        let res = app
            .clone()
            .oneshot(
                Request::put("/api/aliases")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"oldName":"reverse-proxy","name":"reverse-proxy","ips":["192.168.20.50"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(
            body.contains("192.168.20.50"),
            "object address changed: {body}"
        );
    }

    #[tokio::test]
    async fn devices_round_trip_and_name_the_log_and_top_clients() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        // Two clients made queries: .10 (twice) and .20 (once).
        store.record(sample(
            Ipv4Addr::new(192, 168, 20, 10),
            "a.example",
            QuerySource::Upstream,
        ));
        store.record(sample(
            Ipv4Addr::new(192, 168, 20, 10),
            "b.example",
            QuerySource::Cache,
        ));
        store.record(sample(
            Ipv4Addr::new(192, 168, 20, 20),
            "c.example",
            QuerySource::Upstream,
        ));
        // Siehe oben: das Protokoll kommt aus DuckDB, nicht aus dem Ringspeicher.
        store.flush_blocking();
        let (app, cookie) = app_and_cookie(store);

        // Before naming, both clients show up unnamed in the devices view.
        let body = body_of(
            app.clone()
                .oneshot(
                    Request::get("/api/clients")
                        .header("cookie", &cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(body.contains("\"192.168.20.10\""), "unnamed client: {body}");
        assert!(body.contains("\"known\":false"), "{body}");
        assert!(body.contains("\"activeWindowSecs\":300"), "{body}");

        // Name .10 as a laptop; the response lists it as a known device.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/clients")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"target":"192.168.20.10","name":"Justins Laptop","kind":"laptop"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("Justins Laptop"), "named: {body}");
        assert!(body.contains("\"known\":true"), "{body}");
        // The named client folds its two queries into one row.
        assert!(body.contains("\"count\":2"), "folded count: {body}");

        // The log now carries the device name for that client's queries.
        let body = body_of(
            app.clone()
                .oneshot(
                    Request::get("/api/queries")
                        .header("cookie", &cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(
            body.contains("\"device_name\":\"Justins Laptop\""),
            "{body}"
        );

        // The log search matches the device name, returning that client's queries.
        let body = body_of(
            app.clone()
                .oneshot(
                    Request::get("/api/queries?q=laptop")
                        .header("cookie", &cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(body.contains("a.example"), "device-name search hit: {body}");
        assert!(!body.contains("c.example"), "other client excluded: {body}");

        // The overview's top clients carry the name too.
        let body = body_of(
            app.clone()
                .oneshot(
                    Request::get("/api/stats/day")
                        .header("cookie", &cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(body.contains("\"name\":\"Justins Laptop\""), "{body}");

        // A CIDR device names a whole range: .20 falls under it.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/clients")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"target":"192.168.20.0/24","name":"Heimnetz","kind":"other"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        // .20 now resolves to the range (…10 keeps its exact name).
        assert!(body.contains("Heimnetz"), "range listed: {body}");

        // A bad target is refused.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/clients")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"target":"nope","name":"X"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Delete the laptop; it goes back to being an unnamed sighting.
        let res = app
            .clone()
            .oneshot(
                Request::delete("/api/clients")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"target":"192.168.20.10"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(!body.contains("Justins Laptop"), "name gone: {body}");
    }

    #[tokio::test]
    async fn groups_and_device_policies_round_trip_through_the_api() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);

        // The devices view carries the list catalogue, so the editor knows what a
        // scope can switch. Ohne Abo ist er leer.
        let body = body_of(
            app.clone()
                .oneshot(
                    Request::get("/api/clients")
                        .header("cookie", &cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(body.contains("\"groups\":[]"), "no groups yet: {body}");
        assert!(
            !body.contains("\"id\":\"ads\"") && !body.contains("\"id\":\"malware\""),
            "keine eingebauten Listen im Katalog: {body}"
        );

        // Create a group that disables one list object and blocks one domain.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/groups")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"name":"Kinderzimmer","listsDisabled":["url-feed"],"block":["spiele.test"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("Kinderzimmer"), "group listed: {body}");
        // Capture the generated group id for the device assignment.
        let group_id = {
            let value: serde_json::Value = serde_json::from_str(&body).unwrap();
            value["groups"][0]["id"].as_str().unwrap().to_owned()
        };

        // Put a device in the group and give it its own allow + added list.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/clients")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(format!(
                        r#"{{"target":"192.168.20.30","name":"Tablet","kind":"tablet","policy":{{"group":"{group_id}","listsAdded":["svc:tiktok"],"allow":["ok.test"]}}}}"#
                    )))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("Tablet"), "device named: {body}");
        assert!(
            body.contains(&format!("\"group\":\"{group_id}\"")),
            "device grouped: {body}"
        );
        assert!(
            body.contains("\"listsAdded\":[\"svc:tiktok\"]"),
            "delta: {body}"
        );
        assert!(
            body.contains("\"allow\":[\"ok.test\"]"),
            "delta allow: {body}"
        );

        // An unknown group on a device is a bad request.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/clients")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"target":"192.168.20.31","name":"X","policy":{"group":"ghost"}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Delete the group; the device is detached but kept.
        let res = app
            .clone()
            .oneshot(
                Request::delete("/api/groups")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(format!(r#"{{"id":"{group_id}"}}"#)))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("\"groups\":[]"), "group gone: {body}");
        assert!(body.contains("Tablet"), "device kept: {body}");
        assert!(
            !body.contains(&format!("\"group\":\"{group_id}\"")),
            "device detached: {body}"
        );
    }

    #[tokio::test]
    async fn backup_sync_reports_and_enforces_nfs_availability() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);

        let res = app
            .clone()
            .oneshot(
                Request::get("/api/backup/sync")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        let expected = format!("\"nfsAvailable\":{}", backup_sync::NFS_AVAILABLE);
        assert!(body.contains(&expected), "flag reported: {body}");

        let res = app
            .clone()
            .oneshot(
                Request::put("/api/backup/sync")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(
                        r#"{"enabled":false,"protocol":"nfs","host":"nas","share":"/b","intervalHours":24,"keep":7}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let expected = if backup_sync::NFS_AVAILABLE {
            StatusCode::OK
        } else {
            StatusCode::BAD_REQUEST
        };
        assert_eq!(res.status(), expected);
    }

    #[tokio::test]
    async fn backup_exports_and_restores_into_a_fresh_instance() {
        // Instance A: set a custom block entry (with a note), a rewrite and a
        // couple of settings, then export a backup.
        let (store_a, _writer_a) = Store::in_memory(100).unwrap();
        let (app_a, cookie_a) = app_and_cookie(store_a);

        let res = app_a
            .clone()
            .oneshot(
                Request::post("/api/lists/block")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie_a)
                    .body(Body::from(r#"{"domain":"tracker.test","note":"smart-TV"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let res = app_a
            .clone()
            .oneshot(
                Request::post("/api/rewrites")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie_a)
                    .body(Body::from(
                        r#"{"names":["nas.home"],"ips":["192.168.20.5"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let res = app_a
            .clone()
            .oneshot(
                Request::put("/api/settings")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie_a)
                    .body(Body::from(r#"{"ipv6":true,"logRetentionDays":21}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        // A group with a delta, and a device placed in it with its own delta, so
        // the backup carries the whole policy picture.
        let res = app_a
            .clone()
            .oneshot(
                Request::post("/api/groups")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie_a)
                    .body(Body::from(
                        r#"{"name":"Gaeste","listsDisabled":["malware"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let group_id = {
            let body = body_of(res).await;
            let value: serde_json::Value = serde_json::from_str(&body).unwrap();
            value["groups"][0]["id"].as_str().unwrap().to_owned()
        };
        let res = app_a
            .clone()
            .oneshot(
                Request::post("/api/clients")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie_a)
                    .body(Body::from(format!(
                        r#"{{"target":"192.168.20.40","name":"Gastgeraet","policy":{{"group":"{group_id}","block":["werbung.test"]}}}}"#
                    )))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let backup = bytes_of(
            app_a
                .oneshot(
                    Request::post("/api/backup")
                        .header("content-type", "application/json")
                        .header("cookie", &cookie_a)
                        .body(Body::from(r#"{"password":"backup-pass-123"}"#))
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        // The downloaded file is encrypted: it carries the backup magic and none
        // of the plaintext leaks through.
        assert!(
            justdns_secret::is_backup_encrypted(&backup),
            "backup file is password-encrypted"
        );
        let as_text = String::from_utf8_lossy(&backup);
        assert!(!as_text.contains("tracker.test"), "no plaintext lists leak");
        assert!(!as_text.contains("Gaeste"), "no plaintext group leaks");

        // Instance B: a fresh box. Restoring the (encrypted) backup with its
        // password brings everything back.
        let (store_b, _writer_b) = Store::in_memory(100).unwrap();
        let (app_b, cookie_b) = app_and_cookie(store_b);

        let restore_body = serde_json::json!({
            "file": base64::engine::general_purpose::STANDARD.encode(&backup),
            "password": "backup-pass-123",
        })
        .to_string();
        let res = app_b
            .clone()
            .oneshot(
                Request::post("/api/backup/restore")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie_b)
                    .body(Body::from(restore_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);

        let lists = body_of(
            app_b
                .clone()
                .oneshot(
                    Request::get("/api/lists")
                        .header("cookie", &cookie_b)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(lists.contains("tracker.test"), "block restored: {lists}");
        assert!(lists.contains("smart-TV"), "note restored: {lists}");

        let rewrites = body_of(
            app_b
                .clone()
                .oneshot(
                    Request::get("/api/rewrites")
                        .header("cookie", &cookie_b)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(
            rewrites.contains("nas.home"),
            "rewrite restored: {rewrites}"
        );

        let settings = body_of(
            app_b
                .clone()
                .oneshot(
                    Request::get("/api/settings")
                        .header("cookie", &cookie_b)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(
            settings.contains("\"ipv6\":true"),
            "settings restored: {settings}"
        );
        assert!(
            settings.contains("\"logRetentionDays\":21"),
            "settings restored: {settings}"
        );

        // The group and the device's delta came back together.
        let clients = body_of(
            app_b
                .oneshot(
                    Request::get("/api/clients")
                        .header("cookie", &cookie_b)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(clients.contains("Gaeste"), "group restored: {clients}");
        assert!(clients.contains("Gastgeraet"), "device restored: {clients}");
        assert!(
            clients.contains("\"block\":[\"werbung.test\"]"),
            "device delta restored: {clients}"
        );
    }

    #[tokio::test]
    async fn restore_rejects_a_file_that_is_not_ours() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);
        // Well-formed (legacy plaintext) backup, right shape, but a foreign `app`
        // marker: refused before anything is written.
        let foreign =
            r#"{"app":"evil","kind":"backup","version":1,"settings":{},"lists":{},"rewrites":[]}"#;
        let body = serde_json::json!({
            "file": base64::engine::general_purpose::STANDARD.encode(foreign),
        })
        .to_string();
        let res = app
            .oneshot(
                Request::post("/api/backup/restore")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn pre_update_backup_without_password_restores_only_on_its_node() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let json = serde_json::to_vec(&build_backup(&state).unwrap()).unwrap();
        let sealed = state.sealer.seal(UPDATE_BACKUP_PURPOSE, &json);
        assert!(!String::from_utf8_lossy(&sealed).contains("\"app\""));
        let body = serde_json::json!({
            "file": base64::engine::general_purpose::STANDARD.encode(&sealed),
        })
        .to_string();

        let res = send(
            &router(state.clone()),
            Request::post("/api/backup/restore")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(body.clone()))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);

        // Other node, other key.
        let (store_b, _writer_b) = Store::in_memory(100).unwrap();
        let state_b = test_state(store_b);
        state_b
            .users
            .create_admin("admin", "hunter2hunter2")
            .unwrap();
        let cookie_b = cookie_for(&state_b, "admin");
        let res = send(
            &router(state_b),
            Request::post("/api/backup/restore")
                .header("content-type", "application/json")
                .header("cookie", &cookie_b)
                .body(Body::from(body))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert!(body_of(res).await.contains("another node"));
    }

    #[tokio::test]
    async fn update_without_password_is_not_refused_for_the_password() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let app = router(state);
        let res = send(
            &app,
            Request::post("/api/ha/cluster-update")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await;
        // No sidecar in tests: refused for that, not for a missing password.
        assert_eq!(res.status(), StatusCode::CONFLICT);
        assert!(!body_of(res).await.contains("password"));
    }

    #[tokio::test]
    async fn clearing_the_cache_returns_no_content() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);
        let res = app
            .oneshot(
                Request::post("/api/cache/clear")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
    }

    /// The `Set-Cookie` value a response sends for the session cookie, if any.
    fn set_cookie(response: &Response) -> Option<String> {
        response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .find(|value| value.starts_with(SESSION_COOKIE))
            .map(|value| value.to_owned())
    }

    #[tokio::test]
    async fn data_api_is_locked_without_a_session() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        // An admin exists, but this request carries no cookie.
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let app = router(state);

        let res = app
            .oneshot(Request::get("/api/stats").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn setup_creates_admin_logs_in_then_guards_the_api() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let app = router(test_state(store));

        // Before setup: unconfigured and unauthenticated.
        let body = body_of(
            app.clone()
                .oneshot(Request::get("/api/auth/state").body(Body::empty()).unwrap())
                .await
                .unwrap(),
        )
        .await;
        assert!(body.contains("\"configured\":false"), "{body}");

        // Setup succeeds and hands back a session cookie.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/auth/setup")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"hunter2hunter2"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let cookie = set_cookie(&res).expect("setup sets a session cookie");
        assert!(cookie.contains("HttpOnly"), "{cookie}");
        assert!(cookie.contains("SameSite=Strict"), "{cookie}");

        // That cookie unlocks the data API.
        let res = app
            .clone()
            .oneshot(
                Request::get("/api/stats")
                    .header("cookie", cookie.split(';').next().unwrap())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        // A second setup attempt is refused now that an admin exists.
        let res = app
            .oneshot(
                Request::post("/api/auth/setup")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"username":"eve","password":"hunter2hunter2"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn login_rejects_bad_credentials_and_accepts_good_ones() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let app = router(state);

        // Wrong password: 401, no cookie.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert!(set_cookie(&res).is_none());

        // Right password: 200 with a session cookie.
        let res = app
            .oneshot(
                Request::post("/api/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"hunter2hunter2"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(set_cookie(&res).is_some());
    }

    #[tokio::test]
    async fn logout_ends_the_session() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);
        let bare = cookie.split(';').next().unwrap().to_owned();

        // Logged in: the API is reachable.
        let res = app
            .clone()
            .oneshot(
                Request::get("/api/stats")
                    .header("cookie", &bare)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        // Log out, then the same cookie no longer unlocks the API.
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/auth/logout")
                    .header("cookie", &bare)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);

        let res = app
            .oneshot(
                Request::get("/api/stats")
                    .header("cookie", &bare)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    /// Abmelden muss Sitzungs- und Merk-Cookie mit Pfad und Hoechstalter null
    /// loeschen. Ein Loeschhinweis ohne Pfad laesst das Merk-Cookie 30 Tage
    /// stehen, und zurueckrufen kann es niemand: die Merk-Tokens sind
    /// zustandslos.
    #[tokio::test]
    async fn logout_clears_the_remember_cookie_for_the_whole_site() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let (app, cookie) = app_and_cookie(store);
        let bare = cookie.split(';').next().unwrap().to_owned();

        let res = app
            .oneshot(
                Request::post("/api/auth/logout")
                    .header("cookie", &bare)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);

        let set: Vec<String> = res
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|value| value.to_str().ok())
            .map(str::to_owned)
            .collect();

        for name in [SESSION_COOKIE, REMEMBER_COOKIE] {
            let line = set
                .iter()
                .find(|line| line.starts_with(&format!("{name}=")))
                .unwrap_or_else(|| panic!("kein Loeschhinweis fuer {name}: {set:?}"));
            assert!(line.contains("Path=/"), "{name} ohne Pfad: {line}");
            assert!(
                line.contains("Max-Age=0") || line.contains("Expires="),
                "{name} ohne Hoechstalter: {line}"
            );
            let own: Vec<&String> = set
                .iter()
                .filter(|line| line.starts_with(&format!("{name}=")))
                .collect();
            assert!(
                own.iter().any(|line| line.contains("Secure")),
                "{name} ohne Secure-Variante: {set:?}"
            );
            assert!(
                own.iter().any(|line| !line.contains("Secure")),
                "{name} ohne Variante ohne Secure: {set:?}"
            );
        }
    }

    #[test]
    fn client_routes_have_no_extension() {
        assert!(!last_segment_has_extension("einstellungen"));
        assert!(!last_segment_has_extension("foo/bar"));
        assert!(last_segment_has_extension("assets/index-abc.js"));
        assert!(last_segment_has_extension("favicon.svg"));
    }

    // ---- Roles, authorization and the MFA login flow ----------------------

    /// A cookie header value for a full session as `user`.
    fn cookie_for(state: &AppState, user: &str) -> String {
        format!("{SESSION_COOKIE}={}", state.sessions.create(user))
    }

    async fn send(app: &Router, req: Request<Body>) -> Response {
        app.clone().oneshot(req).await.unwrap()
    }

    #[tokio::test]
    async fn query_log_export_streams_every_format_for_viewers() {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "justdns-web-export-{}-{}-{nanos}.duckdb",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("duckdb.wal"));
        let now = chrono::Utc::now().timestamp_millis();
        {
            let (store, writer) = Store::open(&path, 100).unwrap();
            let mut a = sample(Ipv4Addr::new(10, 0, 0, 1), "a.example.", QuerySource::Blocked);
            a.at_ms = now - 60_000;
            a.block_list = Some("ads".to_owned());
            a.reason = Some(justdns_store::ReasonCategory::Blocklist);
            let mut b = sample(
                Ipv4Addr::new(10, 0, 0, 2),
                "b;\"x\".example.",
                QuerySource::Upstream,
            );
            b.at_ms = now - 120_000;
            let mut old = sample(Ipv4Addr::new(10, 0, 0, 3), "old.example.", QuerySource::Cache);
            old.at_ms = now - 3 * 3_600_000;
            store.record(a);
            store.record(b);
            store.record(old);
            drop(store);
            writer.await.unwrap();
        }
        let (store, _writer) = Store::open(&path, 100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("bob", "viewerpass12", Role::Viewer, false)
            .unwrap();
        let cookie = cookie_for(&state, "bob");
        let app = router(state.clone());
        assert!(matches!(
            required_role(&Method::GET, "/api/queries/export"),
            Role::Viewer
        ));
        let fetch = |path: &str| {
            Request::get(path)
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap()
        };

        // TXT: newest first, last hour only, count at the end.
        let res = send(&app, fetch("/api/queries/export?minutes=60")).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()[header::CONTENT_TYPE],
            "text/plain; charset=utf-8"
        );
        let disposition = res.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(disposition.starts_with("attachment; filename=\"justdns-log_"));
        assert!(disposition.ends_with(".txt\""));
        let body = body_of(res).await;
        let a_at = body.find("a.example").unwrap();
        let b_at = body.find("b;\"x\".example").unwrap();
        assert!(a_at < b_at, "{body}");
        assert!(!body.contains("old.example"));
        assert!(body.contains("Geblockt"));
        assert!(body.contains("Liste: ads"));
        assert!(body.contains("# 2 Anfragen"));

        // CSV with comma: BOM, header, quoted name.
        let res = send(
            &app,
            fetch("/api/queries/export?minutes=60&format=csv&lang=en"),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.starts_with("\u{FEFF}Time,Device,IP,Domain,"));
        assert_eq!(body.matches("\r\n").count(), 3);
        assert!(body.contains(",\"b;\"\"x\"\".example\","), "{body}");

        // JSON Lines, gzip, five hours: all three rows, each valid JSON.
        let res = send(
            &app,
            fetch("/api/queries/export?minutes=300&format=jsonl&gzip=true"),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "application/gzip");
        let raw = bytes_of(res).await;
        let mut text = String::new();
        std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&raw[..]), &mut text)
            .unwrap();
        let rows: Vec<serde_json::Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["domain"], "a.example");
        assert_eq!(rows[0]["decision"], "blocked");
        assert_eq!(rows[2]["domain"], "old.example");

        // Page filters apply when sent.
        let res = send(
            &app,
            fetch("/api/queries/export?minutes=300&format=jsonl&source=cache"),
        )
        .await;
        let body = body_of(res).await;
        assert_eq!(body.lines().count(), 1);
        assert!(body.contains("old.example"));

        // Out of range or unknown values are refused.
        for bad in [
            "/api/queries/export?minutes=0",
            "/api/queries/export?minutes=1441",
            "/api/queries/export?format=xlsx",
            "/api/queries/export?format=csv&delimiter=tab",
        ] {
            let res = send(&app, fetch(bad)).await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{bad}");
        }

        // One export at a time.
        state
            .export_busy
            .store(true, std::sync::atomic::Ordering::Release);
        let res = send(&app, fetch("/api/queries/export")).await;
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        state
            .export_busy
            .store(false, std::sync::atomic::Ordering::Release);

        // Signed out: no access.
        let res = send(
            &app,
            Request::get("/api/queries/export")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        // Audited per download.
        let exports = state
            .audit
            .recent(50)
            .into_iter()
            .filter(|entry| entry.action == "queries.export")
            .count();
        assert_eq!(exports, 4);

        drop(app);
        drop(state);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("duckdb.wal"));
    }

    #[tokio::test]
    async fn login_without_mfa_authenticates_in_one_step() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let app = router(state);

        let res = send(
            &app,
            Request::post("/api/auth/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"hunter2hunter2"}"#,
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_of(res).await;
        assert!(body.contains("\"status\":\"authenticated\""), "{body}");
    }

    #[tokio::test]
    async fn wrong_password_is_unauthorized() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let app = router(state);

        let res = send(
            &app,
            Request::post("/api/auth/login")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"username":"admin","password":"nope"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn viewer_is_denied_writes_and_admin_areas_but_can_read() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("bob", "viewerpass12", Role::Viewer, false)
            .unwrap();
        let cookie = cookie_for(&state, "bob");
        let app = router(state);

        // A viewer can read stats.
        let res = send(
            &app,
            Request::get("/api/stats")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        // But not change settings…
        let res = send(
            &app,
            Request::put("/api/settings")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(
                    serde_json::to_string(&Settings::default()).unwrap(),
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // …nor add a block entry (an editor's job)…
        let res = send(
            &app,
            Request::post("/api/lists/block")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(r#"{"domain":"example.com"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // …nor see the user list (an admin area).
        let res = send(
            &app,
            Request::get("/api/users")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn editor_can_write_content_but_not_settings_or_users() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("ed", "editorpass12", Role::Editor, false)
            .unwrap();
        let cookie = cookie_for(&state, "ed");
        let app = router(state);

        let res = send(
            &app,
            Request::post("/api/lists/block")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(r#"{"domain":"example.com"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        let res = send(
            &app,
            Request::put("/api/settings")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(
                    serde_json::to_string(&Settings::default()).unwrap(),
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn services_catalogue_lists_every_service_with_its_global_state() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let app = router(state);

        let body = body_of(
            send(
                &app,
                Request::get("/api/services")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await,
        )
        .await;
        let rows: serde_json::Value = serde_json::from_str(&body).unwrap();
        let rows = rows.as_array().expect("a JSON array of services");
        assert_eq!(rows.len(), justdns_filter::services().len());
        let tiktok = rows
            .iter()
            .find(|row| row["id"] == "tiktok")
            .expect("tiktok in the catalogue");
        assert_eq!(tiktok["name"], "TikTok");
        assert_eq!(tiktok["category"], "social");
        assert_eq!(tiktok["globalOn"], false, "off by default");
    }

    #[tokio::test]
    async fn admin_can_block_a_service_globally_and_it_is_audited() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let audit = state.audit.clone();
        let app = router(state);

        // The PUT returns the fresh catalogue with the service now on.
        let body = body_of(
            send(
                &app,
                Request::put("/api/services/tiktok")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"on":true}"#))
                    .unwrap(),
            )
            .await,
        )
        .await;
        let rows: serde_json::Value = serde_json::from_str(&body).unwrap();
        let tiktok = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "tiktok")
            .unwrap()
            .clone();
        assert_eq!(tiktok["globalOn"], true);

        // And it sticks: a follow-up GET still reports it on.
        let body = body_of(
            send(
                &app,
                Request::get("/api/services")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await,
        )
        .await;
        let rows: serde_json::Value = serde_json::from_str(&body).unwrap();
        let on = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "tiktok")
            .unwrap()["globalOn"]
            .clone();
        assert_eq!(on, true, "the global default persisted");

        assert!(
            audit
                .recent(10)
                .iter()
                .any(|entry| entry.action == "services.update"
                    && entry.target.as_deref() == Some("tiktok")),
            "the toggle was written to the audit log"
        );
    }

    #[tokio::test]
    async fn toggling_an_unknown_service_is_not_found() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let app = router(state);

        let res = send(
            &app,
            Request::put("/api/services/not-a-real-service")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(r#"{"on":true}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn an_editor_cannot_change_the_global_blocked_services() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("ed", "editorpass12", Role::Editor, false)
            .unwrap();
        let cookie = cookie_for(&state, "ed");
        let app = router(state);

        // Reading the catalogue is fine for any signed-in role.
        let res = send(
            &app,
            Request::get("/api/services")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        // Setting a global default is Admin-only.
        let res = send(
            &app,
            Request::put("/api/services/tiktok")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(r#"{"on":true}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn audit_url_drops_credentials() {
        assert_eq!(
            audit_url(" https://a:b@10.0.0.5:8443/ "),
            "https://10.0.0.5:8443/"
        );
        assert_eq!(audit_url("http://10.0.0.5:8080"), "http://10.0.0.5:8080");
        assert_eq!(audit_url(&"x".repeat(300)).len(), 200);
    }

    #[test]
    fn ha_join_404_gets_a_hint() {
        assert_eq!(ha_friendly_error("http status: 404"), HA_PEER_NOT_FOUND);
        assert_eq!(ha_friendly_error("http status 404"), HA_PEER_NOT_FOUND);
        assert_eq!(
            ha_friendly_error("connection refused"),
            "connection refused"
        );
    }

    #[test]
    fn page_capture_is_admin_only() {
        for method in [Method::GET, Method::POST, Method::DELETE] {
            assert!(matches!(
                required_role(&method, PAGE_CAPTURE_PATH),
                Role::Admin
            ));
        }
    }

    #[tokio::test]
    async fn update_endpoints_are_admin_only() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("ed", "editorpass12", Role::Editor, false)
            .unwrap();
        let app = router(state.clone());

        // An editor may not even read the update status.
        let res = send(
            &app,
            Request::get("/api/update")
                .header("cookie", cookie_for(&state, "ed"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // An admin can, and gets the running version back.
        let res = send(
            &app,
            Request::get("/api/update")
                .header("cookie", cookie_for(&state, "admin"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        assert!(body_of(res).await.contains("currentVersion"));
    }

    #[tokio::test]
    async fn cert_endpoints_are_admin_only() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("ed", "editorpass12", Role::Editor, false)
            .unwrap();
        let app = router(state.clone());

        // An editor may not even read the certificate catalogue.
        let res = send(
            &app,
            Request::get("/api/certs")
                .header("cookie", cookie_for(&state, "ed"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // An admin passes the gate; with no store prepared in tests it reports
        // the feature unavailable rather than failing.
        let res = send(
            &app,
            Request::get("/api/certs")
                .header("cookie", cookie_for(&state, "admin"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn starting_an_update_rejects_a_backup_path_outside_the_data_volume() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let app = router(state);

        let res = send(
            &app,
            Request::post("/api/update")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(
                    r#"{"backupPath":"/etc/justdns-backup.json","password":"update-pass-123"}"#,
                ))
                .unwrap(),
        )
        .await;
        // No update is available in a test (no network), so this is refused before
        // the path is ever reached — either way it must never be accepted.
        assert_ne!(res.status(), StatusCode::NO_CONTENT);
        assert_ne!(res.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn admin_can_manage_users_and_actions_are_audited() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let audit = state.audit.clone();
        let app = router(state);

        let res = send(
            &app,
            Request::post("/api/users")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(
                    r#"{"username":"kid","password":"kidpass1234","role":"viewer","mfaRequired":true}"#,
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);

        let body = body_of(
            send(
                &app,
                Request::get("/api/users")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await,
        )
        .await;
        assert!(body.contains("\"username\":\"kid\""), "{body}");
        assert!(body.contains("\"role\":\"viewer\""), "{body}");
        // No password hash ever leaves the box.
        assert!(!body.contains("argon2"), "{body}");

        // The creation was recorded.
        let recent = audit.recent(10);
        assert!(
            recent
                .iter()
                .any(|e| e.action == "user.create" && e.target.as_deref() == Some("kid")),
            "audit missing user.create: {recent:?}"
        );
    }

    #[tokio::test]
    async fn mfa_required_user_must_enroll_at_login() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state.users.set_mfa_required("admin", true).unwrap();
        let app = router(state);

        let body = body_of(
            send(
                &app,
                Request::post("/api/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"hunter2hunter2"}"#,
                    ))
                    .unwrap(),
            )
            .await,
        )
        .await;
        assert!(body.contains("\"status\":\"enroll\""), "{body}");
    }

    #[tokio::test]
    async fn two_step_login_with_a_recovery_code_promotes_the_session() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        // Enrol MFA out of band, keeping the recovery codes the test will use.
        let secret = justdns_auth::mfa::generate_secret();
        let codes = justdns_auth::mfa::generate_recovery_codes();
        state.users.begin_mfa("admin", &secret, &codes, None).unwrap();
        state.users.confirm_mfa("admin").unwrap();
        let app = router(state);

        // Step one: password accepted, a code is still needed.
        let res = send(
            &app,
            Request::post("/api/auth/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"hunter2hunter2"}"#,
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        let cookie = res
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned();
        assert!(body_of(res).await.contains("\"status\":\"mfa\""));

        // A guarded endpoint is still closed to the pending session.
        let res = send(
            &app,
            Request::get("/api/stats")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        // Step two: a recovery code finishes the login.
        let res = send(
            &app,
            Request::post("/api/auth/mfa")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(format!(r#"{{"code":"{}"}}"#, codes[0])))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        assert!(body_of(res).await.contains("\"status\":\"authenticated\""));

        // Now the same cookie opens the guarded API.
        let res = send(
            &app,
            Request::get("/api/stats")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
    }

    // ---- Auth hardening -----------------------------------------------------

    fn login_req(user: &str, pass: &str, ip: Option<[u8; 4]>) -> Request<Body> {
        let mut req = Request::post("/api/auth/login")
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({ "username": user, "password": pass }).to_string(),
            ))
            .unwrap();
        if let Some(ip) = ip {
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(SocketAddr::from((ip, 40000))));
        }
        req
    }

    #[tokio::test]
    async fn oidc_login_and_token_exchange_send_the_same_absolute_redirect_uri() {
        use base64::Engine;
        use std::io::{BufRead, BufReader, Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        let nonce = Arc::new(std::sync::Mutex::new(String::new()));
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        {
            let (issuer, nonce) = (issuer.clone(), nonce.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut first = String::new();
                    reader.read_line(&mut first).unwrap();
                    let mut len = 0usize;
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if line.trim().is_empty() {
                            break;
                        }
                        let line = line.to_ascii_lowercase();
                        if let Some(v) = line.strip_prefix("content-length:") {
                            len = v.trim().parse().unwrap();
                        }
                    }
                    let mut form = vec![0; len];
                    reader.read_exact(&mut form).unwrap();
                    let body = if first.starts_with("POST") {
                        tx.send(String::from_utf8(form).unwrap()).unwrap();
                        let claims = serde_json::json!({
                            "sub": "u1",
                            "preferred_username": "erika",
                            "nonce": *nonce.lock().unwrap(),
                            "groups": ["users"],
                        });
                        let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
                            .encode(claims.to_string());
                        serde_json::json!({"access_token": "a", "id_token": format!("e.{claims}.s")})
                    } else {
                        serde_json::json!({
                            "authorization_endpoint": format!("{issuer}/auth"),
                            "token_endpoint": format!("{issuer}/token"),
                        })
                    };
                    let body = body.to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                }
            });
        }

        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .set_oidc_provider(
                serde_json::from_value(serde_json::json!({
                    "id": "keycloak",
                    "displayName": "Keycloak",
                    "issuerUrl": issuer,
                    "clientId": "justdns",
                }))
                .unwrap(),
            )
            .unwrap();
        let app = router(state);

        let res = send(
            &app,
            Request::get("/api/auth/oidc/keycloak/login")
                .header("host", "192.168.20.5:9443")
                .header("x-forwarded-proto", "https")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::TEMPORARY_REDIRECT);
        let location = res.headers()["location"].to_str().unwrap().to_owned();
        let param = |name: &str| {
            let (_, rest) = location.split_once(&format!("&{name}=")).unwrap();
            rest.split('&').next().unwrap().to_owned()
        };
        let expected =
            "https%3A%2F%2F192.168.20.5%3A9443%2Fapi%2Fauth%2Foidc%2Fkeycloak%2Fcallback";
        assert_eq!(param("redirect_uri"), expected);
        *nonce.lock().unwrap() = param("nonce");

        // Anderer Host beim Callback: gespeicherter Wert zaehlt.
        let res = send(
            &app,
            Request::get(format!(
                "/api/auth/oidc/keycloak/callback?code=c&state={}",
                param("state")
            ))
            .header("host", "other.lan")
            .body(Body::empty())
            .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(res.headers()["location"], "/");
        assert!(res.headers().contains_key("set-cookie"));
        let form = rx.recv().unwrap();
        assert!(form.contains(&format!("redirect_uri={expected}")), "{form}");
    }

    #[tokio::test]
    async fn cross_site_writes_are_refused_but_scripts_and_same_origin_pass() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let app = router(state);
        let body = r#"{"username":"admin","password":"hunter2hunter2"}"#;
        let post = |extra: &[(&str, &str)]| {
            let mut b = Request::post("/api/auth/login")
                .header("content-type", "application/json")
                .header("host", "dns.local:8080");
            for (k, v) in extra {
                b = b.header(*k, *v);
            }
            b.body(Body::from(body)).unwrap()
        };

        let res = send(&app, post(&[("sec-fetch-site", "cross-site")])).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        let res = send(&app, post(&[("origin", "https://evil.example")])).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        let res = send(&app, post(&[("origin", "null")])).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        let res = send(&app, post(&[("sec-fetch-site", "same-origin")])).await;
        assert_eq!(res.status(), StatusCode::OK);
        let res = send(&app, post(&[("origin", "http://dns.local:8080")])).await;
        assert_eq!(res.status(), StatusCode::OK);
        // Rewritten Host behind a proxy: X-Forwarded-Host still matches.
        let res = send(
            &app,
            post(&[
                ("origin", "https://dns.example"),
                ("x-forwarded-host", "dns.example"),
            ]),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        // curl / scripts: no browser headers at all.
        let res = send(&app, post(&[])).await;
        assert_eq!(res.status(), StatusCode::OK);

        // A peer call (no browser headers, key header) is never hit by the guard.
        let res = send(
            &app,
            Request::post("/api/ha/depart")
                .header("x-ha-auth", "whatever")
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await;
        assert_ne!(res.status(), StatusCode::FORBIDDEN);
        // Reads are never blocked.
        let res = send(
            &app,
            Request::get("/api/auth/state")
                .header("sec-fetch-site", "cross-site")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn api_responses_are_not_cached() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let app = router(test_state(store));
        let res = send(
            &app,
            Request::get("/api/auth/state").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(
            res.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
    }

    #[tokio::test]
    async fn setup_through_a_reverse_proxy_is_refused() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        let users = state.users.clone();
        let app = router(state);
        for header_name in ["x-forwarded-for", "forwarded", "x-real-ip"] {
            let res = send(
                &app,
                Request::post("/api/auth/setup")
                    .header("content-type", "application/json")
                    .header(header_name, "203.0.113.9")
                    .body(Body::from(
                        r#"{"username":"admin","password":"hunter2hunter2"}"#,
                    ))
                    .unwrap(),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{header_name}");
        }
        assert!(!users.is_configured());
    }

    #[tokio::test]
    async fn oversized_login_input_is_refused_before_hashing() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        let audit = state.audit.clone();
        let app = router(state);
        let long_name = "a".repeat(MAX_USERNAME_BYTES + 1);
        let res = send(&app, login_req(&long_name, "x", None)).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let long_pass = "p".repeat(MAX_PASSWORD_BYTES + 1);
        let res = send(&app, login_req("admin", &long_pass, None)).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert!(audit.is_empty(), "nothing logged for junk input");
    }

    #[tokio::test]
    async fn lockout_is_per_user_and_address_and_logged_once() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let audit = state.audit.clone();
        let app = router(state);
        let attacker = Some([198, 51, 100, 7]);
        for _ in 0..MAX_LOGIN_ATTEMPTS {
            let res = send(&app, login_req("admin", "wrongpass1", attacker)).await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        }
        for _ in 0..5 {
            let res = send(&app, login_req("admin", "hunter2hunter2", attacker)).await;
            assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        }
        let throttled = audit
            .recent(100)
            .into_iter()
            .filter(|e| e.action == "login.throttled")
            .count();
        assert_eq!(throttled, 1, "one audit entry per lock window");
        assert!(
            audit
                .recent(100)
                .iter()
                .filter(|e| e.action.starts_with("login."))
                .all(|e| e.actor == "system")
        );

        // The real admin on another address is not locked out.
        let res = send(
            &app,
            login_req("admin", "hunter2hunter2", Some([10, 0, 0, 2])),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
    }

    #[test]
    fn reservation_is_atomic_and_refundable() {
        let throttle = LoginThrottle::with_limit(2);
        assert_eq!(throttle.try_reserve("k"), Reserve::Counted);
        assert_eq!(throttle.try_reserve("k"), Reserve::Counted);
        assert_eq!(throttle.try_reserve("k"), Reserve::Locked { first: true });
        assert_eq!(throttle.try_reserve("k"), Reserve::Locked { first: false });
        throttle.refund("k");
        assert_eq!(throttle.try_reserve("k"), Reserve::Counted);
        // Long keys are clipped, so variants past the cap share one slot.
        let long_a = format!("{}a", "x".repeat(MAX_THROTTLE_KEY_BYTES));
        let long_b = format!("{}b", "x".repeat(MAX_THROTTLE_KEY_BYTES));
        throttle.note_failure(&long_a);
        throttle.note_failure(&long_b);
        assert!(throttle.is_locked(&long_a));
    }

    #[tokio::test]
    async fn revealing_the_sync_key_needs_the_password() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let app = router(state);
        let reveal = |body: &str| {
            Request::post("/api/ha/key/reveal")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(body.to_owned()))
                .unwrap()
        };
        let res = send(
            &app,
            Request::get("/api/ha/key/reveal")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
        let res = send(&app, reveal("{}")).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        let res = send(&app, reveal(r#"{"password":"wrongpass1"}"#)).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        let res = send(&app, reveal(r#"{"password":"hunter2hunter2"}"#)).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert!(body_of(res).await.contains("\"key\""));
    }

    #[tokio::test]
    async fn new_mfa_enrolment_over_active_mfa_needs_reauth_and_keeps_it() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let secret = justdns_auth::mfa::generate_secret();
        let codes = justdns_auth::mfa::generate_recovery_codes();
        state.users.begin_mfa("admin", &secret, &codes, None).unwrap();
        state.users.confirm_mfa("admin").unwrap();
        let cookie = cookie_for(&state, "admin");
        let users = state.users.clone();
        let app = router(state);
        let begin = |body: &'static str| {
            Request::post("/api/account/mfa/begin")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(body))
                .unwrap()
        };
        let res = send(&app, begin("")).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        // H4: password alone no longer suffices — a TOTP/recovery code is required too.
        let res = send(&app, begin(r#"{"password":"hunter2hunter2"}"#)).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        let body = format!(
            r#"{{"password":"hunter2hunter2","code":"{}"}}"#,
            codes[1]
        );
        let res = send(
            &app,
            Request::post("/api/account/mfa/begin")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(body))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        // The confirmed factor is still in force.
        assert!(users.mfa_enabled("admin"));
        assert!(users.consume_recovery("admin", &codes[0]));
    }

    #[tokio::test]
    async fn restore_keeps_live_secrets_the_backup_left_blank() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let mut live = state.config.get();
        live.notifications.methods = vec![justdns_config::Method {
            id: "m-test".to_owned(),
            enabled: true,
            kind: MethodKind::Webhook,
            webhook: justdns_config::WebhookMethod {
                url: "https://hooks.example/secret".to_owned(),
                ..Default::default()
            },
            ..Default::default()
        }];
        live.metrics_token = "metrics-secret-token".into();
        live.backup_sync.password = "share-pass".into();
        state.config.set(live).unwrap();
        let cookie = cookie_for(&state, "admin");
        let config = state.config.clone();
        let app = router(state);

        let backup = bytes_of(
            send(
                &app,
                Request::post("/api/backup")
                    .header("content-type", "application/json")
                    .header("cookie", &cookie)
                    .body(Body::from(r#"{"password":"backup-pass-123"}"#))
                    .unwrap(),
            )
            .await,
        )
        .await;
        let body = serde_json::json!({
            "file": base64::engine::general_purpose::STANDARD.encode(&backup),
            "password": "backup-pass-123",
        })
        .to_string();
        let res = send(
            &app,
            Request::post("/api/backup/restore")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(body))
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        let after = config.get();
        assert_eq!(
            after.notifications.methods[0].webhook.url,
            "https://hooks.example/secret"
        );
        // The legacy field is mirrored from that method, for an older cluster node.
        assert_eq!(
            after.notifications.webhook_url,
            "https://hooks.example/secret"
        );
        assert_eq!(after.metrics_token, "metrics-secret-token");
        assert_eq!(after.backup_sync.password, "share-pass");
    }

    #[tokio::test]
    async fn client_allow_and_share_are_role_gated() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("bob", "viewerpass12", Role::Viewer, false)
            .unwrap();
        let viewer = cookie_for(&state, "bob");
        let app = router(state);
        let allow = |cookie: Option<&str>| {
            let mut req =
                Request::post("/api/clients/allow").header("content-type", "application/json");
            if let Some(cookie) = cookie {
                req = req.header("cookie", cookie);
            }
            req.body(Body::from(r#"{"client":"10.0.0.5","domain":"a.example"}"#))
                .unwrap()
        };
        let share = |cookie: Option<&str>| {
            let mut req = Request::get("/api/clients/share");
            if let Some(cookie) = cookie {
                req = req.header("cookie", cookie);
            }
            req.body(Body::empty()).unwrap()
        };

        assert_eq!(
            send(&app, allow(None)).await.status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(&app, share(None)).await.status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(&app, allow(Some(&viewer))).await.status(),
            StatusCode::FORBIDDEN
        );
        let res = send(&app, share(Some(&viewer))).await;
        assert_eq!(res.status(), StatusCode::OK);
        let body: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
        assert!(body["devices"].as_array().unwrap().is_empty(), "{body}");
        assert!(body["fromMs"].as_i64().unwrap() < body["toMs"].as_i64().unwrap());
    }

    #[tokio::test]
    async fn client_allow_targets_the_device_or_creates_one() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("ed", "editorpass12", Role::Editor, false)
            .unwrap();
        state
            .clients
            .set("10.0.1.0/24", "Kinder", None, DeviceKind::Other)
            .unwrap();
        let cookie = cookie_for(&state, "ed");
        let app = router(state.clone());
        let post = |json: &'static str| {
            Request::post("/api/clients/allow")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(json))
                .unwrap()
        };

        // Inside a named range: lands on that device.
        let res = send(&app, post(r#"{"client":"10.0.1.7","domain":"A.Example."}"#)).await;
        assert_eq!(res.status(), StatusCode::OK);
        let body: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
        assert_eq!(body["target"], "10.0.1.0/24");
        assert_eq!(body["added"], true);
        let res = send(&app, post(r#"{"client":"10.0.1.7","domain":"a.example"}"#)).await;
        let body: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
        assert_eq!(body["added"], false, "re-allow adds nothing");

        // Unnamed address: a device of its own.
        let res = send(&app, post(r#"{"client":"10.0.2.9","domain":"b.example"}"#)).await;
        assert_eq!(res.status(), StatusCode::OK);
        let devices = state.clients.view();
        let kids = devices.iter().find(|d| d.target == "10.0.1.0/24").unwrap();
        assert_eq!(kids.policy.allow, vec!["a.example".to_owned()]);
        let fresh = devices.iter().find(|d| d.target == "10.0.2.9").unwrap();
        assert_eq!(fresh.policy.allow, vec!["b.example".to_owned()]);
        assert!(state.lists.view().allow.is_empty(), "global list untouched");

        // Entfernen: Gerät, danach 404, ohne Ziel 400.
        let del = |json: &'static str| {
            Request::delete("/api/clients/allow")
                .header("content-type", "application/json")
                .header("cookie", &cookie)
                .body(Body::from(json))
                .unwrap()
        };
        let res = send(&app, del(r#"{"target":"10.0.2.9","domain":"b.example"}"#)).await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        assert!(
            state
                .clients
                .view()
                .iter()
                .find(|d| d.target == "10.0.2.9")
                .unwrap()
                .policy
                .allow
                .is_empty()
        );
        let res = send(&app, del(r#"{"target":"10.0.2.9","domain":"b.example"}"#)).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let res = send(&app, del(r#"{"domain":"b.example"}"#)).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Bad input.
        let res = send(&app, post(r#"{"client":"nope","domain":"b.example"}"#)).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let res = send(
            &app,
            post(r#"{"client":"10.0.2.9","domain":"not a host!!"}"#),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Read-only follower refuses it.
        make_follower(&state);
        let res = send(&app, post(r#"{"client":"10.0.2.9","domain":"c.example"}"#)).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn client_share_groups_by_device_over_a_day() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let now = now_ms() as i64;
        let at = |client, source, ms_ago: i64| {
            let mut event = sample(client, "x.example", source);
            event.at_ms = now - ms_ago;
            event
        };
        store.record(at(
            Ipv4Addr::new(10, 0, 1, 1),
            QuerySource::Upstream,
            60_000,
        ));
        store.record(at(Ipv4Addr::new(10, 0, 1, 2), QuerySource::Blocked, 60_000));
        store.record(at(Ipv4Addr::new(10, 0, 1, 2), QuerySource::Cache, 60_000));
        store.record(at(Ipv4Addr::new(10, 0, 3, 3), QuerySource::Blocked, 60_000));
        // Older than 24 h: not counted.
        store.record(at(
            Ipv4Addr::new(10, 0, 3, 3),
            QuerySource::Blocked,
            MS_PER_DAY + 60_000,
        ));
        store.flush_blocking();
        let state = test_state(store);
        state
            .clients
            .set("10.0.1.0/24", "Kinder", None, DeviceKind::Other)
            .unwrap();
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        let cookie = cookie_for(&state, "admin");
        let app = router(state);
        let res = send(
            &app,
            Request::get("/api/clients/share")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        let body: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
        let devices = body["devices"].as_array().unwrap();
        assert_eq!(devices.len(), 2, "{body}");
        assert_eq!(devices[0]["target"], "10.0.1.0/24");
        assert_eq!(devices[0]["total"], 3);
        assert_eq!(devices[0]["blocked"], 1);
        assert_eq!(devices[1]["target"], "10.0.3.3");
        assert_eq!(devices[1]["total"], 1);
        assert_eq!(devices[1]["blocked"], 1);
    }

    #[tokio::test]
    async fn list_hits_count_a_day_per_list_and_need_a_session() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let now = now_ms() as i64;
        let blocked = |list: Option<&str>, ms_ago: i64| {
            let mut event = sample(
                Ipv4Addr::new(10, 0, 0, 1),
                "x.example",
                QuerySource::Blocked,
            );
            event.at_ms = now - ms_ago;
            event.block_list = list.map(str::to_owned);
            event
        };
        store.record(blocked(Some("sub-1"), 60_000));
        store.record(blocked(Some("sub-1"), 120_000));
        store.record(blocked(Some("ads"), 60_000));
        store.record(blocked(None, 60_000));
        // Older than 24 h: not counted.
        store.record(blocked(Some("ads"), MS_PER_DAY + 60_000));
        store.flush_blocking();
        let state = test_state(store);
        state.users.create_admin("admin", "hunter2hunter2").unwrap();
        state
            .users
            .add_user("bob", "viewerpass12", Role::Viewer, false)
            .unwrap();
        let viewer = cookie_for(&state, "bob");
        let app = router(state);
        let get = |cookie: Option<&str>| {
            let mut req = Request::get("/api/lists/hits");
            if let Some(cookie) = cookie {
                req = req.header("cookie", cookie);
            }
            req.body(Body::empty()).unwrap()
        };
        assert_eq!(
            send(&app, get(None)).await.status(),
            StatusCode::UNAUTHORIZED
        );
        let res = send(&app, get(Some(&viewer))).await;
        assert_eq!(res.status(), StatusCode::OK);
        let body: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
        assert!(body["fromMs"].as_i64().unwrap() < body["toMs"].as_i64().unwrap());
        let lists = body["lists"].as_array().unwrap();
        assert_eq!(lists.len(), 2, "{body}");
        assert_eq!(lists[0]["list"], "sub-1");
        assert_eq!(lists[0]["count"], 2);
        assert_eq!(lists[1]["list"], "ads");
        assert_eq!(lists[1]["count"], 1);
    }

    mod justzone_api {
        use super::*;

        fn json_req(method: Method, path: &str, cookie: &str, body: &str) -> Request<Body> {
            Request::builder()
                .method(method)
                .uri(path)
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(body.to_owned()))
                .unwrap()
        }

        fn admin_state() -> (AppState, String) {
            let (store, _writer) = Store::in_memory(100).unwrap();
            let state = test_state(store);
            state.users.create_admin("admin", "hunter2hunter2").unwrap();
            let cookie = cookie_for(&state, "admin");
            state
                .config
                .update(|s| s.modules.just_zone.enabled = true)
                .unwrap();
            state.zones.refresh();
            (state, cookie)
        }

        async fn body_json(res: Response<Body>) -> serde_json::Value {
            let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
                .await
                .unwrap();
            serde_json::from_slice(&bytes).unwrap()
        }

        const ZONE: &str = r#"{"name":"Home.Example","defaultTtl":60,"unknown":"forward","records":[
            {"label":"nas","kind":"address","ips":["192.168.20.5"],"aliases":["box"]},
            {"label":"*.apps","kind":"address","ips":["192.168.20.7"]},
            {"label":"www","kind":"cname","target":"example.com","ttl":300}]}"#;

        #[tokio::test]
        async fn zones_answer_sync_and_back_up() {
            let (state, cookie) = admin_state();
            state
                .rewrites
                .set_alias("box", &["192.168.20.6".to_owned()])
                .unwrap();
            let app = router(state.clone());
            let res = send(
                &app,
                json_req(Method::POST, "/api/justzone/zones", &cookie, ZONE),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);

            let res = send(
                &app,
                json_req(
                    Method::GET,
                    "/api/justzone/test?name=grafana.apps.home.example",
                    &cookie,
                    "",
                ),
            )
            .await;
            let test = body_json(res).await;
            assert_eq!(test["verdict"], "zone");
            assert_eq!(test["entry"], "*.apps.home.example");

            let res = send(
                &app,
                json_req(
                    Method::GET,
                    "/api/justzone/test?name=nas.home.example",
                    &cookie,
                    "",
                ),
            )
            .await;
            let test = body_json(res).await;
            assert_eq!(
                test["answer"],
                serde_json::json!(["192.168.20.5", "192.168.20.6"])
            );

            // Same zone twice refused.
            let res = send(
                &app,
                json_req(Method::POST, "/api/justzone/zones", &cookie, ZONE),
            )
            .await;
            assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);

            // Address object in use: delete refused, rename followed.
            let res = send(
                &app,
                json_req(Method::DELETE, "/api/aliases", &cookie, r#"{"name":"box"}"#),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CONFLICT);
            let res = send(
                &app,
                json_req(
                    Method::PUT,
                    "/api/aliases",
                    &cookie,
                    r#"{"oldName":"box","name":"kiste","ips":["192.168.20.6"]}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(state.zones.snapshot()[0].records[0].aliases, ["kiste"]);

            // Synced and backed up.
            let collections = ha_collections(&state);
            let synced = &collections["zone"]["home.example"];
            assert!(ha_entity_readable("zone", synced));
            assert!(!ha_entity_readable(
                "zone",
                &serde_json::json!({"name": "justdns"})
            ));
            assert_eq!(
                build_backup(&state).unwrap().zones.map(|z| z.len()),
                Some(1)
            );

            // Rewrite shadows an entry.
            state
                .rewrites
                .set("nas.home.example", &["10.0.0.9".to_owned()])
                .unwrap();
            let res = send(&app, json_req(Method::GET, "/api/justzone", &cookie, "")).await;
            let view = body_json(res).await;
            assert_eq!(view["shadowed"], serde_json::json!(["nas.home.example"]));

            // Module off: nothing answers.
            state
                .config
                .update(|s| s.modules.just_zone.enabled = false)
                .unwrap();
            state.zones.refresh();
            let res = send(
                &app,
                json_req(
                    Method::GET,
                    "/api/justzone/test?name=www.home.example",
                    &cookie,
                    "",
                ),
            )
            .await;
            assert_eq!(body_json(res).await["verdict"], "off");

            let res = send(
                &app,
                json_req(
                    Method::DELETE,
                    "/api/justzone/zones/home.example",
                    &cookie,
                    "",
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert!(state.zones.snapshot().is_empty());
        }

        #[tokio::test]
        async fn viewers_read_but_cannot_write() {
            let (state, _admin) = admin_state();
            state
                .users
                .add_user("bob", "viewerpass12", Role::Viewer, false)
                .unwrap();
            let cookie = cookie_for(&state, "bob");
            let app = router(state.clone());
            let res = send(
                &app,
                json_req(
                    Method::POST,
                    "/api/justzone/zones",
                    &cookie,
                    r#"{"name":"lan"}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            let res = send(&app, json_req(Method::GET, "/api/justzone", &cookie, "")).await;
            assert_eq!(res.status(), StatusCode::OK);
        }

        #[tokio::test]
        async fn replace_skips_invalid_zones() {
            let (state, _) = admin_state();
            let good: justdns_zone::Zone = serde_json::from_str(
                r#"{"name":"lan","records":[{"label":"a","ips":["10.0.0.1"]}]}"#,
            )
            .unwrap();
            let bad: justdns_zone::Zone = serde_json::from_str(r#"{"name":"justdns"}"#).unwrap();
            state.zones.replace(vec![bad, good]).unwrap();
            let names: Vec<String> = state.zones.snapshot().into_iter().map(|z| z.name).collect();
            assert_eq!(names, ["lan"]);
        }
    }

    mod justport_api {
        use super::*;
        use justdns_dns::portal::{PortalHandler, PortalRequest};

        fn json_req(method: Method, path: &str, cookie: &str, body: &str) -> Request<Body> {
            Request::builder()
                .method(method)
                .uri(path)
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(body.to_owned()))
                .unwrap()
        }

        fn admin_state() -> (AppState, String) {
            let (store, _writer) = Store::in_memory(100).unwrap();
            let state = test_state(store);
            state.users.create_admin("admin", "hunter2hunter2").unwrap();
            let cookie = cookie_for(&state, "admin");
            state
                .config
                .update(|s| {
                    s.modules.just_port.enabled = true;
                    s.portal.server_ipv4 = "192.168.1.5".into();
                })
                .unwrap();
            state.port.refresh();
            (state, cookie)
        }

        fn entry(name: &str, target: &str) -> justport::PortEntry {
            justport::PortEntry {
                name: name.into(),
                kind: justport::PortKind::Web,
                target: target.into(),
                enabled: true,
                public_name: None,
                cert: CertLink::default(),
                proxy: None,
                local_tls: false,
            }
        }

        fn tls_entry(name: &str, public: &str, cert: &str) -> justport::PortEntry {
            justport::PortEntry {
                public_name: Some(public.into()),
                cert: CertLink {
                    cert_id: Some(cert.into()),
                    acme_order_id: None,
                },
                ..entry(name, "1.2.3.4:8096")
            }
        }

        fn with_certs(mut state: AppState) -> (AppState, Arc<CertStore>, std::path::PathBuf) {
            let dir = std::env::temp_dir().join(format!(
                "justdns-web-portcert-{}-{}",
                std::process::id(),
                now_ms()
            ));
            let store = CertStore::load_or_init(&dir, None, "dns.lan", &[]).unwrap();
            state.certs = Some(store.clone());
            let acme = state.acme.clone();
            state.port.set_tls_source(
                store.clone(),
                Box::new(move |link| justacme::cert_id_of(&acme, link)),
            );
            (state, store, dir)
        }

        #[tokio::test]
        async fn acme_remove_takes_the_certificate_along() {
            let (state, cookie) = admin_state();
            let (state, store, dir) = with_certs(state);
            state
                .config
                .update(|s| s.modules.just_acme.enabled = true)
                .unwrap();
            // Expired: removed without asking the CA (no network here).
            let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
            let mut params =
                rcgen::CertificateParams::new(vec!["old.example.com".into()]).unwrap();
            params.not_before = rcgen::date_time_ymd(2020, 1, 1);
            params.not_after = rcgen::date_time_ymd(2021, 1, 1);
            let cert = params.self_signed(&key).unwrap();
            let old = store
                .store_acme(None, "old", &cert.pem(), &key.serialize_pem())
                .unwrap();
            let used = store.generate("used", "used.example.com", &[]).unwrap();
            let order = |id: &str, cert: &str| justacme::AcmeOrder {
                id: id.into(),
                name: id.into(),
                domains: vec![format!("{id}.example.com")],
                ca: justdns_acme::Ca::ZeroSsl,
                provider_id: "p".into(),
                cert_id: Some(cert.into()),
                created_ms: 0,
                auto_renew: true,
            };
            let mut data = state.acme.snapshot();
            data.orders = vec![order("old", &old), order("used", &used)];
            state.acme.import(data).unwrap();
            state
                .config
                .update(|s| s.encrypted_dns.dot_cert_id = Some(used.clone()))
                .unwrap();
            let app = router(state.clone());
            let del = |id: &str| {
                json_req(
                    Method::DELETE,
                    &format!("/api/acme/orders/{id}"),
                    &cookie,
                    "",
                )
            };

            // Certificate still selected by DoT: nothing revoked, nothing removed.
            let res = send(&app, del("used")).await;
            assert_eq!(res.status(), StatusCode::CONFLICT);
            assert!(store.exists(&used));
            assert_eq!(state.acme.snapshot().orders.len(), 2);

            let res = send(&app, del("old")).await;
            assert_eq!(res.status(), StatusCode::OK);
            assert!(!store.exists(&old), "certificate removed with its order");
            assert_eq!(state.acme.snapshot().orders.len(), 1);
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[tokio::test]
        async fn own_domain_answers_locally_and_serves_its_certificate() {
            let (state, _) = admin_state();
            let (state, store, dir) = with_certs(state);
            let id = store.generate("kino", "kino.example.com", &[]).unwrap();
            state
                .port
                .save(None, &tls_entry("kino", "Kino.Example.com.", &id))
                .unwrap();
            let saved = state.port.snapshot().remove(0);
            assert_eq!(saved.public_name.as_deref(), Some("kino.example.com"));
            // Answered here, never upstream.
            assert_eq!(
                state.port.rewriter_lookup("kino.example.com"),
                Some(vec!["192.168.1.5".parse().unwrap()])
            );
            assert!(state.port.claims("kino.example.com"));
            assert!(state.port.tls_config("kino.example.com").is_some());
            // HTTPS to the own domain goes through the reverse proxy.
            assert_eq!(
                state.port.proxy_target("kino.example.com", "/", std::net::IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 10))),
                Some(justdns_dns::proxy::ProxyTarget {
                    https: false,
                    host: "1.2.3.4".into(),
                    port: 8096,
                    path: String::new(),
                    addrs: Vec::new(),
                    options: justdns_dns::proxy::ProxyOptions::default(),
                })
            );
            assert_eq!(state.port.proxy_target("kino.justdns", "/", std::net::IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 10))), None);
            // HTTP of both names leads to the own domain over HTTPS.
            for host in ["kino.example.com", "kino.justdns"] {
                let answer = state
                    .port
                    .serve(PortalRequest {
                        method: "GET".into(),
                        path: "/a".into(),
                        query: "x=1".into(),
                        host: host.into(),
                        cookie: None,
                        accept_language: None,
                        body: axum::body::Bytes::new(),
                        client: "192.168.1.20".parse().unwrap(),
                        https: false,
                        origin: None,
                        proxied: false,
                    })
                    .await;
                assert_eq!(answer.status, 302);
                assert!(answer.headers.iter().any(
                    |(k, v)| *k == "location" && v == "https://kino.example.com/a?x=1"
                ));
            }
            // Short name: the certificate does not cover it, so refused as before.
            assert!(state.port.tls_config("kino.justdns").is_none());
            assert!(state.port.refuse_tls("kino.justdns"));
            // Certificate gone: nothing served, HTTP still redirects.
            std::fs::remove_dir_all(dir.join(&id)).unwrap();
            state.port.reload_certs();
            let answer = state
                .port
                .serve(PortalRequest {
                    method: "GET".into(),
                    path: "/a".into(),
                    query: String::new(),
                    host: "kino.justdns".into(),
                    cookie: None,
                    accept_language: None,
                    body: axum::body::Bytes::new(),
                    client: "192.168.1.20".parse().unwrap(),
                    https: false,
                    origin: None,
                    proxied: false,
                })
                .await;
            assert!(
                answer
                    .headers
                    .iter()
                    .any(|(k, v)| *k == "location" && v == "http://1.2.3.4:8096/a")
            );
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[tokio::test]
        async fn proxy_gate_checks_access_and_login() {
            use justdns_dns::portal::{Gate, GateRequest};
            use justport_proxy::{AuthMode, ProxySettings};
            let (state, _) = admin_state();
            let (state, store, dir) = with_certs(state);
            let id = store.generate("kino", "kino.example.com", &[]).unwrap();
            let mut settings = ProxySettings::default();
            settings.access.networks = vec!["192.168.1.0/24".into()];
            settings.auth.mode = AuthMode::Basic;
            settings.auth.basic_user = "gast".into();
            settings.auth.basic_hash = justdns_auth::hash_secret("pw").unwrap();
            let mut entry = tls_entry("kino", "kino.example.com", &id);
            entry.proxy = Some(settings.clone());
            state.port.save(None, &entry).unwrap();
            let request = |client: &str, authorization: Option<&str>, cookie: Option<&str>| GateRequest {
                client: client.parse().unwrap(),
                method: "GET".into(),
                path: "/a?x=1".into(),
                cookie: cookie.map(str::to_owned),
                authorization: authorization.map(str::to_owned),
                accept_language: None,
            };
            let status = |gate: &Gate| match gate {
                Gate::Answer(answer) => answer.status,
                Gate::Pass(_) => 200,
            };
            let host = "kino.example.com";
            let gate = state.port.proxy_gate(host, request("10.0.0.1", None, None)).await;
            assert_eq!(status(&gate), 403);
            let gate = state.port.proxy_gate(host, request("192.168.1.20", None, None)).await;
            assert_eq!(status(&gate), 401);
            let gate = state
                .port
                .proxy_gate(host, request("192.168.1.20", Some("Basic Z2FzdDp4"), None))
                .await;
            assert_eq!(status(&gate), 401);
            let gate = state
                .port
                .proxy_gate(host, request("192.168.1.20", Some("Basic Z2FzdDpwdw=="), None))
                .await;
            assert!(matches!(gate, Gate::Pass(ref admit) if admit.strip_authorization));
            // Hash never shown.
            let shown = serde_json::to_value(justport::view(&state)).unwrap();
            assert!(!shown.to_string().contains("argon2"), "{shown}");

            // JustDNS login: redirect, login page, session.
            settings.auth = Default::default();
            settings.auth.mode = AuthMode::Justdns;
            entry.proxy = Some(settings);
            state.port.save(Some("kino"), &entry).unwrap();
            let gate = state.port.proxy_gate(host, request("192.168.1.20", None, None)).await;
            let Gate::Answer(answer) = gate else {
                panic!("not redirected")
            };
            assert_eq!(answer.status, 303);
            assert!(answer.headers.iter().any(|(k, v)| *k == "location"
                && v == "/.justport/login?next=/a%3Fx%3D1"));
            let login = |body: &'static str| PortalRequest {
                method: "POST".into(),
                path: "/.justport/login".into(),
                query: String::new(),
                host: host.into(),
                cookie: None,
                accept_language: None,
                body: axum::body::Bytes::from_static(body.as_bytes()),
                client: "192.168.1.20".parse().unwrap(),
                https: true,
                origin: None,
                proxied: true,
            };
            let answer = state
                .port
                .serve(login("username=admin&password=wrong&next=%2Fa"))
                .await;
            assert_eq!(answer.status, 401);
            assert!(answer.headers.iter().any(
                |(k, v)| *k == "cross-origin-opener-policy" && v == "same-origin"
            ));
            // Foreign origin (login CSRF) and a request off the proxy path.
            let mut foreign = login("username=admin&password=hunter2hunter2&next=%2Fa");
            foreign.origin = Some("https://evil.example".into());
            assert_eq!(state.port.serve(foreign).await.status, 403);
            let mut direct = login("username=admin&password=hunter2hunter2&next=%2Fa");
            direct.proxied = false;
            assert_ne!(state.port.serve(direct).await.status, 303);
            let answer = state
                .port
                .serve(login("username=admin&password=hunter2hunter2&next=%2Fa"))
                .await;
            assert_eq!(answer.status, 303);
            let cookie = answer
                .headers
                .iter()
                .find(|(k, _)| *k == "set-cookie")
                .map(|(_, v)| v.split(';').next().unwrap().to_owned())
                .unwrap();
            assert!(cookie.starts_with("__Host-justport="));
            let gate = state
                .port
                .proxy_gate(host, request("192.168.1.20", None, Some(&format!("a=1; {cookie}"))))
                .await;
            assert!(matches!(gate, Gate::Pass(ref admit) if admit.strip_cookie.is_some()));
            // Password reset ends the proxy login.
            state.port.end_sessions("admin");
            let gate = state
                .port
                .proxy_gate(host, request("192.168.1.20", None, Some(&cookie)))
                .await;
            assert!(matches!(gate, Gate::Answer(_)));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[tokio::test]
        async fn https_fields_are_checked() {
            let (state, cookie) = admin_state();
            let (state, store, dir) = with_certs(state);
            let id = store.generate("a", "a.example.com", &[]).unwrap();
            let app = router(state.clone());
            let post =
                |body: String| json_req(Method::POST, "/api/justport/entries", &cookie, &body);
            for (body, want) in [
                // Unknown certificate.
                (
                    r#"{"name":"a","kind":"web","target":"1.2.3.4:80","publicName":"a.example.com","certId":"nope"}"#.to_owned(),
                    StatusCode::BAD_REQUEST,
                ),
                // Domain without certificate.
                (
                    r#"{"name":"a","kind":"web","target":"1.2.3.4:80","publicName":"a.example.com"}"#.to_owned(),
                    StatusCode::UNPROCESSABLE_ENTITY,
                ),
                // Certificate without domain.
                (
                    format!(r#"{{"name":"a","kind":"web","target":"1.2.3.4:80","certId":"{id}"}}"#),
                    StatusCode::UNPROCESSABLE_ENTITY,
                ),
                // .justdns as own domain.
                (
                    format!(r#"{{"name":"a","kind":"web","target":"1.2.3.4:80","publicName":"b.justdns","certId":"{id}"}}"#),
                    StatusCode::UNPROCESSABLE_ENTITY,
                ),
                // Not a web service.
                (
                    format!(r#"{{"name":"a","kind":"minecraft","target":"1.2.3.4","publicName":"a.example.com","certId":"{id}"}}"#),
                    StatusCode::UNPROCESSABLE_ENTITY,
                ),
                (
                    format!(r#"{{"name":"a","kind":"web","target":"1.2.3.4:80","publicName":"a.example.com","certId":"{id}"}}"#),
                    StatusCode::CREATED,
                ),
                // Certificate does not cover the domain.
                (
                    format!(r#"{{"name":"z","kind":"web","target":"1.2.3.4:80","publicName":"z.example.com","certId":"{id}"}}"#),
                    StatusCode::UNPROCESSABLE_ENTITY,
                ),
                // Same own domain twice.
                (
                    format!(r#"{{"name":"b","kind":"web","target":"1.2.3.4:80","publicName":"a.example.com","certId":"{id}"}}"#),
                    StatusCode::UNPROCESSABLE_ENTITY,
                ),
            ] {
                let res = send(&app, post(body.clone())).await;
                assert_eq!(res.status(), want, "{body}");
            }
            // PUT without HTTPS keys keeps the part, empty removes it.
            let put = |body: &str| json_req(Method::PUT, "/api/justport/entries/a", &cookie, body);
            let res = send(
                &app,
                put(r#"{"name":"a","kind":"web","target":"1.2.3.5:80"}"#),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            let a = |state: &AppState| {
                state
                    .port
                    .snapshot()
                    .into_iter()
                    .find(|e| e.name == "a")
                    .unwrap()
            };
            assert_eq!(a(&state).public_name.as_deref(), Some("a.example.com"));
            assert_eq!(a(&state).target, "http://1.2.3.5");
            // Linked certificate cannot be deleted.
            let res = send(
                &app,
                json_req(Method::DELETE, &format!("/api/certs/{id}"), &cookie, ""),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CONFLICT);
            // Domain taken by a manual rewrite.
            state
                .rewrites
                .set_many(&["c.example.com".into()], &["10.0.0.1".into()], &[])
                .unwrap();
            let res = send(
                &app,
                post(format!(
                    r#"{{"name":"c","kind":"web","target":"1.2.3.4:80","publicName":"c.example.com","certId":"{id}"}}"#
                )),
            )
            .await;
            assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
            // Check only: domain without certificate passes, nothing stored.
            let before = state.port.snapshot().len();
            let res = send(
                &app,
                json_req(
                    Method::POST,
                    "/api/justport/entries?check=1",
                    &cookie,
                    r#"{"name":"d","kind":"web","target":"1.2.3.4:80","publicName":"d.example.com"}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(state.port.snapshot().len(), before);
            let res = send(
                &app,
                json_req(
                    Method::PUT,
                    "/api/justport/entries/a",
                    &cookie,
                    r#"{"name":"a","kind":"web","target":"1.2.3.5:80","publicName":""}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            let a = state
                .port
                .snapshot()
                .into_iter()
                .find(|e| e.name == "a")
                .unwrap();
            assert!(a.public_name.is_none() && a.cert.is_empty());
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn old_file_without_https_fields_loads() {
            let entry: justport::PortEntry = serde_json::from_str(
                r#"{"name":"kino","kind":"web","target":"http://1.2.3.4:8096","enabled":true}"#,
            )
            .unwrap();
            assert!(entry.public_name.is_none() && entry.cert.is_empty());
            let json = serde_json::to_string(&entry).unwrap();
            assert!(
                !json.contains("publicName") && !json.contains("certId"),
                "{json}"
            );
        }

        fn with_local_ca(state: &AppState) -> std::path::PathBuf {
            use std::sync::atomic::{AtomicU64, Ordering};
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "justdns-web-localca-{}-{}-{}",
                std::process::id(),
                now_ms(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let ca = justdns_dns::local_ca::LocalCa::open(&dir).unwrap();
            state.home.set_local_ca(ca.clone());
            state.port.set_local_ca(ca);
            dir
        }

        fn plain_get(host: &str, https: bool) -> PortalRequest {
            PortalRequest {
                method: "GET".into(),
                path: "/a".into(),
                query: "x=1".into(),
                host: host.into(),
                cookie: None,
                accept_language: None,
                body: axum::body::Bytes::new(),
                client: "192.168.1.20".parse().unwrap(),
                https,
                origin: None,
                proxied: false,
            }
        }

        #[tokio::test]
        async fn local_https_proxies_the_short_name() {
            let (state, cookie) = admin_state();
            let dir = with_local_ca(&state);
            let app = router(state.clone());
            // Not with an own domain, only for web pages.
            for body in [
                r#"{"name":"a","kind":"minecraft","target":"1.2.3.4","localTls":true}"#,
                r#"{"name":"a","kind":"web","target":"1.2.3.4:80","publicName":"a.example.com","certId":"x","localTls":true}"#,
            ] {
                let res = app
                    .clone()
                    .oneshot(json_req(Method::POST, "/api/justport/entries", &cookie, body))
                    .await
                    .unwrap();
                assert_ne!(res.status(), StatusCode::CREATED, "{body}");
            }
            assert!(state.port.local_ca().unwrap().info().is_none());

            let res = app
                .clone()
                .oneshot(json_req(
                    Method::POST,
                    "/api/justport/entries",
                    &cookie,
                    r#"{"name":"kino","kind":"web","target":"1.2.3.4:8096","localTls":true}"#,
                ))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::CREATED);
            // Saving minted the CA and the leaf.
            let ca = state.port.local_ca().unwrap().clone();
            assert!(ca.info().is_some());
            assert_eq!(ca.leaves()[0].host, "kino.justdns");
            assert!(state.port.tls_config("kino.justdns").is_some());
            assert!(state.port.proxy_target("kino.justdns", "/", std::net::IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 10))).is_some());
            // HTTP goes to HTTPS on the short name.
            let answer = state.port.serve(plain_get("kino.justdns", false)).await;
            assert_eq!(answer.status, 302);
            assert!(answer
                .headers
                .iter()
                .any(|(k, v)| *k == "location" && v == "https://kino.justdns/a?x=1"));

            // Root download, viewers may read.
            let res = app
                .clone()
                .oneshot(json_req(
                    Method::GET,
                    "/api/justport/local-ca/justdns-ca.crt",
                    &cookie,
                    "",
                ))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            let der = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
            assert_eq!(der.to_vec(), ca.ca_der().unwrap());
            let res = app
                .clone()
                .oneshot(json_req(Method::GET, "/api/justport/local-ca/ca.key", &cookie, ""))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND);

            // A sent update without the key keeps local HTTPS.
            let res = app
                .clone()
                .oneshot(json_req(
                    Method::PUT,
                    "/api/justport/entries/kino",
                    &cookie,
                    r#"{"name":"kino","kind":"web","target":"1.2.3.5:8096"}"#,
                ))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            assert!(state.port.snapshot()[0].local_tls);

            // New root: old leaf gone, a new one on the next visit.
            let old = ca.ca_der().unwrap();
            let res = app
                .clone()
                .oneshot(json_req(Method::POST, "/api/justport/local-ca/rotate", &cookie, "{}"))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            assert_ne!(ca.ca_der().unwrap(), old);
            assert!(state.port.tls_config("kino.justdns").is_some());

            // Switched off: plain redirect, TLS refused, leaf dropped.
            let res = app
                .clone()
                .oneshot(json_req(
                    Method::PUT,
                    "/api/justport/entries/kino",
                    &cookie,
                    r#"{"name":"kino","kind":"web","target":"1.2.3.5:8096","localTls":false}"#,
                ))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            assert!(state.port.tls_config("kino.justdns").is_none());
            assert!(state.port.refuse_tls("kino.justdns"));
            assert!(state.port.proxy_target("kino.justdns", "/", std::net::IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 10))).is_none());
            assert!(ca.leaves().is_empty());
            let answer = state.port.serve(plain_get("kino.justdns", false)).await;
            assert!(answer
                .headers
                .iter()
                .any(|(k, v)| *k == "location" && v == "http://1.2.3.5:8096/a?x=1"));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[tokio::test]
        async fn local_https_and_its_ca_sync_apart() {
            let (node1, _) = admin_state();
            let dir1 = with_local_ca(&node1);
            node1
                .port
                .replace(vec![justport::PortEntry {
                    local_tls: true,
                    ..entry("kino", "1.2.3.4:8096")
                }])
                .unwrap();
            justport::tend_local_ca(&node1);
            let cols = ha_collections(&node1);
            assert!(cols["justport"]["kino"].get("localTls").is_none());
            assert_eq!(
                cols["justportLocalTls"]["kino"],
                serde_json::json!({ "localTls": true })
            );
            assert!(cols["localCa"]["ca"]["keyPem"].is_string());

            // Second node: takes the CA and the switch.
            let (node2, _) = admin_state();
            let dir2 = with_local_ca(&node2);
            ha_apply(&node2, &cols).unwrap();
            assert!(node2.port.snapshot()[0].local_tls);
            let ca1 = node1.port.local_ca().unwrap().ca_pem();
            assert_eq!(node2.port.local_ca().unwrap().ca_pem(), ca1);
            assert!(node2.port.tls_config("kino.justdns").is_some());

            // Older node rewrote the entry: the switch survives.
            let mut edited = cols.clone();
            edited.get_mut("justport").unwrap().insert(
                "kino".into(),
                serde_json::json!({"name": "kino", "kind": "web", "target": "http://1.2.3.9:8096"}),
            );
            ha_apply(&node2, &edited).unwrap();
            assert!(node2.port.snapshot()[0].local_tls);

            // A node without the store passes the CA through.
            let (node3, _) = admin_state();
            let (readable, foreign) = {
                let mut merged = cols.clone();
                let (mut readable, mut foreign) = ha_split_foreign(&merged);
                ha_route_port_tls(&mut merged, &mut readable, &mut foreign);
                ha_route_local_ca(&node3, &mut readable, &mut foreign);
                (readable, foreign)
            };
            assert!(!readable.contains_key("localCa"));
            assert!(foreign["localCa"].contains_key("ca"));
            assert!(ha_entity_readable("localCa", &cols["localCa"]["ca"]));
            assert!(!ha_entity_readable(
                "justportLocalTls",
                &serde_json::json!({ "localTls": true, "x": 1 })
            ));

            // Switch removed: plain redirect on the peer, CA kept.
            let mut cols = cols;
            cols.remove("justportLocalTls");
            cols.remove("localCa");
            ha_apply(&node2, &cols).unwrap();
            assert!(!node2.port.snapshot()[0].local_tls);
            assert_eq!(node2.port.local_ca().unwrap().ca_pem(), ca1);
            let _ = std::fs::remove_dir_all(&dir1);
            let _ = std::fs::remove_dir_all(&dir2);
        }

        #[tokio::test]
        async fn dashboard_https_syncs_to_every_node() {
            let (node1, _) = admin_state();
            node1
                .config
                .update(|s| {
                    s.web_https = justdns_config::WebHttps {
                        enabled: true,
                        cert_id: Some("c1".into()),
                        redirect_http: true,
                    };
                })
                .unwrap();
            let cols = ha_collections(&node1);
            assert_eq!(
                cols["webHttps"]["webHttps"],
                serde_json::json!({ "enabled": true, "certId": "c1", "redirectHttp": true })
            );
            // Blob keeps the default: older nodes compare the same.
            assert_eq!(
                cols["settings"]["settings"]["webHttps"],
                serde_json::to_value(justdns_config::WebHttps::default()).unwrap()
            );
            assert!(ha_entity_readable("webHttps", &cols["webHttps"]["webHttps"]));
            assert!(!ha_entity_readable("webHttps", &serde_json::json!("x")));

            // Follower takes it over.
            let (node2, _) = admin_state();
            ha_apply(&node2, &cols).unwrap();
            let web = node2.config.get().web_https;
            assert!(web.enabled && web.redirect_http);
            assert_eq!(web.cert_id.as_deref(), Some("c1"));

            // Switched off on the primary: off everywhere.
            node1
                .config
                .update(|s| s.web_https.enabled = false)
                .unwrap();
            ha_apply(&node2, &ha_collections(&node1)).unwrap();
            assert!(!node2.config.get().web_https.enabled);

            // Peer without the entry (older node): own setting kept.
            node2.config.update(|s| s.web_https.enabled = true).unwrap();
            let mut old = ha_collections(&node1);
            old.remove("webHttps");
            ha_apply(&node2, &old).unwrap();
            assert!(node2.config.get().web_https.enabled);
        }

        #[tokio::test]
        async fn portal_https_from_the_local_ca() {
            let (state, cookie) = admin_state();
            let dir = with_local_ca(&state);
            let app = router(state.clone());
            state
                .config
                .update(|s| {
                    s.modules.just_home.enabled = true;
                    s.portal.server_ipv4 = "192.168.1.5".to_owned();
                })
                .unwrap();
            let res = app
                .clone()
                .oneshot(json_req(
                    Method::POST,
                    "/api/home/portals",
                    &cookie,
                    r#"{"name":"Home","access":"public","users":[],"sections":[],"localTls":true}"#,
                ))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::CREATED);
            assert!(state.home.refresh(&state.config.get()));
            justport::tend_local_ca(&state);
            let id = state.config.get().home.portals[0].id.clone();
            let ca = state.port.local_ca().unwrap().clone();
            assert!(ca.info().is_some(), "CA created for a portal alone");
            assert!(state.home.tls_config("home.justdns").is_some());
            assert!(state.home.tls_config("other.justdns").is_none());

            // HTTP moves over, HTTPS serves the page.
            let answer = state.home.serve(plain_get("home.justdns", false)).await;
            assert_eq!(answer.status, 303);
            assert!(answer
                .headers
                .iter()
                .any(|(k, v)| *k == "location" && v == "https://home.justdns/a?x=1"));
            let page = state
                .home
                .serve(PortalRequest {
                    path: "/".into(),
                    query: String::new(),
                    ..plain_get("home.justdns", true)
                })
                .await;
            assert_eq!(page.status, 200);

            // JustPort's cleanup keeps the portal leaf.
            state.port.replace(vec![]).unwrap();
            assert!(ca.leaves().iter().any(|l| l.host == "home.justdns"));

            // An update without the key keeps the switch.
            let path = format!("/api/home/portals/{id}");
            let res = app
                .clone()
                .oneshot(json_req(
                    Method::PUT,
                    &path,
                    &cookie,
                    r#"{"name":"Home","host":"home.justdns","access":"public","users":[],"sections":[]}"#,
                ))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            assert!(state.config.get().home.portals[0].local_tls);

            // Synced apart from the settings blob.
            let cols = ha_collections(&state);
            assert!(cols["settings"]["settings"]["home"]["portals"][0]
                .get("localTls")
                .is_none());
            assert_eq!(
                cols["homeLocalTls"][&id],
                serde_json::json!({ "localTls": true })
            );
            assert!(!ha_entity_readable(
                "homeLocalTls",
                &serde_json::json!({ "localTls": false })
            ));
            let (node2, _) = admin_state();
            let dir2 = with_local_ca(&node2);
            ha_apply(&node2, &cols).unwrap();
            assert!(node2.config.get().home.portals[0].local_tls);
            let mut gone = cols.clone();
            gone.remove("homeLocalTls");
            ha_apply(&node2, &gone).unwrap();
            assert!(!node2.config.get().home.portals[0].local_tls);

            // Switched off: plain page, no certificate, leaf dropped.
            let res = app
                .clone()
                .oneshot(json_req(
                    Method::PUT,
                    &path,
                    &cookie,
                    r#"{"name":"Home","host":"home.justdns","access":"public","users":[],"sections":[],"localTls":false}"#,
                ))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            state.home.refresh(&state.config.get());
            assert!(state.home.tls_config("home.justdns").is_none());
            assert!(ca.leaves().is_empty());
            let page = state
                .home
                .serve(PortalRequest {
                    path: "/".into(),
                    query: String::new(),
                    ..plain_get("home.justdns", false)
                })
                .await;
            assert_eq!(page.status, 200);
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::remove_dir_all(&dir2);
        }

        #[tokio::test]
        async fn https_part_syncs_in_its_own_collection() {
            let (node1, _) = admin_state();
            node1
                .port
                .replace(vec![tls_entry("kino", "kino.example.com", "wild")])
                .unwrap();
            let cols = ha_collections(&node1);
            let plain = &cols["justport"]["kino"];
            assert!(plain.get("publicName").is_none() && plain.get("certId").is_none());
            assert_eq!(
                cols["justportCert"]["kino"]["publicName"],
                "kino.example.com"
            );
            assert_eq!(cols["justportCert"]["kino"]["certId"], "wild");

            let (node2, _) = admin_state();
            ha_apply(&node2, &cols).unwrap();
            let entry = node2.port.snapshot().remove(0);
            assert_eq!(entry.public_name.as_deref(), Some("kino.example.com"));
            assert_eq!(entry.cert.cert_id.as_deref(), Some("wild"));

            // Older node edits the entry without the HTTPS part: it survives.
            let mut edited = cols.clone();
            edited.get_mut("justport").unwrap().insert(
                "kino".into(),
                serde_json::json!({"name": "kino", "kind": "web", "target": "http://1.2.3.9:8096"}),
            );
            ha_apply(&node2, &edited).unwrap();
            let entry = node2.port.snapshot().remove(0);
            assert_eq!(entry.target, "http://1.2.3.9:8096");
            assert_eq!(entry.public_name.as_deref(), Some("kino.example.com"));

            // Part removed: link gone on the peer.
            let mut cols = cols;
            cols.remove("justportCert");
            ha_apply(&node2, &cols).unwrap();
            assert!(node2.port.snapshot()[0].public_name.is_none());
        }

        #[tokio::test]
        async fn gated_https_never_syncs_without_its_gate() {
            use justport_proxy::ProxySettings;
            let (node1, _) = admin_state();
            let mut gated = tls_entry("kino", "kino.example.com", "wild");
            let mut proxy = ProxySettings::default();
            proxy.access.networks = vec!["192.168.1.0/24".into()];
            gated.proxy = Some(proxy);
            let open = tls_entry("bad", "bad.example.com", "wild");
            node1.port.replace(vec![gated, open]).unwrap();
            let cols = ha_collections(&node1);
            // Older nodes know only "justportCert": no HTTPS there, no bypass.
            assert!(!cols["justportCert"].contains_key("kino"));
            assert_eq!(cols["justportGatedCert"]["kino"]["certId"], "wild");
            assert!(cols["justportCert"].contains_key("bad"));

            let (node2, _) = admin_state();
            ha_apply(&node2, &cols).unwrap();
            let kino = |node: &AppState| {
                node.port
                    .snapshot()
                    .into_iter()
                    .find(|e| e.name == "kino")
                    .unwrap()
            };
            let entry = kino(&node2);
            assert_eq!(entry.public_name.as_deref(), Some("kino.example.com"));
            assert!(justport_proxy::is_gated(entry.proxy.as_ref()));

            // Gate part missing: HTTPS dropped too (fail closed).
            let mut cols = cols;
            cols.remove("justportProxy");
            ha_apply(&node2, &cols).unwrap();
            let entry = kino(&node2);
            assert!(entry.public_name.is_none() && entry.proxy.is_none());
        }

        #[test]
        fn https_parts_follow_their_entry() {
            let mut merged: BTreeMap<String, ha::Collection> = BTreeMap::new();
            let part = serde_json::json!({"publicName": "a.example.com", "certId": "wild"});
            merged.entry("justport".into()).or_default().insert(
                "a".into(),
                serde_json::json!({"name": "a", "kind": "web", "target": "http://1.2.3.4"}),
            );
            merged.entry("justport".into()).or_default().insert(
                "f".into(),
                serde_json::json!({"name": "f", "kind": "future", "target": "x"}),
            );
            let parts = merged.entry("justportCert".into()).or_default();
            parts.insert("a".into(), part.clone());
            parts.insert("f".into(), part.clone());
            parts.insert("gone".into(), part);

            let (mut readable, mut foreign) = ha_split_foreign(&merged);
            ha_route_port_tls(&mut merged, &mut readable, &mut foreign);
            assert!(readable["justportCert"].contains_key("a"));
            assert!(foreign["justportCert"].contains_key("f"), "passes through");
            assert!(
                !merged["justportCert"].contains_key("gone"),
                "orphan dropped"
            );
        }

        #[test]
        fn invalid_synced_entries_stay_foreign() {
            let good = serde_json::to_value(entry("kino", "1.2.3.4:8096")).unwrap();
            let bad = serde_json::to_value(entry("kino", "http://x.justdns")).unwrap();
            assert!(ha_entity_readable("justport", &good));
            assert!(!ha_entity_readable("justport", &bad));
        }

        #[tokio::test]
        async fn replace_ignores_order_and_keeps_names_sorted() {
            let (state, _) = admin_state();
            let a = entry("a", "1.2.3.4:80");
            let b = entry("b", "1.2.3.5:80");
            state.port.replace(vec![b.clone(), a.clone()]).unwrap();
            let names: Vec<String> = state.port.snapshot().into_iter().map(|e| e.name).collect();
            assert_eq!(names, ["a", "b"]);
            // Same set, other order: nothing to store.
            state.port.replace(vec![b, a]).unwrap();
            assert_eq!(state.port.snapshot()[0].name, "a");
        }

        #[tokio::test]
        async fn existing_entry_stays_editable_after_a_rewrite_appears() {
            let (state, _) = admin_state();
            state
                .port
                .save(None, &entry("kino", "1.2.3.4:8096"))
                .unwrap();
            state
                .port
                .rewriter_set_manual("kino.justdns", "10.0.0.9".parse().unwrap());
            let mut off = entry("kino", "1.2.3.4:8096");
            off.enabled = false;
            assert!(state.port.save(Some("kino"), &off).is_ok());
            assert!(state.port.save(None, &entry("kino2", "1.2.3.4:1")).is_ok());
        }

        #[tokio::test]
        async fn entries_redirect_sync_and_back_up() {
            let (state, cookie) = admin_state();
            let app = router(state.clone());
            let res = send(
                &app,
                json_req(
                    Method::POST,
                    "/api/justport/entries",
                    &cookie,
                    r#"{"name":"Kino","kind":"web","target":"192.168.1.40:8096/web/","enabled":true}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            assert_eq!(
                state.port.rewriter_lookup("kino.justdns"),
                Some(vec!["192.168.1.5".parse().unwrap()])
            );

            // Redirect keeps path and query.
            assert!(state.port.claims("kino.justdns"));
            assert!(state.port.refuse_tls("kino.justdns"));
            let answer = state
                .port
                .serve(PortalRequest {
                    method: "GET".into(),
                    path: "/".into(),
                    query: "x=1".into(),
                    host: "kino.justdns".into(),
                    cookie: None,
                    accept_language: None,
                    body: axum::body::Bytes::new(),
                    client: "192.168.1.20".parse().unwrap(),
                    https: false,
                    origin: None,
                    proxied: false,
                })
                .await;
            assert_eq!(answer.status, 302);
            assert!(
                answer
                    .headers
                    .iter()
                    .any(|(k, v)| *k == "location" && v == "http://192.168.1.40:8096/web/?x=1")
            );

            // Same name twice refused.
            let res = send(
                &app,
                json_req(
                    Method::POST,
                    "/api/justport/entries",
                    &cookie,
                    r#"{"name":"kino","kind":"other","target":"192.168.1.41","enabled":true}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);

            // Synced as its own collection.
            let collections = ha_collections(&state);
            assert!(collections["justport"].contains_key("kino"));
            assert!(ha_entity_readable(
                "justport",
                &collections["justport"]["kino"]
            ));

            // Backed up.
            let backup = build_backup(&state).unwrap();
            assert_eq!(backup.justport.len(), 1);

            // Module off: name gone, no redirect.
            state
                .config
                .update(|s| s.modules.just_port.enabled = false)
                .unwrap();
            state.port.refresh();
            assert!(state.port.rewriter_lookup("kino.justdns").is_none());
            assert!(!state.port.claims("kino.justdns"));

            // Delete.
            let res = send(
                &app,
                json_req(Method::DELETE, "/api/justport/entries/kino", &cookie, ""),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert!(state.port.snapshot().is_empty());
        }

        #[tokio::test]
        async fn viewers_read_but_cannot_write() {
            let (state, _admin) = admin_state();
            state
                .users
                .add_user("bob", "viewerpass12", Role::Viewer, false)
                .unwrap();
            let cookie = cookie_for(&state, "bob");
            let app = router(state.clone());
            let res = send(
                &app,
                json_req(
                    Method::POST,
                    "/api/justport/entries",
                    &cookie,
                    r#"{"name":"kino","kind":"web","target":"192.168.1.40:8096","enabled":true}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            let res = send(
                &app,
                Request::get("/api/justport")
                    .header("cookie", &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
        }

        #[tokio::test]
        async fn justhome_and_justport_names_do_not_overlap() {
            let (state, cookie) = admin_state();
            let app = router(state.clone());
            let res = send(
                &app,
                json_req(
                    Method::POST,
                    "/api/justport/entries",
                    &cookie,
                    r#"{"name":"home","kind":"web","target":"192.168.1.40:8096","enabled":true}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            // A portal named Home must not take home.justdns.
            let portal = r#"{"name":"Home","host":"home.justdns","access":"public","users":[],"sections":[]}"#;
            let res = send(
                &app,
                json_req(Method::POST, "/api/home/portals", &cookie, portal),
            )
            .await;
            assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        }
    }

    mod home_api {
        use super::*;
        use justdns_dns::portal::{PortalHandler, PortalRequest};

        fn json_req(method: Method, path: &str, cookie: &str, body: &str) -> Request<Body> {
            Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json")
                .header("cookie", cookie)
                .body(Body::from(body.to_owned()))
                .unwrap()
        }

        fn get_req(path: &str, cookie: &str) -> Request<Body> {
            Request::get(path)
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap()
        }

        const PORTAL: &str = r#"{"name":"Familie","host":"Home","access":"public","users":[],"sections":[{"id":"","title":"Alltag","entries":[{"id":"","title":"Jellyfin","url":"http://jellyfin.lan:8096","description":"Filme","icon":{"kind":"symbol","name":"film","value":"","color":"rose"},"check":true}]}]}"#;

        fn admin_state() -> (AppState, String) {
            let (store, _writer) = Store::in_memory(100).unwrap();
            let state = test_state(store);
            state.users.create_admin("admin", "hunter2hunter2").unwrap();
            let cookie = cookie_for(&state, "admin");
            (state, cookie)
        }

        fn portal_request(
            host: &str,
            method: &str,
            path: &str,
            cookie: Option<&str>,
            body: &str,
        ) -> PortalRequest {
            PortalRequest {
                method: method.to_owned(),
                path: path.to_owned(),
                query: String::new(),
                host: host.to_owned(),
                cookie: cookie.map(str::to_owned),
                accept_language: Some("de".to_owned()),
                body: axum::body::Bytes::from(body.to_owned()),
                client: "192.168.1.20".parse().unwrap(),
                https: false,
                origin: None,
                proxied: false,
            }
        }

        #[tokio::test]
        async fn empty_host_gets_an_automatic_address_that_survives_renames() {
            let (state, cookie) = admin_state();
            let app = router(state.clone());
            let bare = PORTAL.replace("\"host\":\"Home\"", "\"host\":\"\"");
            let res = send(
                &app,
                json_req(Method::POST, "/api/home/portals", &cookie, &bare),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            let first: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
            assert_eq!(first["host"], "home.justdns");
            let second = bare.replace("Familie", "Für Admins");
            let res = send(
                &app,
                json_req(Method::POST, "/api/home/portals", &cookie, &second),
            )
            .await;
            let second: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
            assert_eq!(second["host"], "fuer-admins.justdns");

            let id = first["id"].as_str().unwrap();
            let renamed = bare.replace("Familie", "Zuhause");
            let res = send(
                &app,
                json_req(
                    Method::PUT,
                    &format!("/api/home/portals/{id}"),
                    &cookie,
                    &renamed,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(state.config.get().home.portals[0].host, "home.justdns");
        }

        #[tokio::test]
        async fn create_update_delete_and_settings_save_keeps_portals() {
            let (state, cookie) = admin_state();
            let app = router(state.clone());
            let res = send(
                &app,
                json_req(Method::POST, "/api/home/portals", &cookie, PORTAL),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            let created: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
            let id = created["id"].as_str().unwrap().to_owned();
            assert_eq!(created["host"], "home.justdns");
            assert!(
                created["sections"][0]["entries"][0]["id"]
                    .as_str()
                    .unwrap()
                    .starts_with("entry-")
            );

            // Same host twice is refused.
            let res = send(
                &app,
                json_req(Method::POST, "/api/home/portals", &cookie, PORTAL),
            )
            .await;
            assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);

            let edited = PORTAL.replace("Familie", "Kinder");
            let res = send(
                &app,
                json_req(
                    Method::PUT,
                    &format!("/api/home/portals/{id}"),
                    &cookie,
                    &edited,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(state.config.get().home.portals[0].name, "Kinder");
            assert_eq!(state.config.get().home.portals[0].id, id);

            // A plain settings save with a stale home block changes nothing.
            let res = send(
                &app,
                json_req(
                    Method::PUT,
                    "/api/settings",
                    &cookie,
                    r#"{"home":{"portals":[]},"instanceName":"X"}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(state.config.get().home.portals.len(), 1);

            let res = send(&app, get_req("/api/home", &cookie)).await;
            let view: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
            assert_eq!(view["available"], true);
            assert_eq!(view["enabled"], false);
            assert_eq!(view["portals"][0]["id"], id.as_str());

            let res = send(
                &app,
                json_req(
                    Method::DELETE,
                    &format!("/api/home/portals/{id}"),
                    &cookie,
                    "",
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert!(state.config.get().home.portals.is_empty());
        }

        #[tokio::test]
        async fn only_admins_change_portals() {
            let (state, _) = admin_state();
            state
                .users
                .add_user("ed", "editorpass12", Role::Editor, false)
                .unwrap();
            let editor = cookie_for(&state, "ed");
            let app = router(state.clone());
            assert_eq!(
                send(&app, get_req("/api/home", &editor)).await.status(),
                StatusCode::OK
            );
            assert_eq!(
                send(&app, get_req("/api/home/icons", &editor))
                    .await
                    .status(),
                StatusCode::OK
            );
            let res = send(
                &app,
                json_req(Method::POST, "/api/home/portals", &editor, PORTAL),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
        }

        #[tokio::test]
        async fn designer_is_for_admins_only() {
            let (state, cookie) = admin_state();
            state
                .users
                .add_user("ed", "editorpass12", Role::Editor, false)
                .unwrap();
            let editor = cookie_for(&state, "ed");
            let app = router(state.clone());
            let res = send(
                &app,
                json_req(Method::POST, "/api/home/portals", &cookie, PORTAL),
            )
            .await;
            let created: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
            let path = format!(
                "/api/home/portals/{}/designer",
                created["id"].as_str().unwrap()
            );
            let res = send(&app, get_req(&path, &cookie)).await;
            assert_eq!(res.status(), StatusCode::OK);
            let page = body_of(res).await;
            assert!(page.contains("\"mode\":\"edit\""));
            assert!(page.contains("<script src=\"/api/home/glass.js\">"));
            assert_eq!(
                send(&app, get_req(&path, &editor)).await.status(),
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                send(&app, get_req("/api/home/portals/nope/designer", &cookie))
                    .await
                    .status(),
                StatusCode::NOT_FOUND
            );
            let res = send(&app, get_req("/api/home/glass.js", &cookie)).await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(
                send(&app, get_req("/api/home/fonts/hanken-latin.woff2", &cookie))
                    .await
                    .status(),
                StatusCode::OK
            );
        }

        #[tokio::test]
        async fn portal_accounts_never_reach_the_dashboard() {
            let (state, _) = admin_state();
            state
                .users
                .add_user("kid", "portalpass12", Role::Portal, false)
                .unwrap();
            let app = router(state.clone());
            let res = send(
                &app,
                Request::post("/api/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"username":"kid","password":"portalpass12"}"#,
                    ))
                    .unwrap(),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert!(body_of(res).await.contains("portal"));
            let kid = cookie_for(&state, "kid");
            assert_eq!(
                send(&app, get_req("/api/home", &kid)).await.status(),
                StatusCode::FORBIDDEN
            );
        }

        #[tokio::test]
        async fn serves_public_and_login_portals() {
            let (state, cookie) = admin_state();
            state
                .users
                .add_user("kid", "portalpass12", Role::Portal, false)
                .unwrap();
            state
                .users
                .add_user("bob", "viewerpass12", Role::Viewer, false)
                .unwrap();
            let app = router(state.clone());
            let res = send(
                &app,
                json_req(Method::POST, "/api/home/portals", &cookie, PORTAL),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            let private = PORTAL
                .replace("\"host\":\"Home\"", "\"host\":\"admin\"")
                .replace(
                    r#""access":"public","users":[]"#,
                    r#""access":"login","users":["kid"]"#,
                );
            let res = send(
                &app,
                json_req(Method::POST, "/api/home/portals", &cookie, &private),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);

            let home = state.home.clone();
            assert!(!home.claims("home.justdns"), "module still off");
            state
                .config
                .update(|s| {
                    s.modules.just_home.enabled = true;
                    s.portal.server_ipv4 = "192.168.1.5".to_owned();
                })
                .unwrap();
            assert!(home.refresh(&state.config.get()));
            assert!(home.claims("home.justdns") && home.claims("admin.justdns"));
            assert!(!home.claims("other.justdns"));

            let page = home
                .serve(portal_request("home.justdns", "GET", "/", None, ""))
                .await;
            assert_eq!(page.status, 200);
            assert!(String::from_utf8_lossy(&page.body).contains("Jellyfin"));

            let page = home
                .serve(portal_request("admin.justdns", "GET", "/", None, ""))
                .await;
            assert_eq!(page.status, 303);

            // A user not on the list is refused.
            let res = home
                .serve(portal_request(
                    "admin.justdns",
                    "POST",
                    "/login",
                    None,
                    "username=bob&password=viewerpass12",
                ))
                .await;
            assert_eq!(res.status, 403);
            let res = home
                .serve(portal_request(
                    "admin.justdns",
                    "POST",
                    "/login",
                    None,
                    "username=kid&password=wrongwrong1",
                ))
                .await;
            assert_eq!(res.status, 401);
            let res = home
                .serve(portal_request(
                    "admin.justdns",
                    "POST",
                    "/login",
                    None,
                    "username=kid&password=portalpass12",
                ))
                .await;
            assert_eq!(res.status, 303);
            let set_cookie = res
                .headers
                .iter()
                .find(|(n, _)| *n == "set-cookie")
                .unwrap()
                .1
                .clone();
            let session = set_cookie.split(';').next().unwrap().to_owned();
            let page = home
                .serve(portal_request(
                    "admin.justdns",
                    "GET",
                    "/",
                    Some(&session),
                    "",
                ))
                .await;
            assert_eq!(page.status, 200);
            assert!(String::from_utf8_lossy(&page.body).contains("kid"));
        }
    }

    mod forwarding_api {
        use super::*;

        fn json_req(method: Method, path: &str, cookie: &str, body: &str) -> Request<Body> {
            Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json")
                .header("cookie", cookie)
                .body(Body::from(body.to_owned()))
                .unwrap()
        }

        fn get_req(path: &str, cookie: &str) -> Request<Body> {
            Request::get(path)
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap()
        }

        const RULE: &str = r#"{"name":"Fritz","kind":"domain","zone":"Fritz.Box","targets":[{"protocol":"plain","address":"192.168.178.1"}]}"#;

        fn admin_state() -> (AppState, String) {
            let (store, _writer) = Store::in_memory(100).unwrap();
            let state = test_state(store);
            state.users.create_admin("admin", "hunter2hunter2").unwrap();
            let cookie = cookie_for(&state, "admin");
            (state, cookie)
        }

        #[tokio::test]
        async fn create_update_delete_round_trip_with_audit() {
            let (state, cookie) = admin_state();
            let app = router(state.clone());

            let res = send(
                &app,
                json_req(Method::POST, "/api/forwarding/rules", &cookie, RULE),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            let created: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
            let id = created["id"].as_str().unwrap().to_owned();
            assert!(id.starts_with("fwd-"), "server assigns the id");
            assert_eq!(created["zone"], "fritz.box", "normalised");
            assert_eq!(created["filter"], true);

            let res = send(&app, get_req("/api/forwarding", &cookie)).await;
            assert_eq!(res.status(), StatusCode::OK);
            let view: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
            assert_eq!(view["enabled"], false);
            assert_eq!(view["rules"][0]["id"], id.as_str());

            let edited = RULE
                .replace("Fritz.Box", "box.lan")
                .replace("\"name\":\"Fritz\",", "\"id\":\"ignored\",");
            let res = send(
                &app,
                json_req(
                    Method::PUT,
                    &format!("/api/forwarding/rules/{id}"),
                    &cookie,
                    &edited,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            let rules = state.config.get().forwarding.rules;
            assert_eq!(rules.len(), 1);
            assert_eq!(rules[0].id, id, "id stays");
            assert_eq!(rules[0].zone, "box.lan");

            let res = send(
                &app,
                json_req(Method::PUT, "/api/forwarding/rules/nope", &cookie, RULE),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);

            let res = send(
                &app,
                json_req(
                    Method::DELETE,
                    &format!("/api/forwarding/rules/{id}"),
                    &cookie,
                    "",
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert!(state.config.get().forwarding.rules.is_empty());
            let res = send(
                &app,
                json_req(
                    Method::DELETE,
                    &format!("/api/forwarding/rules/{id}"),
                    &cookie,
                    "",
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);

            let actions: Vec<String> = state
                .audit
                .recent(20)
                .into_iter()
                .map(|e| e.action)
                .collect();
            for action in [
                "forwarding.create",
                "forwarding.update",
                "forwarding.delete",
            ] {
                assert!(
                    actions.iter().any(|a| a == action),
                    "{action} audited: {actions:?}"
                );
            }
        }

        #[tokio::test]
        async fn invalid_rules_are_422_with_an_error_object() {
            let (state, cookie) = admin_state();
            let app = router(state.clone());
            let bad = [
                r#"{"kind":"domain","zone":"bad zone!","targets":[{"protocol":"plain","address":"10.0.0.1"}]}"#,
                r#"{"kind":"domain","zone":"lan","targets":[]}"#,
                r#"{"kind":"domain","zone":"lan","targets":[{"protocol":"dot","address":"10.0.0.1"}]}"#,
                r#"{"kind":"network","network":"10.0.0.0/7","targets":[{"protocol":"plain","address":"10.0.0.1"}]}"#,
                r#"{"kind":"domain","zone":"lan","devices":["10.9.9.9"],"targets":[{"protocol":"plain","address":"10.0.0.1"}]}"#,
                r#"{"kind":"domain","zone":"lan","groups":["ghost"],"targets":[{"protocol":"plain","address":"10.0.0.1"}]}"#,
                r#"{"kind":"carrier-pigeon"}"#,
            ];
            for body in bad {
                let res = send(
                    &app,
                    json_req(Method::POST, "/api/forwarding/rules", &cookie, body),
                )
                .await;
                assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{body}");
                let err: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
                assert!(
                    err["error"].as_str().is_some_and(|e| !e.is_empty()),
                    "{body}"
                );
            }
            assert!(state.config.get().forwarding.rules.is_empty());

            // A known device and group are accepted.
            state
                .clients
                .set("192.168.20.10", "Laptop", None, DeviceKind::Laptop)
                .unwrap();
            let group = state
                .clients
                .add_group("Kids", PolicyDelta::default())
                .unwrap();
            let body = format!(
                r#"{{"kind":"domain","zone":"lan","devices":["192.168.20.10"],"groups":["{}"],"targets":[{{"protocol":"plain","address":"10.0.0.1"}}]}}"#,
                group.id
            );
            let res = send(
                &app,
                json_req(Method::POST, "/api/forwarding/rules", &cookie, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
        }

        #[tokio::test]
        async fn viewer_reads_but_cannot_write_editor_can() {
            let (state, _admin) = admin_state();
            state
                .users
                .add_user("bob", "viewerpass12", Role::Viewer, false)
                .unwrap();
            state
                .users
                .add_user("ed", "editorpass12", Role::Editor, false)
                .unwrap();
            let viewer = cookie_for(&state, "bob");
            let editor = cookie_for(&state, "ed");
            let app = router(state.clone());
            for path in ["/api/forwarding", "/api/forwarding/templates"] {
                assert_eq!(
                    send(&app, get_req(path, &viewer)).await.status(),
                    StatusCode::OK
                );
            }
            let res = send(
                &app,
                json_req(Method::POST, "/api/forwarding/rules", &viewer, RULE),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            let res = send(
                &app,
                json_req(Method::POST, "/api/forwarding/test", &viewer, "{}"),
            )
            .await;
            assert_eq!(
                res.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "viewers may test"
            );
            let unsaved = format!(r#"{{"rule":{RULE},"name":"nas.example"}}"#);
            let res = send(
                &app,
                json_req(Method::POST, "/api/forwarding/test", &viewer, &unsaved),
            )
            .await;
            assert_eq!(
                res.status(),
                StatusCode::FORBIDDEN,
                "a viewer may not test arbitrary unsaved targets"
            );
            let res = send(
                &app,
                json_req(Method::POST, "/api/forwarding/rules", &editor, RULE),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
        }

        #[tokio::test]
        async fn follower_refuses_forwarding_writes() {
            let (state, cookie) = admin_state();
            make_follower(&state);
            let app = router(state.clone());
            let res = send(
                &app,
                json_req(Method::POST, "/api/forwarding/rules", &cookie, RULE),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert!(body_of(res).await.contains("read-only follower"));
            let res = send(
                &app,
                json_req(Method::DELETE, "/api/forwarding/rules/x", &cookie, ""),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert_eq!(
                send(&app, get_req("/api/forwarding", &cookie))
                    .await
                    .status(),
                StatusCode::OK
            );
            let res = send(
                &app,
                json_req(Method::POST, "/api/forwarding/test", &cookie, "{}"),
            )
            .await;
            assert_eq!(
                res.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "test stays usable"
            );
        }

        #[tokio::test]
        async fn settings_put_never_touches_the_rules_but_toggles_the_module() {
            let (state, cookie) = admin_state();
            let app = router(state.clone());
            let res = send(
                &app,
                json_req(Method::POST, "/api/forwarding/rules", &cookie, RULE),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            let res = send(
                &app,
                json_req(
                    Method::PUT,
                    "/api/settings",
                    &cookie,
                    r#"{"forwarding":{"rules":[]},"modules":{"privacy":{"enabled":false,"chaffIntensity":15},"conditionalForwarding":{"enabled":true}}}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            let saved = state.config.get();
            assert_eq!(saved.forwarding.rules.len(), 1, "rules kept");
            assert!(
                saved.modules.conditional_forwarding.enabled,
                "module toggled"
            );

            // A whole settings object (as an older UI sends it) keeps them too.
            let mut full = saved.clone();
            full.forwarding.rules.clear();
            let res = send(
                &app,
                json_req(
                    Method::PUT,
                    "/api/settings",
                    &cookie,
                    &serde_json::to_string(&full).unwrap(),
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(state.config.get().forwarding.rules.len(), 1);
        }

        #[tokio::test]
        async fn templates_are_listed_with_bilingual_labels() {
            let (state, cookie) = admin_state();
            let app = router(state);
            let res = send(&app, get_req("/api/forwarding/templates", &cookie)).await;
            let list: serde_json::Value = serde_json::from_str(&body_of(res).await).unwrap();
            let fritz = &list[0];
            assert_eq!(fritz["key"], "fritzbox");
            assert!(fritz["label"]["de"].is_string() && fritz["label"]["en"].is_string());
            assert!(fritz["description"]["de"].is_string());
            assert_eq!(fritz["rules"][0]["zone"], "fritz.box");
            assert_eq!(fritz["rules"][1]["network"], "192.168.178.0/24");
            assert!(fritz["rules"][0].get("id").is_none());
            assert_eq!(list.as_array().unwrap().len(), 6);
        }

        #[tokio::test]
        async fn test_endpoint_validates_and_is_rate_limited_per_session() {
            let (state, cookie) = admin_state();
            let app = router(state.clone());
            let body = format!(r#"{{"rule":{RULE},"name":"nas.fritz.box","recordType":"MX"}}"#);
            for _ in 0..10 {
                let res = send(
                    &app,
                    json_req(Method::POST, "/api/forwarding/test", &cookie, &body),
                )
                .await;
                assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
            }
            let res = send(
                &app,
                json_req(Method::POST, "/api/forwarding/test", &cookie, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
            let other = cookie_for(&state, "admin");
            let res = send(
                &app,
                json_req(Method::POST, "/api/forwarding/test", &other, &body),
            )
            .await;
            assert_eq!(
                res.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "own budget per session"
            );
        }

        #[tokio::test]
        async fn query_rows_carry_a_ptr_name_field() {
            let (store, _writer) = Store::in_memory(100).unwrap();
            let mut event = sample(
                Ipv4Addr::new(192, 168, 20, 5),
                "a.example",
                QuerySource::Upstream,
            );
            event.resolver = Some("forward:Fritz".to_owned());
            store.record(event);
            // /api/queries liest aus DuckDB, nicht aus dem Ringspeicher. Der
            // Schreiber sammelt bis zu 2 Sekunden, also erst wegschreiben.
            store.flush_blocking();
            let response = get(store, "/api/queries").await;
            let rows: serde_json::Value = serde_json::from_str(&body_of(response).await).unwrap();
            assert!(
                rows[0].get("ptrName").is_some_and(|v| v.is_null()),
                "{rows}"
            );
            assert_eq!(rows[0]["resolver"], "forward:Fritz", "{rows}");
        }

        fn with_rule(state: &AppState) {
            state
                .config
                .update(|s| {
                    s.forwarding.rules.push(justdns_config::ForwardRule {
                        id: "fwd-1".into(),
                        zone: "fritz.box".into(),
                        ..Default::default()
                    })
                })
                .unwrap();
        }

        #[tokio::test]
        async fn ha_merge_keeps_rules_and_an_old_peer_cannot_erase_them_on_the_main_node() {
            let (store_a, _wa) = Store::in_memory(100).unwrap();
            let primary = test_state(store_a);
            let (store_b, _wb) = Store::in_memory(100).unwrap();
            let follower = test_state(store_b);
            for node in [&primary, &follower] {
                node.config
                    .update(|s| {
                        s.cluster.primary_node_id = "a".into();
                        s.cluster.primary_set_at_ms = 5;
                    })
                    .unwrap();
            }
            with_rule(&primary);
            let cols_a = ha_collections(&primary);
            // An old follower: its settings blob has no forwarding field at all.
            let mut cols_b = ha_collections(&follower);
            cols_b
                .get_mut("settings")
                .unwrap()
                .get_mut("settings")
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove("forwarding");
            let snap_a = snap_at("a", &cols_a, 100);
            let snap_b = snap_at("b", &cols_b, 999); // newer, still loses

            let on_primary = merge_config(&snap_a, &snap_b);
            assert_eq!(
                on_primary.collections["settings"]["settings"]["forwarding"]["rules"][0]["id"],
                "fwd-1",
                "the main node keeps its rules"
            );
            let on_follower = merge_config(&snap_b, &snap_a);
            assert_eq!(
                on_follower.collections["settings"]["settings"]["forwarding"]["rules"][0]["zone"],
                "fritz.box",
                "followers mirror the main node's rules"
            );
            ha_apply(&follower, &on_follower.collections).unwrap();
            assert_eq!(follower.config.get().forwarding.rules.len(), 1);
        }
    }

    mod connect_api {
        use super::*;

        fn json_req(method: Method, path: &str, cookie: &str, body: &str) -> Request<Body> {
            Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json")
                .header("cookie", cookie)
                .body(Body::from(body.to_owned()))
                .unwrap()
        }

        fn get_req(path: &str, cookie: &str) -> Request<Body> {
            Request::get(path)
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap()
        }

        async fn json_of(res: Response) -> serde_json::Value {
            serde_json::from_str(&body_of(res).await).unwrap()
        }

        /// Admin, editor `ed`, viewer `bob`; module switched on.
        fn setup() -> (AppState, Router, String) {
            let (store, _writer) = Store::in_memory(100).unwrap();
            let state = test_state(store);
            state.users.create_admin("admin", "hunter2hunter2").unwrap();
            state
                .users
                .add_user("ed", "editorpass12", Role::Editor, false)
                .unwrap();
            state
                .users
                .add_user("bob", "viewerpass12", Role::Viewer, false)
                .unwrap();
            state
                .config
                .update(|s| s.modules.just_connect.enabled = true)
                .unwrap();
            let cookie = cookie_for(&state, "admin");
            (state.clone(), router(state), cookie)
        }

        /// Folder with `grants`, one host in it. Returns (folder, host).
        async fn shared_host(app: &Router, admin: &str, grants: &str) -> (String, String) {
            let body = format!(r#"{{"name":"Server","grants":{grants}}}"#);
            let res = send(
                app,
                json_req(Method::POST, "/api/connect/folders", admin, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            let folder = json_of(res).await["id"].as_str().unwrap().to_owned();
            let body = format!(
                r#"{{"name":"pve1","address":"192.168.20.99","port":2222,"username":"root","folder":"{folder}"}}"#
            );
            let res = send(
                app,
                json_req(Method::POST, "/api/connect/hosts", admin, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            let host = json_of(res).await["id"].as_str().unwrap().to_owned();
            (folder, host)
        }

        #[tokio::test]
        async fn module_off_refuses_changes() {
            let (state, app, admin) = setup();
            state
                .config
                .update(|s| s.modules.just_connect.enabled = false)
                .unwrap();
            let res = send(
                &app,
                json_req(
                    Method::POST,
                    "/api/connect/folders",
                    &admin,
                    r#"{"name":"x"}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CONFLICT);
            let res = send(&app, get_req("/api/connect", &admin)).await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(json_of(res).await["enabled"], false);
        }

        #[tokio::test]
        async fn viewer_with_grant_sees_and_connects_but_cannot_edit() {
            let (state, app, admin) = setup();
            let (folder, host) =
                shared_host(&app, &admin, r#"[{"user":"bob","connect":true}]"#).await;
            let bob = cookie_for(&state, "bob");

            let view = json_of(send(&app, get_req("/api/connect", &bob)).await).await;
            assert_eq!(view["hosts"].as_array().unwrap().len(), 1);
            assert_eq!(view["hosts"][0]["rights"]["connect"], true);
            assert_eq!(view["hosts"][0]["rights"]["manage"], false);
            assert!(
                view["folders"][0].get("grants").is_none(),
                "grants are admin-only"
            );
            assert_eq!(view["me"]["canOwnPrivate"], false);

            let body = format!(
                r#"{{"name":"x","address":"10.0.0.1","username":"root","folder":"{folder}"}}"#
            );
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/hosts", &bob, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            let res = send(
                &app,
                json_req(
                    Method::DELETE,
                    &format!("/api/connect/hosts/{host}"),
                    &bob,
                    "",
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);

            let body = format!(r#"{{"host":"{host}","cols":100,"rows":30}}"#);
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/sessions", &bob, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(json_of(res).await["ticket"].as_str().unwrap().len(), 48);
        }

        #[tokio::test]
        async fn without_grant_host_is_invisible() {
            let (state, app, admin) = setup();
            let (_, host) = shared_host(&app, &admin, "[]").await;
            let bob = cookie_for(&state, "bob");
            let view = json_of(send(&app, get_req("/api/connect", &bob)).await).await;
            assert!(view["hosts"].as_array().unwrap().is_empty());
            assert!(view["folders"].as_array().unwrap().is_empty());
            let body = format!(r#"{{"host":"{host}"}}"#);
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/sessions", &bob, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);
        }

        #[tokio::test]
        async fn private_host_only_for_its_owner_and_gone_with_the_user() {
            let (state, app, admin) = setup();
            let ed = cookie_for(&state, "ed");
            let body =
                r#"{"name":"labor","address":"192.168.20.50","username":"ed","private":true}"#;
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/hosts", &ed, body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);

            let mine = json_of(send(&app, get_req("/api/connect", &ed)).await).await;
            assert_eq!(mine["hosts"][0]["private"], true);
            assert_eq!(mine["hosts"][0]["rights"]["manage"], true);
            let theirs = json_of(send(&app, get_req("/api/connect", &admin)).await).await;
            assert!(theirs["hosts"].as_array().unwrap().is_empty());

            let bob = cookie_for(&state, "bob");
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/hosts", &bob, body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "viewers own no hosts");

            let res = send(&app, json_req(Method::DELETE, "/api/users/ed", &admin, "")).await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert!(state.connect.snapshot().hosts.is_empty());
        }

        #[tokio::test]
        async fn generated_key_returns_public_half_only() {
            let (_state, app, admin) = setup();
            let body = r#"{"name":"deploy","secret":{"mode":"generateKey"}}"#;
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/credentials", &admin, body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
            let text = body_of(res).await;
            assert!(text.contains("ssh-ed25519 "));
            assert!(!text.contains("PRIVATE"));
            let view = json_of(send(&app, get_req("/api/connect", &admin)).await).await;
            assert_eq!(view["credentials"][0]["kind"], "key");
            assert!(!view.to_string().contains("PRIVATE"));
        }

        #[tokio::test]
        async fn shared_credentials_are_admin_only() {
            let (state, app, _admin) = setup();
            let ed = cookie_for(&state, "ed");
            let shared = r#"{"name":"pw","secret":{"mode":"password","password":"geheim"}}"#;
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/credentials", &ed, shared),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            let private =
                r#"{"name":"pw","private":true,"secret":{"mode":"password","password":"geheim"}}"#;
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/credentials", &ed, private),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CREATED);
        }

        #[tokio::test]
        async fn step_up_needs_mfa_and_a_code() {
            let (state, app, admin) = setup();
            let (_, host) = shared_host(&app, &admin, "[]").await;
            state
                .config
                .update(|s| s.modules.just_connect.require_totp = true)
                .unwrap();
            let body = format!(r#"{{"host":"{host}"}}"#);
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/sessions", &admin, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "no MFA set up yet");
        }

        /// RFC 6238 code for now: SHA-1, 6 digits, 30 s.
        fn totp_now(secret: &str) -> String {
            let mut bits = 0u64;
            let mut n = 0;
            let mut key = Vec::new();
            for c in secret.trim_end_matches('=').bytes() {
                let v = match c {
                    b'A'..=b'Z' => c - b'A',
                    b'2'..=b'7' => c - b'2' + 26,
                    _ => continue,
                };
                bits = (bits << 5) | u64::from(v);
                n += 5;
                if n >= 8 {
                    n -= 8;
                    key.push((bits >> n) as u8);
                }
            }
            let step = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
                / 30;
            let mac = ring::hmac::sign(
                &ring::hmac::Key::new(ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &key),
                &step.to_be_bytes(),
            );
            let h = mac.as_ref();
            let o = usize::from(h[19] & 0x0f);
            let v = u32::from_be_bytes([h[o] & 0x7f, h[o + 1], h[o + 2], h[o + 3]]);
            format!("{:06}", v % 1_000_000)
        }

        #[tokio::test]
        async fn one_unlock_per_sign_in_opens_many_sessions() {
            let (state, app, admin) = setup();
            let (_, host) = shared_host(&app, &admin, "[]").await;
            let secret = justdns_auth::mfa::generate_secret();
            let codes = justdns_auth::mfa::generate_recovery_codes();
            state.users.begin_mfa("admin", &secret, &codes, None).unwrap();
            state.users.confirm_mfa("admin").unwrap();
            state
                .config
                .update(|s| s.modules.just_connect.require_totp = true)
                .unwrap();
            let body = format!(r#"{{"host":"{host}"}}"#);
            let open =
                |cookie: &str| json_req(Method::POST, "/api/connect/sessions", cookie, &body);

            let res = send(&app, open(&admin)).await;
            assert_eq!(res.status(), StatusCode::PRECONDITION_REQUIRED);
            let view = json_of(send(&app, get_req("/api/connect", &admin)).await).await;
            assert_eq!(view["unlocked"], false);

            let res = send(
                &app,
                json_req(
                    Method::POST,
                    "/api/connect/unlock",
                    &admin,
                    r#"{"code":"000000"}"#,
                ),
            )
            .await;
            assert!(res.status().is_client_error());
            let unlock = format!(r#"{{"code":"{}"}}"#, totp_now(&secret));
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/unlock", &admin, &unlock),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);

            let view = json_of(send(&app, get_req("/api/connect", &admin)).await).await;
            assert_eq!(view["unlocked"], true);
            assert_eq!(send(&app, open(&admin)).await.status(), StatusCode::OK);
            assert_eq!(
                send(&app, open(&admin)).await.status(),
                StatusCode::OK,
                "no second code"
            );

            let other = cookie_for(&state, "admin");
            assert_eq!(
                send(&app, open(&other)).await.status(),
                StatusCode::PRECONDITION_REQUIRED,
                "new sign-in asks again"
            );
        }

        #[tokio::test]
        async fn changing_the_address_forgets_the_host_key() {
            let (state, app, admin) = setup();
            let (folder, host) = shared_host(&app, &admin, "[]").await;
            state
                .connect
                .store_for_tests()
                .update(|d| {
                    d.hosts[0].host_key = Some("ssh-ed25519 SHA256:abc".into());
                    Ok(())
                })
                .unwrap();
            let body = format!(
                r#"{{"name":"pve1","address":"192.168.20.99","port":2222,"username":"admin","folder":"{folder}"}}"#
            );
            let res = send(
                &app,
                json_req(
                    Method::PUT,
                    &format!("/api/connect/hosts/{host}"),
                    &admin,
                    &body,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert!(
                state.connect.snapshot().hosts[0].host_key.is_some(),
                "same target keeps the key"
            );
            let body = body.replace("192.168.20.99", "192.168.20.98");
            let res = send(
                &app,
                json_req(
                    Method::PUT,
                    &format!("/api/connect/hosts/{host}"),
                    &admin,
                    &body,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert!(state.connect.snapshot().hosts[0].host_key.is_none());
        }

        #[tokio::test]
        async fn websocket_needs_a_valid_ticket() {
            let (_state, app, admin) = setup();
            let req = Request::get("/api/connect/ws?ticket=nope")
                .header("cookie", &admin)
                .header("connection", "upgrade")
                .header("upgrade", "websocket")
                .header("sec-websocket-version", "13")
                .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
                .body(Body::empty())
                .unwrap();
            let res = send(&app, req).await;
            assert_ne!(res.status(), StatusCode::SWITCHING_PROTOCOLS);
        }

        #[tokio::test]
        async fn websocket_without_upgrade_headers_is_refused() {
            let (_state, app, admin) = setup();
            let req = Request::get("/api/connect/ws?ticket=nope")
                .header("cookie", &admin)
                .body(Body::empty())
                .unwrap();
            let res = send(&app, req).await;
            assert!(res.status().is_client_error(), "{}", res.status());
        }

        #[tokio::test]
        async fn host_override_can_be_set_and_cleared() {
            let (state, app, admin) = setup();
            let (folder, host) = shared_host(&app, &admin, "[]").await;
            let base = format!(
                r#""name":"pve1","address":"192.168.20.99","port":2222,"username":"root","folder":"{folder}""#
            );
            let path = format!("/api/connect/hosts/{host}");
            let set = format!(r#"{{{base},"grants":[{{"user":"bob","connect":true}}]}}"#);
            let res = send(&app, json_req(Method::PUT, &path, &admin, &set)).await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert_eq!(
                state.connect.snapshot().hosts[0]
                    .grants
                    .as_ref()
                    .unwrap()
                    .len(),
                1
            );
            let keep = format!("{{{base}}}");
            send(&app, json_req(Method::PUT, &path, &admin, &keep)).await;
            assert!(
                state.connect.snapshot().hosts[0].grants.is_some(),
                "missing field keeps"
            );
            let clear = format!(r#"{{{base},"grants":null}}"#);
            let res = send(&app, json_req(Method::PUT, &path, &admin, &clear)).await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert!(state.connect.snapshot().hosts[0].grants.is_none());
        }

        #[tokio::test]
        async fn probe_needs_a_port_and_rights() {
            let (state, app, admin) = setup();
            let (_, host) = shared_host(&app, &admin, "[]").await;
            let bob = cookie_for(&state, "bob");
            let free = r#"{"address":"192.168.20.50"}"#;
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/probe", &admin, free),
            )
            .await;
            assert_eq!(
                res.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "no port, no check"
            );
            let free = r#"{"address":"127.0.0.1","port":22}"#;
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/probe", &bob, free),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "viewers add no hosts");
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/probe", &admin, free),
            )
            .await;
            assert_eq!(json_of(res).await["state"], "notAllowed");

            let ids = format!(r#"{{"hosts":["{host}","nope"]}}"#);
            let hidden = json_of(
                send(
                    &app,
                    json_req(Method::POST, "/api/connect/probe", &bob, &ids),
                )
                .await,
            )
            .await;
            assert!(
                hidden["results"].as_object().unwrap().is_empty(),
                "invisible host stays unprobed"
            );
            let res = send(&app, get_req("/api/connect/suggestions", &bob)).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            let res = send(&app, get_req("/api/connect/suggestions", &admin)).await;
            assert_eq!(res.status(), StatusCode::OK);
        }

        #[tokio::test]
        async fn probe_budget_runs_out() {
            let (_state, app, admin) = setup();
            let free = r#"{"address":"127.0.0.1","port":22}"#;
            let mut last = StatusCode::OK;
            for _ in 0..241 {
                last = send(
                    &app,
                    json_req(Method::POST, "/api/connect/probe", &admin, free),
                )
                .await
                .status();
            }
            assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
        }

        async fn password_credential(app: &Router, admin: &str, password: &str) -> String {
            let body = format!(
                r#"{{"name":"pw","private":false,"secret":{{"mode":"password","password":"{password}"}}}}"#
            );
            let res = send(
                app,
                json_req(Method::POST, "/api/connect/credentials", admin, &body),
            )
            .await;
            assert!(res.status().is_success(), "{}", res.status());
            json_of(res).await["id"].as_str().unwrap().to_owned()
        }

        fn stored_password(state: &AppState, id: &str) -> Option<String> {
            match state.connect.export().unwrap().secrets.get(id) {
                Some(justdns_connect::Secret::Password { password }) => Some(password.clone()),
                _ => None,
            }
        }

        #[tokio::test]
        async fn managers_cannot_redirect_shared_credentials() {
            let (state, app, admin) = setup();
            let ed = cookie_for(&state, "ed");
            let (folder, host) =
                shared_host(&app, &admin, r#"[{"user":"ed","manage":true}]"#).await;
            let cred = password_credential(&app, &admin, "ssh-geheim-42").await;
            let put = |c: &str, address: &str, credential: &str| {
                let body = format!(
                    r#"{{"name":"pve1","address":"{address}","port":2222,"username":"root","folder":"{folder}","credential":{credential}}}"#
                );
                json_req(Method::PUT, &format!("/api/connect/hosts/{host}"), c, &body)
            };
            // Admin attaches, the manager may not attach or move it.
            assert_eq!(
                send(&app, put(&admin, "192.168.20.99", &format!(r#""{cred}""#)))
                    .await
                    .status(),
                StatusCode::NO_CONTENT
            );
            let body = format!(
                r#"{{"name":"x","address":"192.168.20.98","port":22,"username":"root","folder":"{folder}","credential":"{cred}"}}"#
            );
            let res = send(
                &app,
                json_req(Method::POST, "/api/connect/hosts", &ed, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            // Same target: credential stays. New target: it is dropped.
            assert_eq!(
                send(&app, put(&ed, "192.168.20.99", &format!(r#""{cred}""#)))
                    .await
                    .status(),
                StatusCode::NO_CONTENT
            );
            assert_eq!(
                state
                    .connect
                    .snapshot()
                    .host(&host)
                    .unwrap()
                    .credential
                    .as_deref(),
                Some(cred.as_str())
            );
            assert_eq!(
                send(&app, put(&ed, "192.168.20.77", &format!(r#""{cred}""#)))
                    .await
                    .status(),
                StatusCode::NO_CONTENT
            );
            assert_eq!(
                state.connect.snapshot().host(&host).unwrap().credential,
                None
            );
            assert_eq!(
                send(&app, put(&ed, "192.168.20.77", &format!(r#""{cred}""#)))
                    .await
                    .status(),
                StatusCode::FORBIDDEN
            );
        }

        #[tokio::test]
        async fn backup_restores_accounts_and_connect_secrets() {
            let (state_a, app_a, admin_a) = setup();
            let (_folder, host) =
                shared_host(&app_a, &admin_a, r#"[{"user":"ed","connect":true}]"#).await;
            let cred = password_credential(&app_a, &admin_a, "ssh-geheim-42").await;
            assert_eq!(
                stored_password(&state_a, &cred).as_deref(),
                Some("ssh-geheim-42")
            );

            let res = send(
                &app_a,
                json_req(
                    Method::POST,
                    "/api/backup",
                    &admin_a,
                    r#"{"password":"backup-pass-123"}"#,
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
            let file = bytes_of(res).await;
            assert!(justdns_secret::is_backup_encrypted(&file));
            assert!(!String::from_utf8_lossy(&file).contains("ssh-geheim"));

            // Fresh box, set up with a different admin.
            let (store, _writer) = Store::in_memory(100).unwrap();
            let state_b = test_state(store);
            state_b.users.create_admin("neu", "neupasswort12").unwrap();
            let cookie_b = cookie_for(&state_b, "neu");
            let app_b = router(state_b.clone());
            let body = serde_json::json!({
                "file": base64::engine::general_purpose::STANDARD.encode(&file),
                "password": "backup-pass-123",
            })
            .to_string();
            let res = send(
                &app_b,
                json_req(Method::POST, "/api/backup/restore", &cookie_b, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);

            let mut names: Vec<String> = state_b
                .users
                .snapshot()
                .into_iter()
                .map(|u| u.username)
                .collect();
            names.sort();
            assert_eq!(names, ["admin", "bob", "ed", "neu"]);
            assert!(state_b.users.verify_password("admin", "hunter2hunter2"));
            assert!(state_b.users.verify_password("ed", "editorpass12"));
            // The restoring admin is still signed in.
            let res = send(&app_b, get_req("/api/connect", &cookie_b)).await;
            assert_eq!(res.status(), StatusCode::OK);

            assert!(state_b.connect.snapshot().host(&host).is_some());
            assert_eq!(
                stored_password(&state_b, &cred).as_deref(),
                Some("ssh-geheim-42")
            );
        }

        #[tokio::test]
        async fn restore_keeps_own_account_and_ends_changed_sessions() {
            let (state, app, admin) = setup();
            let mut backup = build_backup(&state).unwrap();
            // Backup says: everyone viewer, admin with another password.
            for user in &mut backup.users {
                user.role = Role::Viewer;
            }
            let ed_cookie = cookie_for(&state, "ed");
            state
                .users
                .set_password("admin", "anderespasswort1")
                .unwrap();
            let raw = serde_json::to_vec(&backup).unwrap();
            let body = serde_json::json!({
                "file": base64::engine::general_purpose::STANDARD.encode(&raw),
            })
            .to_string();
            let res = send(
                &app,
                json_req(Method::POST, "/api/backup/restore", &admin, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert_eq!(state.users.role_of("admin"), Some(Role::Admin));
            assert!(state.users.verify_password("admin", "anderespasswort1"));
            assert_eq!(state.users.role_of("ed"), Some(Role::Viewer));
            // Own session lives on, the changed account signs in again.
            assert_eq!(
                send(&app, get_req("/api/connect", &admin)).await.status(),
                StatusCode::OK
            );
            assert_eq!(
                send(&app, get_req("/api/connect", &ed_cookie))
                    .await
                    .status(),
                StatusCode::UNAUTHORIZED
            );
        }

        #[tokio::test]
        async fn old_backup_keeps_accounts_and_connect() {
            let (state, app, admin) = setup();
            let (_folder, host) = shared_host(&app, &admin, "[]").await;
            let mut backup = serde_json::to_value(build_backup(&state).unwrap()).unwrap();
            let obj = backup.as_object_mut().unwrap();
            obj.remove("users");
            obj.remove("justconnect");
            let body = serde_json::json!({
                "file": base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&backup).unwrap()),
            })
            .to_string();
            let res = send(
                &app,
                json_req(Method::POST, "/api/backup/restore", &admin, &body),
            )
            .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            assert_eq!(state.users.snapshot().len(), 3);
            assert!(state.connect.snapshot().host(&host).is_some());
        }

        #[tokio::test]
        async fn ha_sync_carries_connect_with_secrets() {
            let (state_a, app_a, admin_a) = setup();
            let (_folder, host) = shared_host(&app_a, &admin_a, "[]").await;
            let cred = password_credential(&app_a, &admin_a, "ssh-geheim-42").await;
            let collections = ha_collections(&state_a);
            assert!(collections["connectCredential"][&cred]["secret"].is_object());
            assert!(
                collections
                    .iter()
                    .filter(|(name, _)| name.starts_with("connect"))
                    .all(|(name, entities)| entities.values().all(|v| ha_entity_readable(name, v)))
            );

            // Peer with its own node key.
            let (store, _writer) = Store::in_memory(100).unwrap();
            let state_b = test_state(store);
            state_b
                .users
                .create_admin("admin", "hunter2hunter2")
                .unwrap();
            ha_apply(&state_b, &collections).unwrap();
            assert!(state_b.connect.snapshot().host(&host).is_some());
            assert_eq!(
                stored_password(&state_b, &cred).as_deref(),
                Some("ssh-geheim-42")
            );

            // Entry without secret keeps the local one.
            let mut without = collections.clone();
            without
                .get_mut("connectCredential")
                .unwrap()
                .get_mut(&cred)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove("secret");
            ha_apply(&state_b, &without).unwrap();
            assert_eq!(
                stored_password(&state_b, &cred).as_deref(),
                Some("ssh-geheim-42")
            );

            // Folder deleted elsewhere: its host goes, the sync does not fail.
            let mut no_folder = collections.clone();
            no_folder.remove("connectFolder");
            ha_apply(&state_b, &no_folder).unwrap();
            assert!(state_b.connect.snapshot().host(&host).is_none());
            assert!(state_b.connect.snapshot().credential(&cred).is_some());
        }

        #[test]
        fn tokens_cannot_reach_connect() {
            assert!(api_tokens::blocked_for_token(&Method::GET, "/api/connect"));
            assert!(api_tokens::blocked_for_token(
                &Method::POST,
                "/api/connect/sessions"
            ));
            assert_eq!(
                required_role(&Method::POST, "/api/connect/sessions"),
                Role::Viewer
            );
        }
    }

    mod import_api {
        use super::*;

        /// Nur in diesem Test: das Passwort des Labors, das nirgends auftauchen darf.
        const LAB_PASSWORD: &str = "Laborpasswort123";

        fn json_req(method: Method, path: &str, cookie: &str, body: &str) -> Request<Body> {
            Request::builder()
                .method(method)
                .uri(path)
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(body.to_owned()))
                .unwrap()
        }

        fn get_req(path: &str, cookie: &str) -> Request<Body> {
            Request::get(path)
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap()
        }

        fn admin_state() -> (AppState, Router, String) {
            let (store, _writer) = Store::in_memory(100).unwrap();
            let state = test_state(store);
            state.users.create_admin("admin", "hunter2hunter2").unwrap();
            state
                .users
                .add_user("bob", "viewerpass12", Role::Viewer, false)
                .unwrap();
            let cookie = cookie_for(&state, "admin");
            (state.clone(), router(state), cookie)
        }

        async fn body_json(res: Response<Body>) -> serde_json::Value {
            let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
                .await
                .unwrap();
            serde_json::from_slice(&bytes).unwrap()
        }

        /// Die AdGuard-Datei des Labors. Sie fuehrt einen `users`-Block mit
        /// erfundenem Konto: Konten werden nie uebernommen, weder Name noch
        /// Hash duerfen irgendwo landen.
        fn adguard_yaml() -> String {
            include_str!("../../justdns-import/tests/fixtures/AdGuardHome.yaml").to_owned()
        }

        /// Name und Hash des Kontos aus der Datei.
        const LAB_ACCOUNT: [&str; 2] = ["laborweb", "$2a$10$AAAAAAAAAAAA"];

        fn file_body(selected: &str) -> String {
            let file = base64::engine::general_purpose::STANDARD.encode(adguard_yaml());
            format!(
                r#"{{"file":"{file}","fileName":"/tmp/AdGuardHome.yaml","password":"{LAB_PASSWORD}"{selected}}}"#
            )
        }

        async fn post(app: &Router, path: &str, cookie: &str, body: &str) -> Response<Body> {
            app.clone()
                .oneshot(json_req(Method::POST, path, cookie, body))
                .await
                .unwrap()
        }

        #[tokio::test]
        async fn probe_names_the_source_of_an_uploaded_file() {
            let (_state, app, admin) = admin_state();
            let res = post(&app, "/api/import/probe", &admin, &file_body("")).await;
            assert_eq!(res.status(), StatusCode::OK);
            let info = body_json(res).await;
            assert_eq!(info["kind"], "adGuardHome");
            assert_eq!(info["origin"], "AdGuardHome.yaml");
        }

        #[tokio::test]
        async fn analyze_counts_without_writing() {
            let (state, app, admin) = admin_state();
            let before_lists = state.lists.snapshot();
            let before_devices = state.clients.view();

            let res = post(&app, "/api/import/analyze", &admin, &file_body("")).await;
            assert_eq!(res.status(), StatusCode::OK);
            let report = body_json(res).await;
            assert_eq!(report["phase"], "analyze");
            assert!(report["areas"]["block"]["new"].as_u64().unwrap() > 0);
            assert_eq!(report["areas"]["block"]["created"], 0);
            assert!(!report["skipped"].as_array().unwrap().is_empty());
            assert!(!report["notes"].as_array().unwrap().is_empty());

            assert_eq!(state.lists.snapshot().block.len(), before_lists.block.len());
            assert_eq!(state.lists.snapshot().allow.len(), before_lists.allow.len());
            assert_eq!(state.clients.view().len(), before_devices.len());
        }

        #[tokio::test]
        async fn apply_adds_and_a_second_run_only_finds_duplicates() {
            let (state, app, admin) = admin_state();
            let res = post(&app, "/api/import/apply", &admin, &file_body("")).await;
            assert_eq!(res.status(), StatusCode::OK);
            let first = body_json(res).await;
            let created = first["areas"]["block"]["created"].as_u64().unwrap();
            assert!(created > 0, "Blockzeilen uebernommen");
            assert_eq!(first["complete"], true);
            assert_eq!(state.lists.snapshot().block.len() as u64, created);
            assert!(state.clients.view().iter().any(|d| d.name == "Gastnetz gesamt"));

            let res = post(&app, "/api/import/apply", &admin, &file_body("")).await;
            let second = body_json(res).await;
            assert_eq!(second["areas"]["block"]["created"], 0);
            assert_eq!(second["areas"]["block"]["new"], 0);
            assert_eq!(second["areas"]["block"]["duplicate"], created);
            assert_eq!(second["areas"]["devices"]["created"], 0);
            assert_eq!(state.lists.snapshot().block.len() as u64, created);
        }

        #[tokio::test]
        async fn a_filled_instance_loses_nothing() {
            let (state, app, admin) = admin_state();
            state.lists.add_block("eigen.example", Some("von Hand")).unwrap();
            state.lists.add_allow("frei.example", Some("von Hand")).unwrap();
            state
                .clients
                .set("192.168.30.0/24", "Mein Gastnetz", Some("von Hand"), DeviceKind::Other)
                .unwrap();
            let sub_url = "https://adguardteam.github.io/HostlistsRegistry/assets/filter_1.txt";
            state
                .lists
                .add_subscription("Mein Abo", sub_url, justdns_lists::ListKind::Block)
                .unwrap();

            let res = post(&app, "/api/import/apply", &admin, &file_body("")).await;
            assert_eq!(res.status(), StatusCode::OK);
            let report = body_json(res).await;
            assert!(report["areas"]["subscriptions"]["duplicate"].as_u64().unwrap() >= 1);
            assert!(report["areas"]["devices"]["duplicate"].as_u64().unwrap() >= 1);

            let lists = state.lists.snapshot();
            let own = lists
                .block
                .iter()
                .find(|entry| entry.domain == "eigen.example")
                .expect("eigener Blockeintrag bleibt");
            assert_eq!(own.note.as_deref(), Some("von Hand"));
            let free = lists
                .allow
                .iter()
                .find(|entry| entry.domain == "frei.example")
                .expect("eigener Alloweintrag bleibt");
            assert_eq!(free.note.as_deref(), Some("von Hand"));
            let device = state
                .clients
                .view()
                .into_iter()
                .find(|d| d.target == "192.168.30.0/24")
                .expect("eigenes Geraet bleibt");
            assert_eq!(device.name, "Mein Gastnetz");
            assert_eq!(device.note.as_deref(), Some("von Hand"));
            let subs = state.lists.view().subscriptions;
            let mine = subs
                .iter()
                .filter(|sub| sub.url == sub_url)
                .collect::<Vec<_>>();
            assert_eq!(mine.len(), 1, "Abo bleibt einmalig");
            assert_eq!(mine[0].name, "Mein Abo");
        }

        #[tokio::test]
        async fn selection_switches_areas_off() {
            let (state, app, admin) = admin_state();
            let body = file_body(
                r#","selected":{"subscriptions":false,"block":true,"allow":false,"devices":false}"#,
            );
            let res = post(&app, "/api/import/apply", &admin, &body).await;
            assert_eq!(res.status(), StatusCode::OK);
            let report = body_json(res).await;
            assert!(report["areas"]["block"]["created"].as_u64().unwrap() > 0);
            assert_eq!(report["areas"]["devices"]["created"], 0);
            assert!(state.lists.snapshot().allow.is_empty());
            assert!(state.clients.view().is_empty());
            assert!(state.lists.view().subscriptions.is_empty());
        }

        #[tokio::test]
        async fn report_downloads_as_a_file() {
            let (_state, app, admin) = admin_state();
            let res = post(&app, "/api/import/analyze", &admin, &file_body("")).await;
            let id = body_json(res).await["id"].as_str().unwrap().to_owned();
            let res = app
                .clone()
                .oneshot(get_req(&format!("/api/import/report/{id}"), &admin))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            let text = body_of(res).await;
            assert!(text.contains("AdGuard Home"), "{text}");
            assert!(text.contains("Nicht uebernommene"), "{text}");

            let res = app
                .clone()
                .oneshot(get_req("/api/import/report/deadbeef", &admin))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND);
        }

        #[tokio::test]
        async fn a_host_that_does_not_answer_is_reported() {
            let (_state, app, admin) = admin_state();
            // Port 1 nimmt nichts an, die Anfrage endet ohne Umwege.
            let body = format!(
                r#"{{"kind":"piHole6","url":"http://127.0.0.1:1","password":"{LAB_PASSWORD}"}}"#
            );
            let res = post(&app, "/api/import/probe", &admin, &body).await;
            assert!(
                matches!(res.status(), StatusCode::BAD_GATEWAY | StatusCode::GATEWAY_TIMEOUT),
                "{}",
                res.status()
            );

            // Pi-hole v5 hat keine API: der Weg ueber eine Adresse wird abgelehnt.
            let body = format!(
                r#"{{"kind":"piHole5","url":"http://127.0.0.1:1","password":"{LAB_PASSWORD}"}}"#
            );
            let res = post(&app, "/api/import/analyze", &admin, &body).await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        }

        #[tokio::test]
        async fn unreadable_and_oversized_files_are_refused() {
            let (_state, app, admin) = admin_state();
            let res = post(
                &app,
                "/api/import/probe",
                &admin,
                r#"{"file":"AAECAwQFBgcICQoL"}"#,
            )
            .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);

            let big = "A".repeat(import::MAX_UPLOAD / 3 * 4 + 64);
            let body = format!(r#"{{"file":"{big}"}}"#);
            let res = post(&app, "/api/import/analyze", &admin, &body).await;
            assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
        }

        #[tokio::test]
        async fn only_admins_may_import() {
            let (state, app, _admin) = admin_state();
            let bob = cookie_for(&state, "bob");
            let res = post(&app, "/api/import/analyze", &bob, &file_body("")).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
        }

        #[tokio::test]
        async fn credentials_never_surface_in_answers_or_audit() {
            let (state, app, admin) = admin_state();
            let mut seen = String::new();
            for path in ["/api/import/probe", "/api/import/analyze", "/api/import/apply"] {
                let res = post(&app, path, &admin, &file_body("")).await;
                assert_eq!(res.status(), StatusCode::OK, "{path}");
                seen.push_str(&body_of(res).await);
            }
            let res = post(&app, "/api/import/analyze", &admin, &file_body("")).await;
            let id = body_json(res).await["id"].as_str().unwrap().to_owned();
            let res = app
                .clone()
                .oneshot(get_req(&format!("/api/import/report/{id}"), &admin))
                .await
                .unwrap();
            seen.push_str(&body_of(res).await);
            for entry in state.audit.recent(200) {
                seen.push_str(&serde_json::to_string(&entry).unwrap());
            }
            assert!(
                !seen.contains(LAB_PASSWORD),
                "Zugangsdaten tauchen in Antwort, Bericht oder Audit auf"
            );
            for secret in LAB_ACCOUNT {
                assert!(
                    !seen.contains(secret),
                    "Konto der Quelle taucht in Antwort, Bericht oder Audit auf"
                );
            }
            assert!(
                state
                    .audit
                    .recent(200)
                    .iter()
                    .any(|entry| entry.action == "import.apply"),
                "Audit haelt den Lauf fest"
            );
        }

        /// Attrappe einer Quelle: je Pfad ein Status und ein Rumpf, eine
        /// Antwort je Verbindung. Gibt die Basisadresse zurueck.
        fn stub(routes: &'static [(&'static str, u16, &'static str)]) -> String {
            use std::io::{BufRead, BufReader, Write};
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { break };
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut first = String::new();
                    if reader.read_line(&mut first).is_err() {
                        continue;
                    }
                    // Kopfzeilen lesen, dann den Rumpf vollstaendig abholen:
                    // bleibt er liegen, bricht die Verbindung ab, bevor die
                    // Antwort ankommt.
                    let mut length = 0usize;
                    let mut line = String::new();
                    while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                        if let Some(value) = line
                            .to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(str::trim)
                            .and_then(|value| value.parse::<usize>().ok())
                        {
                            length = value;
                        }
                        line.clear();
                    }
                    if length > 0 {
                        let mut rest = vec![0u8; length];
                        let _ = std::io::Read::read_exact(&mut reader, &mut rest);
                    }
                    let path = first.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    let (status, body) = routes
                        .iter()
                        .find(|(route, _, _)| path.starts_with(route))
                        .map(|(_, status, body)| (*status, *body))
                        .unwrap_or((404, "{}"));
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(body.as_bytes());
                }
            });
            format!("http://{addr}")
        }

        /// Stand beider Stores als Zeichenkette, zum Vergleich davor und danach.
        fn snapshot_of(state: &AppState) -> String {
            let lists = state.lists.snapshot();
            format!(
                "{:?}|{:?}|{:?}|{:?}",
                lists.block,
                lists.allow,
                state.clients.view(),
                state.lists.view().subscriptions
            )
        }

        #[tokio::test]
        async fn wrong_credentials_are_reported_as_a_refused_login() {
            let (state, app, admin) = admin_state();
            let before = snapshot_of(&state);
            // Die Attrappe antwortet auf den Anmeldeweg mit 401, wie Pi-hole.
            let base = stub(&[("/api/auth", 401, r#"{"message":"password incorrect"}"#)]);
            let body = format!(
                r#"{{"kind":"piHole6","url":"{base}","password":"{LAB_PASSWORD}"}}"#
            );

            for path in [
                "/api/import/probe",
                "/api/import/analyze",
                "/api/import/apply",
            ] {
                let res = post(&app, path, &admin, &body).await;
                assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{path}");
                let text = body_of(res).await;
                assert!(text.contains("Anmeldung"), "{path}: {text}");
                assert!(!text.contains("erreichbar"), "{path}: {text}");
                assert!(!text.contains(LAB_PASSWORD), "{path}: {text}");
                assert!(!text.contains(&base), "{path}: {text}");
            }

            // AdGuard Home meldet dasselbe ueber seinen eigenen Weg.
            let adguard = stub(&[("/control/", 401, r#"{"message":"forbidden"}"#)]);
            let body = format!(
                r#"{{"kind":"adGuardHome","url":"{adguard}","username":"labor","password":"{LAB_PASSWORD}"}}"#
            );
            for path in [
                "/api/import/probe",
                "/api/import/analyze",
                "/api/import/apply",
            ] {
                let res = post(&app, path, &admin, &body).await;
                assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{path}");
            }
            assert_eq!(snapshot_of(&state), before, "Datenbestand unveraendert");
        }

        #[tokio::test]
        async fn a_refused_connection_stays_a_source_that_cannot_be_reached() {
            let (state, app, admin) = admin_state();
            let before = snapshot_of(&state);
            // Port 1 nimmt nichts an: das bleibt eine Stoerung der Verbindung
            // und wird nicht zur abgelehnten Anmeldung.
            let body = format!(
                r#"{{"kind":"piHole6","url":"http://127.0.0.1:1","password":"{LAB_PASSWORD}"}}"#
            );
            let res = post(&app, "/api/import/probe", &admin, &body).await;
            assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
            let text = body_of(res).await;
            assert!(text.contains("Verbindung fehlgeschlagen"), "{text}");
            assert!(!text.contains("Anmeldung"), "{text}");
            assert!(!text.contains("127.0.0.1"), "{text}");
            assert_eq!(snapshot_of(&state), before, "Datenbestand unveraendert");
        }

        #[tokio::test]
        async fn a_later_endpoint_that_fails_names_its_path_and_status() {
            let (state, app, admin) = admin_state();
            let before = snapshot_of(&state);
            // Anmeldung klappt, erst der Abruf der Eintraege antwortet mit 500.
            let base = stub(&[
                ("/api/auth", 200, r#"{"session":{"valid":true,"sid":"abc"}}"#),
                ("/api/domains", 500, r#"{"error":"kaputt"}"#),
            ]);
            let body = format!(
                r#"{{"kind":"piHole6","url":"{base}","password":"{LAB_PASSWORD}"}}"#
            );
            let res = post(&app, "/api/import/analyze", &admin, &body).await;
            assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
            let text = body_of(res).await;
            assert!(text.contains("/api/domains"), "{text}");
            assert!(text.contains("500"), "{text}");
            assert!(!text.contains(LAB_PASSWORD), "{text}");
            assert_eq!(snapshot_of(&state), before, "Datenbestand unveraendert");
        }

        #[tokio::test]
        async fn a_report_belongs_to_the_one_who_ran_it() {
            let (state, app, admin) = admin_state();
            let res = post(&app, "/api/import/analyze", &admin, &file_body("")).await;
            let id = body_json(res).await["id"].as_str().unwrap().to_owned();

            // Ein zweiter Administrator bekommt den fremden Bericht nicht.
            state
                .users
                .add_user("zweite", "adminpass1234", Role::Admin, false)
                .unwrap();
            let other = cookie_for(&state, "zweite");
            let res = app
                .clone()
                .oneshot(get_req(&format!("/api/import/report/{id}"), &other))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND);

            // Der Ersteller schon.
            let res = app
                .clone()
                .oneshot(get_req(&format!("/api/import/report/{id}"), &admin))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
        }
    }
}
