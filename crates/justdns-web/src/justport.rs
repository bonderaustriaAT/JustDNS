// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! JustPort: short names for home services, `kino.justdns` instead of
//! `192.168.20.40:8096`.
//!
//! * Web service: the name resolves to this node, the module web listener
//!   answers with a 302 to the target plus path and query. HTTPS for the name
//!   is refused before any certificate, so an HTTPS-first browser falls back
//!   to HTTP. With a certificate the entry also has an own domain
//!   (`kino.example.com`): answered locally like the short name, HTTPS on the
//!   module web port 443 with that certificate (SNI per name).
//! * Minecraft: the name resolves to the target IP, the port comes by SRV
//!   (`_minecraft._tcp.<name>`).
//! * Other: the name resolves to the target IP, the port stays.
//!
//! Entries live in their own file (`justport.json`), not in the settings blob,
//! and sync per entry across a cluster.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path as FsPath, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Json, Response};
use justdns_audit::AuditEntry;
use justdns_config::ConfigStore;
use justdns_dns::portal::{
    AccessLogEntry, CachedProxyResponse, Gate, GateRequest, PROXY_OWN_PATH, PortalHandler,
    PortalRequest, PortalResponse,
};
use justdns_dns::cert_store::{ALPN_HTTPS, CertStore};
use justdns_dns::local_ca::{self, CaInfo, LeafInfo, LocalCa};
use justdns_dns::proxy::{self, Admit, ProxyTarget, is_internal_target};
use justdns_rewrite::{CertLink, Rewriter, SrvRecord};
use rustls::ServerConfig;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use super::home::{HomeService, PORTAL_DOMAIN};
use super::justport_proxy::{self, AuthMode, Gatekeeper, Guard, ProxySettings};
use super::{AppState, Identity, record};

/// Owner key in the rewriter's managed names.
pub const OWNER: &str = "port";
/// Upper bound on entries (RAM, UI).
pub const MAX_ENTRIES: usize = 200;
const MAX_TARGET: usize = 512;
const MINECRAFT_PORT: u16 = 25565;
const STATUS_TTL: Duration = Duration::from_secs(20);
/// Built TLS configs are re-read after this (renewal, HA sync).
const TLS_TTL: Duration = Duration::from_secs(60);
/// Shorter for "nothing to serve" (certificate still arriving).
const TLS_MISS_TTL: Duration = Duration::from_secs(5);

/// Probe time, probed entry list, result.
type StatusCache = (Instant, Arc<Vec<PortEntry>>, HashMap<String, Reach>);
const CHECK_TIMEOUT: Duration = Duration::from_secs(2);

/// What a short name is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortKind {
    /// Browser: redirect.
    Web,
    /// Minecraft Java: SRV.
    Minecraft,
    /// Name only, port stays.
    Other,
}

/// One short name, as stored and synced.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortEntry {
    /// Single label, the address is `<name>.justdns`.
    pub name: String,
    pub kind: PortKind,
    /// Normalised target: URL for web, `ip[:port]` otherwise.
    pub target: String,
    #[serde(default = "enabled_default")]
    pub enabled: bool,
    /// Own domain for HTTPS, web only, only with a certificate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_name: Option<String>,
    /// Certificate for HTTPS, only with `public_name`.
    #[serde(flatten)]
    pub cert: CertLink,
    /// Reverse-proxy settings for the own domain, web only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxySettings>,
    /// HTTPS on the `.justdns` name with the local CA, web only, not with an
    /// own domain. Own HA collection.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_tls: bool,
}

/// HTTPS part of an entry, own HA collection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortTls {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_name: Option<String>,
    #[serde(flatten)]
    pub cert: CertLink,
}

impl PortEntry {
    /// Split off the HTTPS part; `None` when there is none.
    pub fn take_tls(&mut self) -> Option<PortTls> {
        let tls = PortTls {
            public_name: self.public_name.take(),
            cert: std::mem::take(&mut self.cert),
        };
        (tls.public_name.is_some() || !tls.cert.is_empty()).then_some(tls)
    }

    /// Entry without HTTPS fields.
    pub fn without_tls(mut self) -> Self {
        self.public_name = None;
        self.cert = CertLink::default();
        self.local_tls = false;
        self
    }
}

fn enabled_default() -> bool {
    true
}

/// A parsed target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// `scheme://authority` and a path (`""` or starting with `/`).
    Web {
        base: String,
        path: String,
        host: String,
        port: u16,
    },
    /// An address and an optional port.
    Addr { ip: IpAddr, port: Option<u16> },
}

impl Target {
    /// Where a reachability probe connects.
    fn probe(&self) -> Option<(String, u16)> {
        match self {
            Target::Web { host, port, .. } => Some((host.clone(), *port)),
            Target::Addr { ip, port } => port.map(|port| (ip.to_string(), port)),
        }
    }
}

/// The full address of a short name.
pub fn host_of(name: &str) -> String {
    format!("{name}.{PORTAL_DOMAIN}")
}

/// Normalise a typed name: lowercase, trimmed, `.justdns` dropped.
pub fn normalise_name(raw: &str) -> String {
    let name = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    let suffix = format!(".{PORTAL_DOMAIN}");
    name.strip_suffix(&suffix).unwrap_or(&name).to_owned()
}

/// Parse a typed target for `kind`. Returns the normalised text and the target.
pub fn parse_target(kind: PortKind, raw: &str) -> Result<(String, Target), String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("target is required".into());
    }
    if raw.len() > MAX_TARGET {
        return Err("target is too long".into());
    }
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("target must not contain spaces".into());
    }
    match kind {
        PortKind::Web => parse_web(raw),
        PortKind::Minecraft => parse_addr(raw, Some(MINECRAFT_PORT)),
        PortKind::Other => parse_addr(raw, None),
    }
}

fn parse_web(raw: &str) -> Result<(String, Target), String> {
    let with_scheme = if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("http://{raw}")
    };
    if with_scheme.contains('#') || with_scheme.contains('?') {
        return Err("target must not contain ? or #".into());
    }
    let uri: Uri = with_scheme
        .parse()
        .map_err(|_| "target is not a valid address".to_owned())?;
    let scheme = uri.scheme_str().unwrap_or_default().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err("target must start with http:// or https://".into());
    }
    let authority = uri
        .authority()
        .ok_or_else(|| "target has no host".to_owned())?;
    if authority.as_str().contains('@') {
        return Err("target must not contain a user name".into());
    }
    let host = authority
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if host.parse::<IpAddr>().is_err() && !justdns_rewrite::valid_host(&host) {
        return Err("target host is not valid".into());
    }
    if host == PORTAL_DOMAIN || host.ends_with(&format!(".{PORTAL_DOMAIN}")) {
        return Err("target must not be a .justdns name".into());
    }
    // Only `host` or `host:digits`.
    let rest = authority
        .as_str()
        .strip_prefix(authority.host())
        .unwrap_or("?");
    let port_ok = rest.is_empty()
        || rest
            .strip_prefix(':')
            .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if !port_ok || (!rest.is_empty() && authority.port_u16().is_none()) {
        return Err("target port is not valid".into());
    }
    let default_port = if scheme == "https" { 443 } else { 80 };
    let port = authority.port_u16().unwrap_or(default_port);
    if port == 0 {
        return Err("target port is not valid".into());
    }
    let host_text = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.clone()
    };
    let base = if port == default_port {
        format!("{scheme}://{host_text}")
    } else {
        format!("{scheme}://{host_text}:{port}")
    };
    let path = match uri.path() {
        "/" | "" => String::new(),
        path => path.to_owned(),
    };
    Ok((
        format!("{base}{path}"),
        Target::Web {
            base,
            path,
            host,
            port,
        },
    ))
}

fn parse_addr(raw: &str, default_port: Option<u16>) -> Result<(String, Target), String> {
    if raw.contains("://") || raw.contains('/') {
        return Err("target must be an IP address with an optional port".into());
    }
    let (ip, port) = if let Ok(socket) = raw.parse::<SocketAddr>() {
        (socket.ip(), Some(socket.port()))
    } else {
        let bare = raw.trim_start_matches('[').trim_end_matches(']');
        let ip = bare
            .parse::<IpAddr>()
            .map_err(|_| "target must be an IP address with an optional port".to_owned())?;
        (ip, default_port)
    };
    if port == Some(0) {
        return Err("target port is not valid".into());
    }
    if ip.is_unspecified() || ip.is_multicast() {
        return Err("target IP is not usable".into());
    }
    let text = match (ip, port) {
        (IpAddr::V6(v6), Some(port)) => format!("[{v6}]:{port}"),
        (ip, Some(port)) => format!("{ip}:{port}"),
        (ip, None) => ip.to_string(),
    };
    Ok((text, Target::Addr { ip, port }))
}

/// Normalise a typed own domain; `None` when blank.
pub fn normalise_public_name(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(name) = raw
        .map(justdns_rewrite::normalise)
        .filter(|name| !name.is_empty())
    else {
        return Ok(None);
    };
    if !justdns_rewrite::valid_host(&name) || !name.contains('.') {
        return Err("own domain is not a valid name".into());
    }
    if name == PORTAL_DOMAIN || name.ends_with(&format!(".{PORTAL_DOMAIN}")) {
        return Err("own domain must not be a .justdns name".into());
    }
    Ok(Some(name))
}

/// Validate and normalise one entry (syntax only).
pub fn normalise_entry(entry: &PortEntry) -> Result<(PortEntry, Target), String> {
    let name = normalise_name(&entry.name);
    if !justdns_rewrite::valid_alias_name(&name) {
        return Err("name: letters, digits and hyphen only, no dots".into());
    }
    let (target, parsed) = parse_target(entry.kind, &entry.target)?;
    let public_name = normalise_public_name(entry.public_name.as_deref())?;
    let cert = entry
        .cert
        .cleaned()
        .ok_or_else(|| "invalid certificate link".to_owned())?;
    if (public_name.is_some() || !cert.is_empty()) && entry.kind != PortKind::Web {
        return Err("own domain and certificate only for web services".into());
    }
    if entry.local_tls && entry.kind != PortKind::Web {
        return Err("local HTTPS only for web services".into());
    }
    if entry.local_tls && public_name.is_some() {
        return Err("local HTTPS and an own domain exclude each other".into());
    }
    match (&public_name, cert.is_empty()) {
        (Some(_), true) => return Err("an own domain needs a certificate".into()),
        (None, false) => return Err("a certificate needs an own domain".into()),
        _ => {}
    }
    let proxy = match (&entry.proxy, entry.kind) {
        (Some(settings), PortKind::Web) => justport_proxy::normalise(settings)?,
        _ => None,
    };
    if let (Some(settings), Target::Web { host, .. }) = (&proxy, &parsed)
        && settings.verify_tls
        && host.parse::<IpAddr>().is_ok()
    {
        return Err("checking the target's certificate needs a host name as target, not an IP".into());
    }
    Ok((
        PortEntry {
            name,
            kind: entry.kind,
            target,
            enabled: entry.enabled,
            public_name,
            cert,
            proxy,
            local_tls: entry.local_tls,
        },
        parsed,
    ))
}

/// The redirect address for a request `path` and `query`.
pub fn location(base: &str, target_path: &str, path: &str, query: &str) -> String {
    let mut out = String::from(base);
    if target_path.is_empty() {
        out.push_str(if path.is_empty() { "/" } else { path });
    } else if path.is_empty() || path == "/" {
        out.push_str(target_path);
    } else {
        out.push_str(target_path.trim_end_matches('/'));
        out.push_str(path);
    }
    if !query.is_empty() {
        out.push('?');
        out.push_str(query);
    }
    out
}

#[derive(Default)]
struct Table {
    active: bool,
    /// Host → (base, path) of enabled web entries.
    web: HashMap<String, (String, String)>,
    /// Host → certificate source.
    tls: HashMap<String, TlsFrom>,
    /// Proxied host (own domain or local HTTPS name) → reverse-proxy target.
    proxy: HashMap<String, ProxyTarget>,
    /// Proxied host → load balancer (wraps one or more targets).
    balancers: HashMap<String, Arc<proxy::LoadBalancer>>,
    /// Proxied host → access list and login, only where set.
    guard: HashMap<String, Arc<Guard>>,
    /// Short name and own domain → proxied host (HTTP goes there over HTTPS).
    to_public: HashMap<String, String>,
    /// `.justdns` names with local HTTPS.
    local: Vec<String>,
    /// Host → path-based routing rules (sorted: exact before prefix, longest first).
    path_routes: HashMap<String, Vec<CompiledPathRoute>>,
    /// Hosts with force_https enabled.
    force_https: HashSet<String>,
    /// Redirect domain → target public host.
    domain_redirects: HashMap<String, String>,
}

struct CompiledPathRoute {
    match_type: PathMatchType,
    path: String,
    /// Key into `balancers` for the route's target.
    balancer_key: String,
}

#[derive(PartialEq, Eq)]
enum PathMatchType {
    Exact,
    Prefix,
}

/// Where the certificate of a host comes from.
#[derive(Clone)]
enum TlsFrom {
    /// Stored certificate; `true` = only if it covers the host.
    Link(CertLink, bool),
    /// Leaf of the local CA.
    Local,
}

/// Link to stored certificate id.
pub type CertResolver = Box<dyn Fn(&CertLink) -> Option<String> + Send + Sync>;

/// Where certificates come from (set by the binary).
struct TlsSource {
    store: Arc<CertStore>,
    /// Link to stored certificate id (JustACME order to its certificate).
    resolve: CertResolver,
}

/// Host → (built at, config); `None` = nothing to serve.
type TlsCache = HashMap<String, (Instant, Option<Arc<ServerConfig>>)>;

#[derive(Serialize, Deserialize, Default)]
struct Stored {
    #[serde(default)]
    entries: Vec<PortEntry>,
}

/// File form read entry by entry: one unknown entry keeps the rest.
#[derive(Deserialize)]
struct StoredRaw {
    #[serde(default)]
    entries: Vec<serde_json::Value>,
}

/// Reachability of one entry.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reach {
    /// `None` when there is nothing to probe (no port).
    pub reachable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
}

/// The JustPort service: entries, the live table and the redirect handler.
pub struct PortService {
    path: PathBuf,
    config: ConfigStore,
    rewriter: Arc<Rewriter>,
    home: Arc<HomeService>,
    entries: RwLock<Arc<Vec<PortEntry>>>,
    table: RwLock<Arc<Table>>,
    /// Serialises read-modify-write of the file.
    write: Mutex<()>,
    /// Serialises `refresh`, which always reads the newest state.
    refreshing: Mutex<()>,
    web_up: std::sync::atomic::AtomicBool,
    status: tokio::sync::Mutex<Option<StatusCache>>,
    /// Re-runs the listener reconcile after an entry change (set by the binary).
    on_change: OnceLock<Box<dyn Fn() + Send + Sync>>,
    tls_source: OnceLock<TlsSource>,
    /// Local CA for HTTPS on `.justdns` names.
    local_ca: OnceLock<Arc<LocalCa>>,
    tls_cache: Mutex<TlsCache>,
    /// Bumped by `reload_certs`; a build from an older round is not cached.
    tls_round: std::sync::atomic::AtomicU64,
    /// Access list, login sessions and Basic-Auth of proxied domains.
    gate: Gatekeeper,
    /// Ring buffer for proxy access log entries.
    access_log: Mutex<AccessLogRing>,
    /// Response cache for proxied responses.
    response_cache: Mutex<ResponseCache>,
}

struct AccessLogRing {
    entries: Vec<AccessLogEntry>,
    capacity: usize,
    write_pos: usize,
}

/// Cached proxy response.
struct CachedResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    expires: std::time::Instant,
}

/// Per-host response cache settings.
struct HostCacheConfig {
    max_ttl_secs: u32,
    max_body_kb: u32,
}

/// Response cache: host+method+path → cached response.
struct ResponseCache {
    entries: HashMap<String, CachedResponse>,
    /// Host → cache config (only hosts with cache_enabled).
    configs: HashMap<String, HostCacheConfig>,
    max_entries: usize,
}

impl ResponseCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            configs: HashMap::new(),
            max_entries: 2000,
        }
    }

    fn get(&self, key: &str) -> Option<&CachedResponse> {
        let entry = self.entries.get(key)?;
        if entry.expires > std::time::Instant::now() {
            Some(entry)
        } else {
            None
        }
    }

    fn insert(&mut self, key: String, entry: CachedResponse) {
        if self.entries.len() >= self.max_entries {
            // Evict expired entries first.
            let now = std::time::Instant::now();
            self.entries.retain(|_, v| v.expires > now);
        }
        if self.entries.len() < self.max_entries {
            self.entries.insert(key, entry);
        }
    }

    #[allow(dead_code)]
    fn clear_host(&mut self, host: &str) {
        let prefix = format!("{host}\x00");
        self.entries.retain(|k, _| !k.starts_with(&prefix));
    }
}

/// Store error: HTTP status and message.
pub type PortError = (StatusCode, String);

fn bad(message: impl Into<String>) -> PortError {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

impl PortService {
    /// Load `path` (missing = empty). A broken file is moved aside, never lost.
    pub fn load(
        path: impl Into<PathBuf>,
        config: ConfigStore,
        rewriter: Arc<Rewriter>,
        home: Arc<HomeService>,
    ) -> Arc<Self> {
        let path = path.into();
        let entries = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<StoredRaw>(&bytes) {
                Ok(stored) => clean(
                    stored
                        .entries
                        .into_iter()
                        .filter_map(|value| match serde_json::from_value(value) {
                            Ok(entry) => Some(entry),
                            Err(error) => {
                                warn!(%error, "JustPort entry unreadable, skipped");
                                None
                            }
                        })
                        .collect(),
                ),
                Err(error) => {
                    let aside = path.with_extension(format!("json.broken-{}", super::now_ms()));
                    warn!(%error, aside = %aside.display(), "JustPort file unreadable, moved aside");
                    let _ = std::fs::rename(&path, &aside);
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        let this = Arc::new(Self {
            path,
            config,
            rewriter,
            home,
            entries: RwLock::new(Arc::new(entries)),
            table: RwLock::new(Arc::new(Table::default())),
            write: Mutex::new(()),
            refreshing: Mutex::new(()),
            web_up: std::sync::atomic::AtomicBool::new(false),
            status: tokio::sync::Mutex::new(None),
            on_change: OnceLock::new(),
            tls_source: OnceLock::new(),
            local_ca: OnceLock::new(),
            tls_cache: Mutex::new(HashMap::new()),
            tls_round: std::sync::atomic::AtomicU64::new(0),
            gate: Gatekeeper::default(),
            access_log: Mutex::new(AccessLogRing {
                entries: Vec::new(),
                capacity: 10_000,
                write_pos: 0,
            }),
            response_cache: Mutex::new(ResponseCache::new()),
        });
        this.refresh();
        this
    }

    /// Hook run after an entry change, e.g. to reconcile the listeners.
    pub fn set_on_change(&self, hook: Box<dyn Fn() + Send + Sync>) {
        let _ = self.on_change.set(hook);
    }

    /// End the proxy logins of `user`.
    pub fn end_sessions(&self, user: &str) {
        self.gate.end_sessions(user);
    }

    /// Device list for the group part of access lists.
    pub fn set_clients(&self, clients: justdns_clients::ClientStore) {
        self.gate.set_clients(clients);
    }

    /// Certificate source for HTTPS of entries with an own domain.
    pub fn set_tls_source(&self, store: Arc<CertStore>, resolve: CertResolver) {
        let _ = self.tls_source.set(TlsSource { store, resolve });
        self.reload_certs();
    }

    /// Local CA for HTTPS on `.justdns` names.
    pub fn set_local_ca(&self, ca: Arc<LocalCa>) {
        ca.register("justport", &self.table().local);
        let _ = self.local_ca.set(ca);
        self.reload_certs();
    }

    /// The local CA, if set.
    pub fn local_ca(&self) -> Option<&Arc<LocalCa>> {
        self.local_ca.get()
    }

    /// Whether an entry uses local HTTPS.
    pub fn uses_local_tls(&self) -> bool {
        self.snapshot().iter().any(|e| e.local_tls)
    }

    /// Drop built TLS configs, e.g. after a certificate change.
    pub fn reload_certs(&self) {
        self.tls_round
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.tls_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Error when a stored certificate does not cover `host`. A JustACME order
    /// without certificate yet passes.
    fn check_cover(&self, host: &str, link: &CertLink) -> Result<(), PortError> {
        let Some(source) = self.tls_source.get() else {
            return Ok(());
        };
        let Some(id) = (source.resolve)(link) else {
            return Ok(());
        };
        match source.store.info(&id) {
            Some(info)
                if info
                    .sans
                    .iter()
                    .any(|san| super::justacme::covers(san, host)) =>
            {
                Ok(())
            }
            Some(_) => Err(bad(format!("the certificate does not cover {host}"))),
            None => Ok(()),
        }
    }

    /// TLS config for `sni`, if the entry has a usable certificate.
    pub fn tls_for(&self, sni: &str) -> Option<Arc<ServerConfig>> {
        let table = self.table();
        if !table.active {
            return None;
        }
        let from = table.tls.get(sni)?;
        {
            let cache = self
                .tls_cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some((at, config)) = cache.get(sni)
                && at.elapsed()
                    < if config.is_some() {
                        TLS_TTL
                    } else {
                        TLS_MISS_TTL
                    }
            {
                return config.clone();
            }
        }
        // Build without the lock (file read); stale round not cached.
        let round = self.tls_round.load(std::sync::atomic::Ordering::SeqCst);
        let built = match from {
            TlsFrom::Link(link, must_cover) => self.build_tls(sni, link, *must_cover),
            TlsFrom::Local => self.local_ca.get()?.config_for(sni, ALPN_HTTPS),
        };
        let mut cache = self
            .tls_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.tls_round.load(std::sync::atomic::Ordering::SeqCst) == round {
            cache.insert(sni.to_owned(), (Instant::now(), built.clone()));
        }
        built
    }

    fn build_tls(
        &self,
        host: &str,
        link: &CertLink,
        must_cover: bool,
    ) -> Option<Arc<ServerConfig>> {
        let source = self.tls_source.get()?;
        let id = (source.resolve)(link)?;
        // No fallback to the default certificate.
        if !source.store.exists(&id) {
            return None;
        }
        let info = source.store.info(&id)?;
        if must_cover
            && !info
                .sans
                .iter()
                .any(|san| super::justacme::covers(san, host))
        {
            return None;
        }
        match source.store.build_config(Some(&id), ALPN_HTTPS) {
            Ok(config) => Some(Arc::new(config)),
            Err(error) => {
                warn!(%host, %error, "JustPort certificate unusable");
                None
            }
        }
    }

    /// The stored entries.
    pub fn snapshot(&self) -> Vec<PortEntry> {
        self.entries
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .clone()
    }

    #[cfg(test)]
    pub(crate) fn rewriter_lookup(&self, name: &str) -> Option<Vec<IpAddr>> {
        self.rewriter.lookup(name)
    }

    #[cfg(test)]
    pub(crate) fn rewriter_set_manual(&self, name: &str, ip: IpAddr) {
        self.rewriter.set_resolved([(name.to_owned(), vec![ip])]);
    }

    /// Whether the module serves anything that needs the web listener.
    pub fn active(&self) -> bool {
        self.table().active
    }

    fn table(&self) -> Arc<Table> {
        self.table
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Rebuild the managed names, SRV records and redirect table. Returns
    /// whether the web listener is needed.
    pub fn refresh(&self) -> bool {
        let _guard = self
            .refreshing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let settings = self.config.get();
        let enabled = settings.modules.just_port.enabled;
        let entries = self.snapshot();
        let node = self.home.node_ips(&settings);
        let mut names: Vec<(String, Vec<IpAddr>)> = Vec::new();
        let mut srv: Vec<(String, SrvRecord)> = Vec::new();
        let mut web = HashMap::new();
        let mut tls = HashMap::new();
        let mut proxy = HashMap::new();
        let mut balancers: HashMap<String, Arc<proxy::LoadBalancer>> = HashMap::new();
        let mut guard = HashMap::new();
        let mut to_public = HashMap::new();
        let mut local = Vec::new();
        let mut path_routes: HashMap<String, Vec<CompiledPathRoute>> = HashMap::new();
        let mut force_https_set: HashSet<String> = HashSet::new();
        let mut domain_redirects: HashMap<String, String> = HashMap::new();
        if enabled {
            for entry in entries.iter().filter(|e| e.enabled) {
                let Ok((_, target)) = parse_target(entry.kind, &entry.target) else {
                    continue;
                };
                let host = host_of(&entry.name);
                match (entry.kind, target) {
                    (
                        PortKind::Web,
                        Target::Web {
                            base,
                            path,
                            host: target_host,
                            port,
                        },
                    ) => {
                        names.push((host.clone(), node.clone()));
                        let target = ProxyTarget {
                            https: base.starts_with("https://"),
                            host: target_host,
                            port,
                            path: path.clone(),
                            addrs: Vec::new(),
                            options: justport_proxy::options(entry.proxy.as_ref()),
                        };
                        if is_internal_target(&target) {
                            tracing::warn!(
                                name = %entry.name,
                                host = %target.host,
                                port = target.port,
                                "Reverse-Proxy: Ziel ist eine interne Adresse",
                            );
                        }
                        let rules = Guard::new(&entry.name, entry.proxy.as_ref()).map(Arc::new);
                        let lb = build_load_balancer(
                            &target,
                            entry.proxy.as_ref(),
                            entry.kind,
                            &entry.target,
                        );
                        if let Some(public) = &entry.public_name
                            && !entry.cert.is_empty()
                        {
                            names.push((public.clone(), node.clone()));
                            web.insert(public.clone(), (base.clone(), path.clone()));
                            tls.insert(public.clone(), TlsFrom::Link(entry.cert.clone(), false));
                            tls.insert(host.clone(), TlsFrom::Link(entry.cert.clone(), true));
                            to_public.insert(host.clone(), public.clone());
                            to_public.insert(public.clone(), public.clone());
                            balancers.insert(public.clone(), Arc::new(lb));
                            proxy.insert(public.clone(), target);
                            if let Some(rules) = rules {
                                guard.insert(public.clone(), rules);
                            }
                        } else if entry.local_tls {
                            tls.insert(host.clone(), TlsFrom::Local);
                            to_public.insert(host.clone(), host.clone());
                            balancers.insert(host.clone(), Arc::new(lb));
                            proxy.insert(host.clone(), target);
                            if let Some(rules) = rules {
                                guard.insert(host.clone(), rules);
                            }
                            local.push(host.clone());
                        }
                        // Build path-based routes.
                        if let Some(ps) = entry.proxy.as_ref() {
                            let routing_host = to_public.get(&host).cloned().unwrap_or_else(|| host.clone());
                            let mut routes = Vec::new();
                            for (i, route) in ps.path_routes.iter().enumerate() {
                                let bkey = format!("{}::route::{}", routing_host, i);
                                if let Ok((
                                    _,
                                    Target::Web {
                                        base: rb,
                                        path: rp,
                                        host: rh,
                                        port: rport,
                                    },
                                )) = parse_target(entry.kind, &route.target)
                                {
                                    let rt = ProxyTarget {
                                        https: rb.starts_with("https://"),
                                        host: rh,
                                        port: rport,
                                        path: rp,
                                        addrs: Vec::new(),
                                        options: justport_proxy::options(entry.proxy.as_ref()),
                                    };
                                    balancers.insert(bkey.clone(), Arc::new(proxy::LoadBalancer::single(rt)));
                                    routes.push(CompiledPathRoute {
                                        match_type: if route.match_type == "exact" {
                                            PathMatchType::Exact
                                        } else {
                                            PathMatchType::Prefix
                                        },
                                        path: route.path.clone(),
                                        balancer_key: bkey,
                                    });
                                }
                            }
                            if !routes.is_empty() {
                                // Sort: exact first, then longest prefix first.
                                routes.sort_by(|a, b| {
                                    match (&a.match_type, &b.match_type) {
                                        (PathMatchType::Exact, PathMatchType::Prefix) => std::cmp::Ordering::Less,
                                        (PathMatchType::Prefix, PathMatchType::Exact) => std::cmp::Ordering::Greater,
                                        _ => b.path.len().cmp(&a.path.len()),
                                    }
                                });
                                path_routes.insert(routing_host, routes);
                            }
                        }
                        // Redirect settings.
                        if let Some(ps) = entry.proxy.as_ref() {
                            let pub_host = to_public.get(&host).cloned().unwrap_or_else(|| host.clone());
                            if ps.force_https {
                                force_https_set.insert(pub_host.clone());
                            }
                            for rd in &ps.redirect_domains {
                                let rd_host = host_of(rd);
                                names.push((rd_host.clone(), node.clone()));
                                domain_redirects.insert(rd_host, pub_host.clone());
                            }
                        }
                        web.insert(host, (base, path));
                    }
                    (PortKind::Minecraft, Target::Addr { ip, port }) => {
                        names.push((host.clone(), vec![ip]));
                        srv.push((
                            format!("_minecraft._tcp.{host}"),
                            SrvRecord {
                                priority: 0,
                                weight: 5,
                                port: port.unwrap_or(MINECRAFT_PORT),
                                target: host,
                            },
                        ));
                    }
                    (_, Target::Addr { ip, .. }) => names.push((host, vec![ip])),
                    _ => {}
                }
            }
        }
        let count = names.len();
        self.rewriter.set_managed(OWNER, names);
        self.rewriter.set_managed_srv(OWNER, srv);
        let active = enabled && !web.is_empty() && !node.is_empty();
        let was = self.table();
        *self.table.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(Table {
            active,
            web,
            tls,
            proxy,
            balancers,
            guard,
            to_public,
            local: local.clone(),
            path_routes,
            force_https: force_https_set,
            domain_redirects,
        });
        // Update response cache configs from proxy settings.
        {
            let table = self.table();
            let mut cache = self.response_cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.configs.clear();
            for entry in entries.iter().filter(|e| e.enabled) {
                if let Some(ps) = entry.proxy.as_ref() {
                    if ps.cache_enabled {
                        let host = table.to_public.get(&host_of(&entry.name)).cloned()
                            .unwrap_or_else(|| host_of(&entry.name));
                        cache.configs.insert(host, HostCacheConfig {
                            max_ttl_secs: ps.cache_max_ttl_secs,
                            max_body_kb: ps.cache_max_body_kb,
                        });
                    }
                }
            }
        }
        self.reload_certs();
        if let Some(ca) = self.local_ca.get() {
            ca.retain("justport", &local);
        }
        if !enabled && !was.active && was.web.is_empty() {
            return active;
        }
        justdns_journal::info(justdns_journal::Area::Home, "justport-refresh")
            .detail(format!(
                "JustPort {}: {count} names, web names point to {node:?}",
                if enabled { "on" } else { "off" },
            ))
            .record();
        active
    }

    /// Replace all entries (HA sync, backup restore). Invalid ones are skipped.
    pub fn replace(&self, entries: Vec<PortEntry>) -> Result<(), PortError> {
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = clean(entries);
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        let mut current = self.snapshot();
        current.sort_by(|a, b| a.name.cmp(&b.name));
        if entries == current {
            return Ok(());
        }
        self.store(entries)
    }

    /// Create (`old` = `None`) or update the entry named `old`.
    pub fn save(&self, old: Option<&str>, entry: &PortEntry) -> Result<PortEntry, PortError> {
        self.save_inner(old, entry, false)
    }

    /// All checks of [`Self::save`], nothing stored.
    pub fn check(&self, old: Option<&str>, entry: &PortEntry) -> Result<PortEntry, PortError> {
        self.save_inner(old, entry, true)
    }

    fn save_inner(
        &self,
        old: Option<&str>,
        entry: &PortEntry,
        dry: bool,
    ) -> Result<PortEntry, PortError> {
        let (entry, _) = normalise_entry(entry).map_err(bad)?;
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = self.snapshot();
        let index = match old {
            Some(old) => {
                let old = normalise_name(old);
                Some(
                    entries
                        .iter()
                        .position(|e| e.name == old)
                        .ok_or((StatusCode::NOT_FOUND, "unknown short name".to_owned()))?,
                )
            }
            None => None,
        };
        if entries
            .iter()
            .enumerate()
            .any(|(i, e)| e.name == entry.name && Some(i) != index)
        {
            return Err(bad("this name is already used by JustPort"));
        }
        let host = host_of(&entry.name);
        let renamed = index.is_none_or(|i| entries[i].name != entry.name);
        if renamed
            && self
                .config
                .get()
                .home
                .portals
                .iter()
                .any(|p| p.host == host)
            || self.rewriter.managed_by_other(OWNER, &host)
        {
            return Err(bad("this name is already used by a JustHome portal"));
        }
        if renamed && self.rewriter.has_manual(&host) {
            return Err(bad("this name already has a DNS rewrite"));
        }
        if let Some(public) = &entry.public_name {
            if entries
                .iter()
                .enumerate()
                .any(|(i, e)| Some(i) != index && e.public_name.as_deref() == Some(public.as_str()))
            {
                return Err(bad("this own domain is already used by JustPort"));
            }
            let before = index.and_then(|i| entries[i].public_name.as_deref());
            if before != Some(public.as_str()) {
                if self.rewriter.has_manual(public) {
                    return Err(bad("this own domain already has a DNS rewrite"));
                }
                if self.rewriter.managed_by_other(OWNER, public)
                    || self
                        .config
                        .get()
                        .home
                        .portals
                        .iter()
                        .any(|p| p.host == *public)
                {
                    return Err(bad("this own domain is already used by another module"));
                }
            }
        }
        // Changed link or domain: the certificate must cover the domain.
        let before = index.map(|i| &entries[i]);
        let changed =
            before.is_none_or(|b| b.public_name != entry.public_name || b.cert != entry.cert);
        if changed && let Some(public) = &entry.public_name {
            self.check_cover(public, &entry.cert)?;
        }
        if dry {
            return Ok(entry);
        }
        match index {
            Some(index) => entries[index] = entry.clone(),
            None => {
                if entries.len() >= MAX_ENTRIES {
                    return Err(bad(format!("at most {MAX_ENTRIES} short names")));
                }
                entries.push(entry.clone());
            }
        }
        self.store(entries)?;
        Ok(entry)
    }

    /// Remove the entry `name`. Returns whether it existed.
    pub fn remove(&self, name: &str) -> Result<Option<PortEntry>, PortError> {
        let name = normalise_name(name);
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = self.snapshot();
        let Some(index) = entries.iter().position(|e| e.name == name) else {
            return Ok(None);
        };
        let removed = entries.remove(index);
        self.store(entries)?;
        Ok(Some(removed))
    }

    fn store(&self, mut entries: Vec<PortEntry>) -> Result<(), PortError> {
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        write_atomic(
            &self.path,
            &Stored {
                entries: entries.clone(),
            },
        )
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
        *self.entries.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(entries);
        self.refresh();
        if let Some(hook) = self.on_change.get() {
            hook();
        }
        Ok(())
    }

    /// Reachability per entry name, cached for a short while.
    pub async fn reach(&self) -> HashMap<String, Reach> {
        let mut cache = self.status.lock().await;
        let current = self
            .entries
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        // Cache only for the same entry list.
        if let Some((at, of, map)) = cache.as_ref()
            && at.elapsed() < STATUS_TTL
            && Arc::ptr_eq(of, &current)
        {
            return map.clone();
        }
        let mut tasks = tokio::task::JoinSet::new();
        let mut map = HashMap::new();
        for entry in current.iter().filter(|e| e.enabled).cloned() {
            let probe = parse_target(entry.kind, &entry.target)
                .ok()
                .and_then(|(_, target)| target.probe());
            let Some((host, port)) = probe else {
                map.insert(
                    entry.name,
                    Reach {
                        reachable: None,
                        latency_ms: None,
                    },
                );
                continue;
            };
            let own = self.rewriter.lookup(&host).unwrap_or_default();
            tasks.spawn(async move {
                let latency = super::home::probe_with(&host, &own, port, CHECK_TIMEOUT).await;
                (entry.name, latency)
            });
        }
        while let Some(Ok((name, latency))) = tasks.join_next().await {
            map.insert(
                name,
                Reach {
                    reachable: Some(latency.is_some()),
                    latency_ms: latency,
                },
            );
        }
        *cache = Some((Instant::now(), current, map.clone()));
        map
    }

    fn redirect(&self, request: &PortalRequest) -> PortalResponse {
        let table = self.table();
        let Some((base, path)) = table.web.get(&request.host) else {
            return PortalResponse {
                status: 404,
                content_type: "text/plain; charset=utf-8",
                headers: Vec::new(),
                body: Bytes::from_static(b"not found"),
            };
        };
        // Only while the certificate is served, else the old redirect.
        let proxied = table.to_public.get(&request.host);
        let public = proxied
            .filter(|public| !request.https || **public != request.host)
            .filter(|public| self.tls_for(public).is_some());
        // Gated: never a direct way to the target.
        if public.is_none()
            && let Some(proxied) = proxied
            && table.guard.contains_key(proxied)
        {
            let (status, text): (u16, &'static [u8]) = if request.https && *proxied == request.host {
                (421, b"misdirected request")
            } else {
                (503, b"HTTPS not ready")
            };
            return PortalResponse {
                status,
                content_type: "text/plain; charset=utf-8",
                headers: vec![("cache-control", "no-store".to_owned())],
                body: Bytes::from_static(text),
            };
        }
        let to = if let Some(public) = public {
            // Own domain: HTTPS through the reverse proxy.
            let path = if request.path.is_empty() {
                "/"
            } else {
                &request.path
            };
            let mut to = format!("https://{public}{path}");
            if !request.query.is_empty() {
                to.push('?');
                to.push_str(&request.query);
            }
            to
        } else {
            location(base, path, &request.path, &request.query)
        };
        let shown = html_escape(&to);
        PortalResponse {
            status: 302,
            content_type: "text/html; charset=utf-8",
            headers: vec![
                ("location", to),
                ("cache-control", "no-store".to_owned()),
                ("referrer-policy", "no-referrer".to_owned()),
            ],
            body: Bytes::from(format!(
                "<!doctype html><meta charset=\"utf-8\"><title>JustPort</title><a href=\"{shown}\">{shown}</a>\n"
            )),
        }
    }
}

impl PortalHandler for PortService {
    fn tls_config(&self, sni: &str) -> Option<Arc<ServerConfig>> {
        self.tls_for(sni)
    }

    fn claims(&self, host: &str) -> bool {
        let table = self.table();
        table.active && (table.web.contains_key(host) || table.domain_redirects.contains_key(host))
    }

    fn serve(
        &self,
        request: PortalRequest,
    ) -> Pin<Box<dyn Future<Output = PortalResponse> + Send + '_>> {
        let table = self.table();
        if request.proxied
            && request.path.starts_with(PROXY_OWN_PATH)
            && table.proxy.contains_key(&request.host)
        {
            let guard = table.guard.get(&request.host).cloned();
            return Box::pin(async move {
                self.gate
                    .serve(&self.home, guard.as_deref(), request)
                    .await
            });
        }
        let answer = self.redirect(&request);
        Box::pin(async move { answer })
    }

    fn set_listening(&self, up: bool) {
        self.web_up.store(up, std::sync::atomic::Ordering::Relaxed);
    }

    fn refuse_tls(&self, sni: &str) -> bool {
        self.claims(sni)
    }

    fn proxy_force_https(&self, host: &str) -> bool {
        let table = self.table();
        table.active && table.force_https.contains(host)
    }

    fn proxy_redirect(&self, host: &str, path: &str) -> Option<String> {
        let table = self.table();
        if !table.active {
            return None;
        }
        let target_host = table.domain_redirects.get(host)?;
        Some(format!("https://{target_host}{path}"))
    }

    fn proxy_cache_get(&self, host: &str, path: &str) -> Option<CachedProxyResponse> {
        let cache = self.response_cache.lock().unwrap_or_else(|e| e.into_inner());
        if !cache.configs.contains_key(host) {
            return None;
        }
        let key = format!("{host}\x00{path}");
        let entry = cache.get(&key)?;
        Some(CachedProxyResponse {
            status: entry.status,
            headers: entry.headers.clone(),
            body: entry.body.clone().into(),
        })
    }

    fn proxy_cache_store(&self, host: &str, path: &str, response: CachedProxyResponse) {
        let mut cache = self.response_cache.lock().unwrap_or_else(|e| e.into_inner());
        let config = match cache.configs.get(host) {
            Some(c) => c,
            None => return,
        };
        let max_body = if config.max_body_kb > 0 {
            config.max_body_kb as usize * 1024
        } else {
            512 * 1024
        };
        if response.body.len() > max_body {
            return;
        }
        // Use configured TTL override, or the Cache-Control value (default 300s).
        let ttl_secs = if config.max_ttl_secs > 0 {
            config.max_ttl_secs
        } else {
            300
        };
        let key = format!("{host}\x00{path}");
        cache.insert(key, CachedResponse {
            status: response.status,
            headers: response.headers,
            body: response.body.to_vec(),
            expires: std::time::Instant::now() + std::time::Duration::from_secs(ttl_secs as u64),
        });
    }

    fn proxy_target(&self, host: &str, path: &str, client: IpAddr) -> Option<ProxyTarget> {
        let table = self.table();
        if !table.active {
            return None;
        }
        // Path-based routing: check path routes first, fall back to default.
        let lb = if let Some(routes) = table.path_routes.get(host) {
            match_path_route(routes, path)
                .and_then(|r| table.balancers.get(&r.balancer_key))
                .or_else(|| table.balancers.get(host))?
        } else {
            table.balancers.get(host)?
        };
        let mut target = lb.pick(client)?.clone();
        if target.host.parse::<IpAddr>().is_err() {
            target.addrs = self.rewriter.lookup(&target.host).unwrap_or_default();
        }
        Some(target)
    }

    fn proxy_gate(
        &self,
        host: &str,
        request: GateRequest,
    ) -> Pin<Box<dyn Future<Output = Gate> + Send + '_>> {
        let guard = self.table().guard.get(host).cloned();
        let host = host.to_owned();
        Box::pin(async move {
            match guard {
                Some(guard) => self.gate.gate(&self.home, &host, &guard, request).await,
                None => Gate::Pass(Admit::default()),
            }
        })
    }

    fn proxy_access_log(&self, entry: AccessLogEntry) {
        let mut ring = self.access_log.lock().unwrap_or_else(|e| e.into_inner());
        let pos = ring.write_pos;
        let cap = ring.capacity;
        if ring.entries.len() < cap {
            ring.entries.push(entry);
        } else {
            ring.entries[pos % cap] = entry;
        }
        ring.write_pos = pos + 1;
    }
}

/// Valid entries only, first of each name wins, capped. A bad HTTPS part is
/// dropped, the entry kept; an own domain used twice stays with the first.
fn clean(entries: Vec<PortEntry>) -> Vec<PortEntry> {
    let mut out: Vec<PortEntry> = Vec::new();
    for entry in entries {
        let normalised = normalise_entry(&entry).or_else(|error| {
            // Without own domain and proxy: never served without its rules.
            let mut plain = entry.clone().without_tls();
            plain.proxy = None;
            let plain = normalise_entry(&plain);
            if plain.is_ok() {
                warn!(name = %entry.name, %error, "JustPort HTTPS settings dropped");
            }
            plain
        });
        match normalised {
            Ok((mut entry, _)) if !out.iter().any(|e| e.name == entry.name) => {
                if entry.public_name.is_some()
                    && out.iter().any(|e| e.public_name == entry.public_name)
                {
                    warn!(name = %entry.name, "JustPort own domain used twice, dropped");
                    justdns_journal::warn(justdns_journal::Area::Home, "justport-domain-dropped")
                        .detail(format!(
                            "JustPort {}: own domain {} already used by another entry, HTTPS removed",
                            host_of(&entry.name),
                            entry.public_name.as_deref().unwrap_or_default(),
                        ))
                        .record();
                    entry = entry.without_tls();
                }
                out.push(entry);
            }
            Ok(_) => {}
            Err(error) => warn!(name = %entry.name, %error, "JustPort entry skipped"),
        }
    }
    out
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn write_atomic(path: &FsPath, stored: &Stored) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(stored).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(&json)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

// ---------------------------------------------------------------------------
// Dashboard API
// ---------------------------------------------------------------------------

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": message.into() }))).into_response()
}

/// `GET /api/justport`
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PortView {
    enabled: bool,
    domain: &'static str,
    server_ipv4: String,
    server_ipv6: String,
    listening: bool,
    max_entries: usize,
    /// Entries as JSON, Basic-Auth hash removed.
    entries: Vec<serde_json::Value>,
    /// Names a manual rewrite or JustHome portal now shadows.
    conflicts: Vec<String>,
}

pub(crate) fn view(state: &AppState) -> PortView {
    let settings = state.config.get();
    let port = &state.port;
    let node = port.home.node_ips(&settings);
    let entries = port.snapshot();
    let portals: Vec<&str> = settings
        .home
        .portals
        .iter()
        .map(|p| p.host.as_str())
        .collect();
    let conflicts = entries
        .iter()
        .filter(|e| {
            let host = host_of(&e.name);
            let public = e.public_name.as_deref();
            port.rewriter.has_manual(&host)
                || portals.contains(&host.as_str())
                || public.is_some_and(|p| port.rewriter.has_manual(p) || portals.contains(&p))
        })
        .map(|e| e.name.clone())
        .collect();
    PortView {
        enabled: settings.modules.just_port.enabled,
        domain: PORTAL_DOMAIN,
        server_ipv4: node
            .iter()
            .find(|ip| ip.is_ipv4())
            .map(ToString::to_string)
            .unwrap_or_default(),
        server_ipv6: node
            .iter()
            .find(|ip| ip.is_ipv6())
            .map(ToString::to_string)
            .unwrap_or_default(),
        listening: port.web_up.load(std::sync::atomic::Ordering::Relaxed),
        max_entries: MAX_ENTRIES,
        entries: entries.iter().map(shown).collect(),
        conflicts,
    }
}

pub(crate) async fn get_port(State(state): State<AppState>) -> Json<PortView> {
    Json(view(&state))
}

/// `?check=1`: validate only, before a certificate is ordered.
#[derive(Deserialize, Default)]
pub(crate) struct CheckQuery {
    #[serde(default)]
    check: Option<String>,
}

/// An entry as the dashboard sees it (no Basic-Auth hash).
fn shown(entry: &PortEntry) -> serde_json::Value {
    let mut value = serde_json::to_value(entry).unwrap_or_default();
    justport_proxy::redact(&mut value);
    value
}

/// Hash a new Basic-Auth password, or keep the stored hash. `dry` skips the
/// hashing (placeholder only).
async fn prepare_secret(
    body: &mut PortEntry,
    stored: Option<&PortEntry>,
    dry: bool,
) -> Result<(), PortError> {
    let Some(auth) = body.proxy.as_mut().map(|p| &mut p.auth) else {
        return Ok(());
    };
    if auth.mode != AuthMode::Basic {
        auth.basic_password.clear();
        auth.basic_hash.clear();
        return Ok(());
    }
    let password = std::mem::take(&mut auth.basic_password);
    if password.is_empty() {
        // Hash never comes from the dashboard, only from the stored entry.
        auth.basic_hash = stored
            .and_then(|e| e.proxy.as_ref())
            .filter(|p| p.auth.mode == AuthMode::Basic)
            .map(|p| p.auth.basic_hash.clone())
            .unwrap_or_default();
        return Ok(());
    }
    if password.len() > super::MAX_PASSWORD_BYTES {
        return Err(bad("Basic-Auth: the password is too long"));
    }
    auth.basic_hash = if dry {
        "$argon2id$check".to_owned()
    } else {
        super::blocking(move || justdns_auth::hash_secret(&password))
            .await?
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
    };
    Ok(())
}

/// Mint the local CA when an entry needs it, only on one node of a cluster: a
/// second fresh root would win the sync and replace the installed one.
/// Then issue or renew the leaves ahead of the first visit.
pub(crate) fn tend_local_ca(state: &AppState) {
    // Not between refresh and apply of an HA sync.
    let _sync = super::ha_sync_guard();
    tend_local_ca_held(state);
}

/// [`tend_local_ca`] with the HA sync lock already held.
pub(crate) fn tend_local_ca_held(state: &AppState) {
    let Some(ca) = state.port.local_ca() else {
        return;
    };
    let minted = state.certs.as_ref().is_some_and(|store| store.has_auto());
    if !state.port.uses_local_tls() && !state.home.uses_local_tls() && !minted {
        return;
    }
    if super::mints_local_ca(state) {
        if ca.info().is_none() {
            match ca.ensure() {
                Ok(true) => {
                    state.port.reload_certs();
                    justdns_journal::info(justdns_journal::Area::Home, "justport-local-ca")
                        .detail("JustDNS CA created")
                        .record();
                }
                Ok(false) => {}
                Err(error) => warn!(%error, "JustDNS CA not created"),
            }
        } else if ca.legacy() {
            // Old root limited to .justdns: cannot sign the other certificates.
            match ca.rotate() {
                Ok(()) => {
                    state.port.reload_certs();
                    justdns_journal::warn(justdns_journal::Area::Home, "justport-local-ca")
                        .detail("JustDNS CA replaced (no longer limited to .justdns), install it again on the devices")
                        .record();
                }
                Err(error) => warn!(%error, "JustDNS CA not replaced"),
            }
        }
        if let Some(store) = &state.certs {
            let ips: Vec<std::net::IpAddr> = crate::support::system::local_ipv4()
                .into_iter()
                .filter_map(|s| s.parse().ok())
                .collect();
            let changed = store.reissue_auto(&ips);
            if !changed.is_empty() {
                match &state.cert_reload {
                    Some(reload) => reload(),
                    None => state.port.reload_certs(),
                }
                justdns_journal::info(justdns_journal::Area::Tls, "cert-local-ca")
                    .detail(format!(
                        "{} certificate(s) issued from the JustDNS CA",
                        changed.len()
                    ))
                    .record();
            }
        }
    }
    for host in state.port.table().local.iter() {
        let _ = state.port.tls_for(host);
    }
    for host in state.home.local_hosts() {
        let _ = state.home.tls_config_for(&host);
    }
}

/// Keep the local CA and its leaves current.
pub(crate) fn spawn_local_ca(state: AppState) {
    super::liveness::spawn_supervised("justport-ca", None, move || {
        std::thread::sleep(Duration::from_secs(30));
        move || {
            tend_local_ca(&state);
            std::thread::sleep(Duration::from_secs(3600));
        }
    });
}

/// Local CA as the dashboard sees it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalCaView {
    /// `false` without a store (no data directory).
    available: bool,
    /// Root files unreadable: only a new CA by hand replaces them.
    broken: bool,
    ca: Option<CaInfo>,
    leaves: Vec<LeafInfo>,
    /// Leaf lifetime today (CA/B SC-081).
    max_leaf_days: u64,
}

/// `GET /api/justport/local-ca`
pub(crate) async fn get_local_ca(State(state): State<AppState>) -> Json<LocalCaView> {
    let ca = state.port.local_ca().cloned();
    let view = tokio::task::spawn_blocking(move || LocalCaView {
        available: ca.is_some(),
        broken: ca.as_ref().is_some_and(|ca| ca.broken()),
        ca: ca.as_ref().and_then(|ca| ca.info()),
        leaves: ca.as_ref().map(|ca| ca.leaves()).unwrap_or_default(),
        max_leaf_days: local_ca::max_leaf_days(super::now_ms() / 1000),
    })
    .await;
    Json(view.unwrap_or(LocalCaView {
        available: false,
        broken: false,
        ca: None,
        leaves: Vec::new(),
        max_leaf_days: local_ca::max_leaf_days(super::now_ms() / 1000),
    }))
}

/// `GET /api/justport/local-ca/justdns-ca.pem|.crt`: the root to install.
pub(crate) async fn download_local_ca(
    State(state): State<AppState>,
    Path(file): Path<String>,
) -> Response {
    let ca = state.port.local_ca();
    let (body, kind) = match file.as_str() {
        "justdns-ca.pem" => (
            ca.and_then(|ca| ca.ca_pem()).map(String::into_bytes),
            "application/x-pem-file",
        ),
        "justdns-ca.crt" => (ca.and_then(|ca| ca.ca_der()), "application/x-x509-ca-cert"),
        _ => return error(StatusCode::NOT_FOUND, "unknown file"),
    };
    match body {
        Some(body) => (
            [
                (axum::http::header::CONTENT_TYPE, kind.to_owned()),
                (
                    axum::http::header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{file}\""),
                ),
                (axum::http::header::CACHE_CONTROL, "no-store".to_owned()),
            ],
            body,
        )
            .into_response(),
        None => error(StatusCode::NOT_FOUND, "no local CA yet"),
    }
}

/// `POST /api/justport/local-ca/rotate`: new root, every device has to trust
/// it again. Also creates the first one.
pub(crate) async fn rotate_local_ca(State(state): State<AppState>, identity: Identity) -> Response {
    let Some(ca) = state.port.local_ca().cloned() else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "no local CA store");
    };
    let first = ca.info().is_none() && !ca.broken();
    let done = tokio::task::spawn_blocking(move || {
        if first { ca.ensure().map(|_| ()) } else { ca.rotate() }
    })
    .await
    .map_err(std::io::Error::other)
    .and_then(|result| result);
    match done {
        Ok(()) => {
            state.port.reload_certs();
            let tended = state.clone();
            let _ = tokio::task::spawn_blocking(move || tend_local_ca(&tended)).await;
            record(
                &state,
                AuditEntry::success(&identity.username, "justport.ca")
                    .detail(if first { "created" } else { "renewed" }),
            );
            get_local_ca(State(state)).await.into_response()
        }
        Err(e) => {
            record(
                &state,
                AuditEntry::failure(&identity.username, "justport.ca").detail(e.to_string()),
            );
            error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
        }
    }
}

/// Dry run with a placeholder link, so the own domain can be checked first.
fn dry_run(state: &AppState, old: Option<&str>, body: &PortEntry) -> Response {
    let mut body = body.clone();
    if body.public_name.is_some() && body.cert.is_empty() {
        body.cert.acme_order_id = Some("check".to_owned());
    }
    match state.port.check(old, &body) {
        Ok(entry) => Json(shown(&entry.without_tls())).into_response(),
        Err((status, message)) => error(status, message),
    }
}

/// `POST /api/justport/entries`
pub(crate) async fn create_entry(
    State(state): State<AppState>,
    identity: Identity,
    axum::extract::Query(query): axum::extract::Query<CheckQuery>,
    Json(mut body): Json<PortEntry>,
) -> Response {
    if let Err((status, message)) = prepare_secret(&mut body, None, query.check.is_some()).await {
        return error(status, message);
    }
    if query.check.is_some() {
        return dry_run(&state, None, &body);
    }
    let checked = super::check_cert_link(&state, &body.cert, &[]).map(|_| ());
    match checked.and_then(|()| state.port.save(None, &body)) {
        Ok(entry) => {
            if entry.local_tls {
                let state = state.clone();
                let _ = tokio::task::spawn_blocking(move || tend_local_ca(&state)).await;
            }
            record(
                &state,
                AuditEntry::success(&identity.username, "justport.create")
                    .target(&entry.name)
                    .detail(format!("{} -> {}", host_of(&entry.name), entry.target)),
            );
            info!(name = %entry.name, "JustPort name created");
            (StatusCode::CREATED, Json(shown(&entry))).into_response()
        }
        Err((status, message)) => {
            record(
                &state,
                AuditEntry::failure(&identity.username, "justport.create")
                    .detail(format!("HTTP {}: {message}", status.as_u16())),
            );
            error(status, message)
        }
    }
}

/// `PUT /api/justport/entries/{name}`
pub(crate) async fn update_entry(
    State(state): State<AppState>,
    identity: Identity,
    Path(name): Path<String>,
    axum::extract::Query(query): axum::extract::Query<CheckQuery>,
    Json(raw): Json<serde_json::Value>,
) -> Response {
    let mut body: PortEntry = match serde_json::from_value(raw.clone()) {
        Ok(body) => body,
        Err(e) => return error(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()),
    };
    let stored = state
        .port
        .snapshot()
        .into_iter()
        .find(|e| e.name == normalise_name(&name));
    // No HTTPS keys sent (older client): keep the stored part.
    let sent = ["publicName", "certId", "acmeOrderId"]
        .iter()
        .any(|key| raw.get(key).is_some());
    if !sent && let Some(stored) = &stored {
        body.public_name.clone_from(&stored.public_name);
        body.cert = stored.cert.clone();
    }
    if raw.get("localTls").is_none()
        && let Some(stored) = &stored
    {
        // An own domain replaces local HTTPS.
        body.local_tls = stored.local_tls && body.public_name.as_deref().is_none_or(str::is_empty);
    }
    // No proxy key sent (older client): keep the stored settings.
    if raw.get("proxy").is_none()
        && let Some(stored) = &stored
    {
        body.proxy.clone_from(&stored.proxy);
    } else if let Err((status, message)) =
        prepare_secret(&mut body, stored.as_ref(), query.check.is_some()).await
    {
        return error(status, message);
    }
    if query.check.is_some() {
        return dry_run(&state, Some(&name), &body);
    }
    // Own stored link allowed even if dangling.
    let kept: Vec<CertLink> = stored.into_iter().map(|e| e.cert).collect();
    let checked = super::check_cert_link(&state, &body.cert, &kept).map(|_| ());
    match checked.and_then(|()| state.port.save(Some(&name), &body)) {
        Ok(entry) => {
            if entry.local_tls {
                let state = state.clone();
                let _ = tokio::task::spawn_blocking(move || tend_local_ca(&state)).await;
            }
            record(
                &state,
                AuditEntry::success(&identity.username, "justport.update")
                    .target(&entry.name)
                    .detail(format!("{} -> {}", host_of(&entry.name), entry.target)),
            );
            Json(shown(&entry)).into_response()
        }
        Err((status, message)) => {
            record(
                &state,
                AuditEntry::failure(&identity.username, "justport.update")
                    .target(&name)
                    .detail(format!("HTTP {}: {message}", status.as_u16())),
            );
            error(status, message)
        }
    }
}

/// `DELETE /api/justport/entries/{name}`
pub(crate) async fn delete_entry(
    State(state): State<AppState>,
    identity: Identity,
    Path(name): Path<String>,
) -> Response {
    match state.port.remove(&name) {
        Ok(Some(entry)) => {
            record(
                &state,
                AuditEntry::success(&identity.username, "justport.delete")
                    .target(&entry.name)
                    .detail(host_of(&entry.name)),
            );
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(None) => {
            record(
                &state,
                AuditEntry::failure(&identity.username, "justport.delete")
                    .target(&name)
                    .detail("HTTP 404: unknown short name"),
            );
            error(StatusCode::NOT_FOUND, "unknown short name")
        }
        Err((status, message)) => {
            record(
                &state,
                AuditEntry::failure(&identity.username, "justport.delete")
                    .target(&name)
                    .detail(format!("HTTP {}: {message}", status.as_u16())),
            );
            error(status, message)
        }
    }
}

/// Cluster agreement on the JustPort entries.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClusterReach {
    nodes: usize,
    same: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StatusView {
    reach: HashMap<String, Reach>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cluster: Option<ClusterReach>,
}

/// `GET /api/justport/status`
pub(crate) async fn get_status(State(state): State<AppState>) -> Json<StatusView> {
    let reach = state.port.reach().await;
    let cluster = if state.ha.enabled() {
        let own = state
            .ha
            .local_checksums()
            .get("justport")
            .map(|sum| sum.hash.clone())
            .unwrap_or_default();
        let live = state.ha.diag().live();
        let peers = state.ha.status().peers;
        let same = peers
            .iter()
            .filter_map(|peer| peer.peer_node_id.as_ref())
            .filter(|id| {
                live.get(*id).is_some_and(|peer| {
                    peer.checksums
                        .get("justport")
                        .map(|sum| sum.hash.as_str())
                        .unwrap_or("")
                        == own
                })
            })
            .count();
        Some(ClusterReach {
            nodes: peers.len() + 1,
            same: same + 1,
        })
    } else {
        None
    };
    Json(StatusView { reach, cluster })
}

/// `GET /api/justport/access-log`
pub(crate) async fn get_access_log(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<AccessLogParams>,
) -> Json<Vec<AccessLogView>> {
    let ring = state.port.access_log.lock().unwrap_or_else(|e| e.into_inner());
    let limit = params.limit.unwrap_or(100).min(1000) as usize;
    let host_filter = params.host.as_deref();
    let total = ring.entries.len();
    if total == 0 {
        return Json(Vec::new());
    }
    let start = ring.write_pos.saturating_sub(total);
    let mut out = Vec::with_capacity(limit);
    for i in (start..ring.write_pos).rev() {
        let entry = &ring.entries[i % total];
        if let Some(h) = host_filter {
            if entry.host != h {
                continue;
            }
        }
        out.push(AccessLogView {
            timestamp: entry
                .timestamp
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            client: entry.client.to_string(),
            host: entry.host.clone(),
            method: entry.method.clone(),
            path: entry.path.clone(),
            status: entry.status,
            latency_ms: entry.latency_ms,
            bytes_sent: entry.bytes_sent,
        });
        if out.len() >= limit {
            break;
        }
    }
    Json(out)
}

#[derive(Deserialize)]
pub(crate) struct AccessLogParams {
    limit: Option<u32>,
    host: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct AccessLogView {
    timestamp: u64,
    client: String,
    host: String,
    method: String,
    path: String,
    status: u16,
    latency_ms: u64,
    bytes_sent: u64,
}

fn match_path_route<'a>(routes: &'a [CompiledPathRoute], path: &str) -> Option<&'a CompiledPathRoute> {
    for route in routes {
        match route.match_type {
            PathMatchType::Exact => {
                if path == route.path {
                    return Some(route);
                }
            }
            PathMatchType::Prefix => {
                if path.starts_with(&route.path) {
                    return Some(route);
                }
            }
        }
    }
    None
}

fn build_load_balancer(
    primary: &ProxyTarget,
    settings: Option<&justport_proxy::ProxySettings>,
    kind: PortKind,
    _raw_target: &str,
) -> proxy::LoadBalancer {
    let backends = settings.map(|s| &s.backends).cloned().unwrap_or_default();
    if backends.is_empty() {
        return proxy::LoadBalancer::single(primary.clone());
    }
    let strategy = settings
        .map(|s| match s.lb_strategy {
            justport_proxy::LbStrategy::RoundRobin => proxy::LbStrategy::RoundRobin,
            justport_proxy::LbStrategy::Weighted => proxy::LbStrategy::Weighted,
            justport_proxy::LbStrategy::LeastConnections => proxy::LbStrategy::LeastConnections,
            justport_proxy::LbStrategy::IpHash => proxy::LbStrategy::IpHash,
        })
        .unwrap_or_default();
    let mut targets: Vec<(ProxyTarget, u32)> = vec![(primary.clone(), 1)];
    for backend in &backends {
        if let Ok((
            _,
            Target::Web {
                base,
                path,
                host: target_host,
                port,
            },
        )) = parse_target(kind, &backend.target)
        {
            let t = ProxyTarget {
                https: base.starts_with("https://"),
                host: target_host,
                port,
                path,
                addrs: Vec::new(),
                options: justport_proxy::options(settings),
            };
            targets.push((t, backend.weight));
        }
    }
    proxy::LoadBalancer::new(targets, strategy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web(raw: &str) -> Target {
        parse_target(PortKind::Web, raw).unwrap().1
    }

    #[test]
    fn web_targets_parse_and_normalise() {
        let (text, target) = parse_target(PortKind::Web, "192.168.20.40:8096").unwrap();
        assert_eq!(text, "http://192.168.20.40:8096");
        assert_eq!(
            target,
            Target::Web {
                base: "http://192.168.20.40:8096".into(),
                path: String::new(),
                host: "192.168.20.40".into(),
                port: 8096
            }
        );
        let (text, _) = parse_target(PortKind::Web, "HTTPS://NAS.lan:443/web/").unwrap();
        assert_eq!(text, "https://nas.lan/web/");
        let (text, _) = parse_target(PortKind::Web, "http://[fd00::5]:8080").unwrap();
        assert_eq!(text, "http://[fd00::5]:8080");
        for bad in [
            "",
            "ftp://x.lan",
            "javascript:alert(1)",
            "http://nas.lan:abc",
            "http://user@nas.lan",
            "http://nas.lan/?a=1",
            "http://nas.lan/#x",
            "http://bad_host",
            "http://nas.lan:0",
            "kino.justdns",
            "http://Kino.JustDNS/",
            "a b",
        ] {
            assert!(parse_target(PortKind::Web, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn addr_targets_parse() {
        let (text, target) = parse_target(PortKind::Minecraft, "192.168.20.30").unwrap();
        assert_eq!(text, "192.168.20.30:25565");
        assert!(matches!(
            target,
            Target::Addr {
                port: Some(25565),
                ..
            }
        ));
        let (text, _) = parse_target(PortKind::Minecraft, "192.168.20.30:25566").unwrap();
        assert_eq!(text, "192.168.20.30:25566");
        let (text, _) = parse_target(PortKind::Other, "192.168.20.12").unwrap();
        assert_eq!(text, "192.168.20.12");
        let (text, _) = parse_target(PortKind::Other, "[fd00::1]:22").unwrap();
        assert_eq!(text, "[fd00::1]:22");
        for bad in [
            "mc.lan:25565",
            "http://1.2.3.4",
            "0.0.0.0",
            "1.2.3.4:0",
            "224.0.0.1",
        ] {
            assert!(parse_target(PortKind::Minecraft, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_normalise() {
        assert_eq!(normalise_name(" Kino.JustDNS. "), "kino");
        let entry = PortEntry {
            name: "kino.lan".into(),
            kind: PortKind::Web,
            target: "1.2.3.4:80".into(),
            enabled: true,
            public_name: None,
            cert: CertLink::default(),
            proxy: None,
            local_tls: false,
        };
        assert!(normalise_entry(&entry).is_err(), "dots refused");
    }

    #[test]
    fn location_keeps_path_and_query() {
        let Target::Web { base, path, .. } = web("192.168.20.40:8096") else {
            unreachable!()
        };
        assert_eq!(
            location(&base, &path, "/", ""),
            "http://192.168.20.40:8096/"
        );
        assert_eq!(
            location(&base, &path, "/web/index.html", "a=1"),
            "http://192.168.20.40:8096/web/index.html?a=1"
        );
        let Target::Web { base, path, .. } = web("https://nas.lan:5001/app/") else {
            unreachable!()
        };
        assert_eq!(location(&base, &path, "/", ""), "https://nas.lan:5001/app/");
        assert_eq!(
            location(&base, &path, "/x", "q"),
            "https://nas.lan:5001/app/x?q"
        );
    }

    #[test]
    fn clean_drops_invalid_and_duplicates() {
        let entries = vec![
            PortEntry {
                name: "kino".into(),
                kind: PortKind::Web,
                target: "1.2.3.4:8096".into(),
                enabled: true,
                public_name: None,
                cert: CertLink::default(),
                proxy: None,
                local_tls: false,
            },
            PortEntry {
                name: "Kino".into(),
                kind: PortKind::Web,
                target: "1.2.3.5:8096".into(),
                enabled: true,
                public_name: None,
                cert: CertLink::default(),
                proxy: None,
                local_tls: false,
            },
            PortEntry {
                name: "bad".into(),
                kind: PortKind::Minecraft,
                target: "http://x".into(),
                enabled: true,
                public_name: None,
                cert: CertLink::default(),
                proxy: None,
                local_tls: false,
            },
        ];
        let cleaned = clean(entries);
        assert_eq!(cleaned.len(), 1);
        assert_eq!(cleaned[0].target, "http://1.2.3.4:8096");
    }
}
