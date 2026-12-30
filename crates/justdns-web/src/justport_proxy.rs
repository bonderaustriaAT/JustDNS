// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! JustPort reverse-proxy settings per entry: headers, limits, access list and
//! login before the target (JustDNS account or Basic-Auth).

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use justdns_audit::AuditEntry;
use justdns_auth::{Role, SessionStore};
use justdns_clients::{ClientMatch, ClientResolver, ClientStore};
use justdns_dns::portal::{Gate, GateRequest, PROXY_OWN_PATH, PortalRequest, PortalResponse};
use justdns_dns::proxy::{self, Admit, HeaderRule, ProxyOptions};
use serde::{Deserialize, Serialize};

use super::home::{self, HomeService, Labels, LoginPage};

/// Header rules per direction.
pub const MAX_RULES: usize = 20;
pub const MAX_NETWORKS: usize = 50;
pub const MAX_GROUPS: usize = 50;
pub const MAX_USERS: usize = 50;
const MAX_HEADER_NAME: usize = 64;
const MAX_HEADER_VALUE: usize = 1024;
const MAX_BASIC_USER: usize = 64;
pub const RESPONSE_TIMEOUT_RANGE: (u32, u32) = (5, 3600);
pub const IDLE_TIMEOUT_RANGE: (u32, u32) = (15, 86_400);
pub const MAX_BODY_MB: u32 = 102_400;
/// Session cookie of the proxy login (host-only, HTTPS only).
pub const SESSION_COOKIE: &str = "__Host-justport";
const SESSION_TTL: Duration = Duration::from_secs(12 * 60 * 60);
/// Checked Basic-Auth credentials are trusted this long (Argon2 per request is
/// too slow).
const BASIC_CACHE_TTL: Duration = Duration::from_secs(5 * 60);
const BASIC_CACHE_MAX: usize = 1024;
/// Device list snapshot for group checks.
const RESOLVER_TTL: Duration = Duration::from_secs(10);
const MAX_NEXT: usize = 2048;

/// Load-balancing strategy.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LbStrategy {
    #[default]
    RoundRobin,
    Weighted,
    LeastConnections,
    IpHash,
}

/// One backend target for load balancing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Backend {
    pub target: String,
    #[serde(default = "backend_weight_default")]
    pub weight: u32,
}

fn backend_weight_default() -> u32 {
    1
}

impl Default for Backend {
    fn default() -> Self {
        Self {
            target: String::new(),
            weight: 1,
        }
    }
}

/// A path-based routing rule: prefix or exact match to a target.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathRoute {
    /// "prefix" or "exact".
    #[serde(default = "path_route_match_default")]
    pub match_type: String,
    /// Path pattern, e.g. "/api" for prefix, "/health" for exact.
    pub path: String,
    /// Target address (same format as entry target).
    pub target: String,
}

fn path_route_match_default() -> String {
    "prefix".to_owned()
}

/// Proxy settings of an entry with an own domain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProxySettings {
    /// Send the target's host as `Host` instead of the own domain.
    pub host_target: bool,
    /// Check the target's certificate (HTTPS targets).
    pub verify_tls: bool,
    pub websocket: bool,
    pub request_headers: Vec<HeaderSetting>,
    pub response_headers: Vec<HeaderSetting>,
    pub security_headers: Vec<SecurityHeader>,
    pub response_timeout_secs: u32,
    pub idle_timeout_secs: u32,
    /// Upload limit, 0 = none.
    pub max_body_mb: u32,
    pub access: AccessSettings,
    pub auth: AuthSettings,
    /// Additional backends for load balancing (empty = single target from entry).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub backends: Vec<Backend>,
    /// Load-balancing strategy (only relevant with backends).
    #[serde(default, skip_serializing_if = "is_default_lb")]
    pub lb_strategy: LbStrategy,
    /// Rate limit: max requests per minute per client IP (0 = no limit).
    #[serde(default)]
    pub rate_limit_per_ip: u32,
    /// Rate limit: max requests per minute total (0 = no limit).
    #[serde(default)]
    pub rate_limit_total: u32,
    /// Path-based routing rules (prefix/exact match).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path_routes: Vec<PathRoute>,
    /// HTTP→HTTPS redirect (301).
    #[serde(default)]
    pub force_https: bool,
    /// Domain redirects: old domain → this entry's public domain (301).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redirect_domains: Vec<String>,
    /// Response cache: respect Cache-Control headers from the target.
    #[serde(default)]
    pub cache_enabled: bool,
    /// Override: max TTL in seconds for cached responses (0 = use Cache-Control).
    #[serde(default)]
    pub cache_max_ttl_secs: u32,
    /// Max cached response body size in KiB (0 = default 512 KiB).
    #[serde(default)]
    pub cache_max_body_kb: u32,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            host_target: false,
            verify_tls: false,
            websocket: true,
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            security_headers: Vec::new(),
            response_timeout_secs: proxy::RESPONSE_TIMEOUT.as_secs() as u32,
            idle_timeout_secs: proxy::PROXY_IDLE_TIMEOUT.as_secs() as u32,
            max_body_mb: 0,
            access: AccessSettings::default(),
            auth: AuthSettings::default(),
            backends: Vec::new(),
            lb_strategy: LbStrategy::default(),
            rate_limit_per_ip: 0,
            rate_limit_total: 0,
            path_routes: Vec::new(),
            force_https: false,
            redirect_domains: Vec::new(),
            cache_enabled: false,
            cache_max_ttl_secs: 0,
            cache_max_body_kb: 0,
        }
    }
}

fn is_default_lb(s: &LbStrategy) -> bool {
    *s == LbStrategy::RoundRobin
}

/// Set or remove one header.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HeaderSetting {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub remove: bool,
}

/// Preset response headers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SecurityHeader {
    Hsts,
    Frame,
    Referrer,
    Nosniff,
    Csp,
}

impl SecurityHeader {
    fn rule(self) -> HeaderRule {
        let (name, value) = match self {
            Self::Hsts => ("strict-transport-security", "max-age=31536000"),
            Self::Frame => ("x-frame-options", "SAMEORIGIN"),
            Self::Referrer => ("referrer-policy", "strict-origin-when-cross-origin"),
            Self::Nosniff => ("x-content-type-options", "nosniff"),
            Self::Csp => (
                "content-security-policy",
                "upgrade-insecure-requests; frame-ancestors 'self'",
            ),
        };
        HeaderRule {
            name: name.to_owned(),
            value: Some(value.to_owned()),
        }
    }
}

/// Who may open the site. Both empty = everyone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AccessSettings {
    /// IP addresses and CIDR ranges.
    pub networks: Vec<String>,
    /// Device group ids.
    pub groups: Vec<String>,
}

impl AccessSettings {
    fn is_open(&self) -> bool {
        self.networks.is_empty() && self.groups.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthMode {
    #[default]
    Off,
    /// JustDNS account, login page on the own domain.
    Justdns,
    /// HTTP Basic-Auth with one own user.
    Basic,
}

/// Login before the target.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AuthSettings {
    pub mode: AuthMode,
    /// Allowed JustDNS accounts, empty = every account.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub users: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub basic_user: String,
    /// Argon2id hash of the Basic-Auth password.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub basic_hash: String,
    /// New password from the dashboard, hashed before storing; never written.
    #[serde(skip_serializing)]
    pub basic_password: String,
}

/// Header names a rule may not touch (framing, hop-by-hop, routing).
const FORBIDDEN_REQUEST: &[&str] = &[
    "host",
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "content-length",
    "expect",
];
const FORBIDDEN_RESPONSE: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "content-length",
];

fn header_token(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_HEADER_NAME
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
        })
}

fn header_value(value: &str) -> bool {
    value.len() <= MAX_HEADER_VALUE && value.bytes().all(|b| b == b'\t' || (0x20..0x7f).contains(&b))
}

fn clean_rules(
    rules: &[HeaderSetting],
    forbidden: &[&str],
    what: &str,
) -> Result<Vec<HeaderSetting>, String> {
    if rules.len() > MAX_RULES {
        return Err(format!("at most {MAX_RULES} {what}"));
    }
    rules
        .iter()
        .map(|rule| {
            let name = rule.name.trim().to_owned();
            if !header_token(&name) {
                return Err(format!("{what}: \"{name}\" is not a valid header name"));
            }
            if forbidden.contains(&name.to_ascii_lowercase().as_str()) {
                return Err(format!("{what}: {name} cannot be changed"));
            }
            let value = if rule.remove {
                String::new()
            } else {
                rule.value.trim().to_owned()
            };
            if !header_value(&value) {
                return Err(format!("{what}: the value of {name} is not valid"));
            }
            Ok(HeaderSetting {
                name,
                value,
                remove: rule.remove,
            })
        })
        .collect()
}

fn clean_list(items: &[String], max: usize, what: &str) -> Result<Vec<String>, String> {
    if items.len() > max {
        return Err(format!("at most {max} {what}"));
    }
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let item = item.trim().to_owned();
        if item.is_empty() || item.len() > 128 || item.chars().any(char::is_control) {
            return Err(format!("{what}: \"{item}\" is not valid"));
        }
        if !out.contains(&item) {
            out.push(item);
        }
    }
    Ok(out)
}

/// Validate and normalise; `None` when everything is at its default.
pub fn normalise(settings: &ProxySettings) -> Result<Option<ProxySettings>, String> {
    let request_headers = clean_rules(
        &settings.request_headers,
        FORBIDDEN_REQUEST,
        "request headers",
    )?;
    let response_headers = clean_rules(
        &settings.response_headers,
        FORBIDDEN_RESPONSE,
        "response headers",
    )?;
    let mut security_headers = settings.security_headers.clone();
    security_headers.sort();
    security_headers.dedup();
    let (lo, hi) = RESPONSE_TIMEOUT_RANGE;
    if !(lo..=hi).contains(&settings.response_timeout_secs) {
        return Err(format!("response timeout: {lo} to {hi} seconds"));
    }
    let (lo, hi) = IDLE_TIMEOUT_RANGE;
    if !(lo..=hi).contains(&settings.idle_timeout_secs) {
        return Err(format!("idle timeout: {lo} to {hi} seconds"));
    }
    if settings.max_body_mb > MAX_BODY_MB {
        return Err(format!("upload limit: at most {MAX_BODY_MB} MB"));
    }
    let mut networks = Vec::new();
    for raw in clean_list(&settings.access.networks, MAX_NETWORKS, "networks")? {
        let net = justdns_clients::parse_target(&raw)
            .ok_or_else(|| format!("networks: \"{raw}\" is not an IP address or range"))?
            .to_string();
        if !networks.contains(&net) {
            networks.push(net);
        }
    }
    let groups = clean_list(&settings.access.groups, MAX_GROUPS, "device groups")?;
    let auth = match settings.auth.mode {
        AuthMode::Off => AuthSettings::default(),
        AuthMode::Justdns => AuthSettings {
            mode: AuthMode::Justdns,
            users: clean_list(&settings.auth.users, MAX_USERS, "accounts")?,
            ..AuthSettings::default()
        },
        AuthMode::Basic => {
            let user = settings.auth.basic_user.trim().to_owned();
            if user.is_empty()
                || user.len() > MAX_BASIC_USER
                || user.contains(':')
                || user.chars().any(char::is_control)
            {
                return Err("Basic-Auth: the user name is not valid".into());
            }
            if !settings.auth.basic_password.is_empty() {
                return Err("Basic-Auth: password not stored".into());
            }
            if !settings.auth.basic_hash.starts_with("$argon2") {
                return Err("Basic-Auth needs a password".into());
            }
            AuthSettings {
                mode: AuthMode::Basic,
                basic_user: user,
                basic_hash: settings.auth.basic_hash.clone(),
                ..AuthSettings::default()
            }
        }
    };
    let out = ProxySettings {
        host_target: settings.host_target,
        verify_tls: settings.verify_tls,
        websocket: settings.websocket,
        request_headers,
        response_headers,
        security_headers,
        response_timeout_secs: settings.response_timeout_secs,
        idle_timeout_secs: settings.idle_timeout_secs,
        max_body_mb: settings.max_body_mb,
        access: AccessSettings { networks, groups },
        auth,
        backends: settings.backends.clone(),
        lb_strategy: settings.lb_strategy.clone(),
        rate_limit_per_ip: settings.rate_limit_per_ip,
        rate_limit_total: settings.rate_limit_total,
        path_routes: settings.path_routes.clone(),
        force_https: settings.force_https,
        redirect_domains: settings.redirect_domains.clone(),
        cache_enabled: settings.cache_enabled,
        cache_max_ttl_secs: settings.cache_max_ttl_secs,
        cache_max_body_kb: settings.cache_max_body_kb,
    };
    Ok((out != ProxySettings::default()).then_some(out))
}

fn rules(settings: &[HeaderSetting]) -> Vec<HeaderRule> {
    settings
        .iter()
        .map(|rule| HeaderRule {
            name: rule.name.to_ascii_lowercase(),
            value: (!rule.remove).then(|| rule.value.clone()),
        })
        .collect()
}

/// What the proxy core needs from the settings.
pub fn options(settings: Option<&ProxySettings>) -> ProxyOptions {
    let Some(settings) = settings else {
        return ProxyOptions::default();
    };
    // Presets first, own rules after them win.
    let mut response_headers: Vec<HeaderRule> = settings
        .security_headers
        .iter()
        .map(|preset| preset.rule())
        .collect();
    response_headers.extend(rules(&settings.response_headers));
    ProxyOptions {
        host_target: settings.host_target,
        verify_tls: settings.verify_tls,
        websocket: settings.websocket,
        request_headers: rules(&settings.request_headers),
        response_headers,
        response_timeout: Duration::from_secs(settings.response_timeout_secs.into()),
        idle_timeout: Duration::from_secs(settings.idle_timeout_secs.into()),
        max_body: (settings.max_body_mb > 0)
            .then(|| u64::from(settings.max_body_mb) * 1024 * 1024),
    }
}

/// Settings for the API: the Basic-Auth hash is not shown.
pub fn redact(value: &mut serde_json::Value) {
    if let Some(auth) = value
        .get_mut("proxy")
        .and_then(|proxy| proxy.get_mut("auth"))
        .and_then(serde_json::Value::as_object_mut)
    {
        let set = auth.remove("basicHash").is_some();
        auth.insert("basicPasswordSet".into(), set.into());
    }
}

/// Access list or login set (needs the gate, never served without it).
pub fn is_gated(settings: Option<&ProxySettings>) -> bool {
    settings.is_some_and(|s| !s.access.is_open() || s.auth.mode != AuthMode::Off)
}

/// Access rules of one own domain, ready to check.
#[derive(Debug)]
/// Sliding-window rate limiter per key.
struct RateWindow {
    /// (count_current, count_prev, window_start)
    buckets: Mutex<HashMap<IpAddr, (u32, u32, Instant)>>,
    limit: u32,
    window: Duration,
}

impl RateWindow {
    fn new(limit: u32) -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
            limit,
            window: Duration::from_secs(60),
        }
    }

    fn check(&self, key: IpAddr) -> bool {
        if self.limit == 0 {
            return true;
        }
        let now = Instant::now();
        let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = buckets.entry(key).or_insert((0, 0, now));
        let elapsed = now.duration_since(entry.2);
        if elapsed >= self.window * 2 {
            *entry = (1, 0, now);
            return true;
        }
        if elapsed >= self.window {
            entry.1 = entry.0;
            entry.0 = 0;
            entry.2 = now;
        }
        let weight = 1.0 - (elapsed.as_secs_f64() % self.window.as_secs_f64())
            / self.window.as_secs_f64();
        let estimate = (entry.1 as f64 * weight) + entry.0 as f64;
        if estimate >= self.limit as f64 {
            return false;
        }
        entry.0 += 1;
        // Evict old entries periodically
        if buckets.len() > 10_000 {
            let cutoff = now - self.window * 3;
            buckets.retain(|_, (_, _, start)| *start > cutoff);
        }
        true
    }
}

/// Global rate limiter (total requests across all clients).
struct GlobalRateWindow {
    count: std::sync::atomic::AtomicU32,
    prev: std::sync::atomic::AtomicU32,
    start: Mutex<Instant>,
    limit: u32,
    window: Duration,
}

impl GlobalRateWindow {
    fn new(limit: u32) -> Self {
        Self {
            count: std::sync::atomic::AtomicU32::new(0),
            prev: std::sync::atomic::AtomicU32::new(0),
            start: Mutex::new(Instant::now()),
            limit,
            window: Duration::from_secs(60),
        }
    }

    fn check(&self) -> bool {
        if self.limit == 0 {
            return true;
        }
        let now = Instant::now();
        let mut start = self.start.lock().unwrap_or_else(PoisonError::into_inner);
        let elapsed = now.duration_since(*start);
        if elapsed >= self.window {
            self.prev.store(
                self.count.load(std::sync::atomic::Ordering::Relaxed),
                std::sync::atomic::Ordering::Relaxed,
            );
            self.count.store(0, std::sync::atomic::Ordering::Relaxed);
            *start = now;
        }
        drop(start);
        let cur = self.count.load(std::sync::atomic::Ordering::Relaxed);
        if cur >= self.limit {
            return false;
        }
        self.count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        true
    }
}

pub struct Guard {
    /// Entry name (audit).
    pub name: String,
    networks: Vec<ClientMatch>,
    groups: Vec<String>,
    auth: AuthSettings,
    rate_per_ip: Option<RateWindow>,
    rate_total: Option<GlobalRateWindow>,
}

impl Guard {
    /// `None` when the domain is open, needs no login, and has no rate limit.
    pub fn new(name: &str, settings: Option<&ProxySettings>) -> Option<Self> {
        let settings = settings?;
        let has_rate_limit = settings.rate_limit_per_ip > 0 || settings.rate_limit_total > 0;
        if settings.access.is_open() && settings.auth.mode == AuthMode::Off && !has_rate_limit {
            return None;
        }
        Some(Self {
            name: name.to_owned(),
            networks: settings
                .access
                .networks
                .iter()
                .filter_map(|net| justdns_clients::parse_target(net))
                .collect(),
            groups: settings.access.groups.clone(),
            auth: settings.auth.clone(),
            rate_per_ip: (settings.rate_limit_per_ip > 0)
                .then(|| RateWindow::new(settings.rate_limit_per_ip)),
            rate_total: (settings.rate_limit_total > 0)
                .then(|| GlobalRateWindow::new(settings.rate_limit_total)),
        })
    }
}

/// Checks for proxied requests: access list, login session, Basic-Auth.
pub struct Gatekeeper {
    sessions: SessionStore,
    /// Digest of checked Basic credentials → checked at.
    basic_ok: Mutex<HashMap<[u8; 32], Instant>>,
    clients: OnceLock<ClientStore>,
    resolver: Mutex<Option<(Instant, Arc<ClientResolver>)>>,
}

impl Default for Gatekeeper {
    fn default() -> Self {
        Self {
            sessions: SessionStore::new(SESSION_TTL),
            basic_ok: Mutex::new(HashMap::new()),
            clients: OnceLock::new(),
            resolver: Mutex::new(None),
        }
    }
}

fn session_cookie(token: &str) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age={}",
        SESSION_TTL.as_secs()
    )
}

fn clear_cookie() -> String {
    format!("{SESSION_COOKIE}=; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=0")
}

/// A local path to return to after login; anything else is `/`.
fn safe_next(next: &str) -> String {
    let ok = next.starts_with('/')
        && !next.starts_with("//")
        && !next.starts_with("/\\")
        && next.len() <= MAX_NEXT
        && !next.starts_with(PROXY_OWN_PATH)
        && next.bytes().all(|b| (0x21..0x7f).contains(&b));
    if ok { next.to_owned() } else { "/".to_owned() }
}

fn encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn denied(labels: &Labels) -> PortalResponse {
    let nonce = home::nonce();
    let page = format!(
        "<!doctype html><html lang=\"{}\"><meta charset=\"utf-8\"><title>403</title><p>{}</p></html>",
        labels.lang,
        home::escape(labels.port_denied)
    );
    home::html(403, &nonce, page)
}

fn challenge(host: &str) -> PortalResponse {
    let mut answer = home::plain(401, "authentication required");
    answer.headers.push((
        "www-authenticate",
        format!("Basic realm=\"{host}\", charset=\"UTF-8\""),
    ));
    answer
}

/// User and password of a `Basic` header.
fn parse_basic(header: &str) -> Option<(String, String)> {
    use base64::Engine;
    let (scheme, data) = header.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") || data.len() > 1024 {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let (user, pass) = text.split_once(':')?;
    Some((user.to_owned(), pass.to_owned()))
}

fn digest(parts: &[&str]) -> [u8; 32] {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    for part in parts {
        ctx.update(&(part.len() as u64).to_le_bytes());
        ctx.update(part.as_bytes());
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(ctx.finish().as_ref());
    out
}

/// Count one attempt before the hash check (atomic, parallel-safe).
fn reserve(home: &HomeService, ip_key: &str, pair_key: &str) -> bool {
    if let super::Reserve::Locked { .. } = home.ip_throttle.try_reserve(ip_key) {
        return false;
    }
    if let super::Reserve::Locked { .. } = home.throttle.try_reserve(pair_key) {
        home.ip_throttle.refund(ip_key);
        return false;
    }
    true
}

fn refund(home: &HomeService, ip_key: &str, pair_key: &str) {
    home.ip_throttle.refund(ip_key);
    home.throttle.refund(pair_key);
}

/// Own pages: no window sharing with the proxied app.
fn isolated(mut answer: PortalResponse) -> PortalResponse {
    answer
        .headers
        .push(("cross-origin-opener-policy", "same-origin".to_owned()));
    answer
}

impl Gatekeeper {
    /// End every proxy login of `user` (password/MFA reset, account removed).
    pub fn end_sessions(&self, user: &str) {
        self.sessions.remove_user(user);
    }

    /// Device list for group checks (set by the binary).
    pub fn set_clients(&self, clients: ClientStore) {
        let _ = self.clients.set(clients);
    }

    fn resolver(&self) -> Option<Arc<ClientResolver>> {
        let clients = self.clients.get()?;
        let mut slot = self.resolver.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, resolver)) = slot.as_ref()
            && at.elapsed() < RESOLVER_TTL
        {
            return Some(resolver.clone());
        }
        let resolver = Arc::new(ClientResolver::new(clients.snapshot()));
        *slot = Some((Instant::now(), resolver.clone()));
        Some(resolver)
    }

    fn allowed(&self, guard: &Guard, client: IpAddr) -> bool {
        if guard.networks.is_empty() && guard.groups.is_empty() {
            return true;
        }
        if guard.networks.iter().any(|net| net.contains(client)) {
            return true;
        }
        !guard.groups.is_empty()
            && self.resolver().is_some_and(|resolver| {
                resolver
                    .resolve(client)
                    .and_then(|device| device.group.as_deref())
                    .is_some_and(|group| guard.groups.iter().any(|g| g == group))
            })
    }

    /// Signed-in account allowed by `guard`.
    fn session_user(&self, home: &HomeService, guard: &Guard, cookie: Option<&str>) -> Option<String> {
        let token = home::cookie_value(cookie, SESSION_COOKIE)?;
        let username = self.sessions.username_for(&token)?;
        home.users.role_of(&username)?;
        (guard.auth.users.is_empty() || guard.auth.users.contains(&username)).then_some(username)
    }

    /// Check a request before it is proxied to `host`.
    pub async fn gate(
        &self,
        home: &HomeService,
        host: &str,
        guard: &Guard,
        request: GateRequest,
    ) -> Gate {
        let labels = home::labels(request.accept_language.as_deref());
        if !self.allowed(guard, request.client) {
            return Gate::Answer(denied(labels));
        }
        if let Some(limiter) = &guard.rate_total {
            if !limiter.check() {
                return Gate::Answer(home::plain(429, "rate limit exceeded"));
            }
        }
        if let Some(limiter) = &guard.rate_per_ip {
            if !limiter.check(request.client) {
                return Gate::Answer(home::plain(429, "rate limit exceeded"));
            }
        }
        match guard.auth.mode {
            AuthMode::Off => Gate::Pass(Admit::default()),
            AuthMode::Justdns => {
                if self
                    .session_user(home, guard, request.cookie.as_deref())
                    .is_some()
                {
                    return Gate::Pass(Admit {
                        strip_cookie: Some(SESSION_COOKIE.to_owned()),
                        strip_authorization: false,
                    });
                }
                if matches!(request.method.as_str(), "GET" | "HEAD") {
                    let to = format!(
                        "{PROXY_OWN_PATH}login?next={}",
                        encode_query(&safe_next(&request.path))
                    );
                    Gate::Answer(home::redirect(&to, None))
                } else {
                    Gate::Answer(home::plain(403, "sign-in required"))
                }
            }
            AuthMode::Basic => self.basic(home, host, guard, &request).await,
        }
    }

    async fn basic(
        &self,
        home: &HomeService,
        host: &str,
        guard: &Guard,
        request: &GateRequest,
    ) -> Gate {
        let pass = Gate::Pass(Admit {
            strip_cookie: None,
            strip_authorization: true,
        });
        let Some(header) = request.authorization.as_deref() else {
            return Gate::Answer(challenge(host));
        };
        let key = digest(&[host, header, &guard.auth.basic_user, &guard.auth.basic_hash]);
        {
            let mut cache = self.basic_ok.lock().unwrap_or_else(PoisonError::into_inner);
            match cache.get(&key) {
                Some(at) if at.elapsed() < BASIC_CACHE_TTL => return pass,
                Some(_) => {
                    cache.remove(&key);
                }
                None => {}
            }
        }
        let Some((user, password)) = parse_basic(header) else {
            return Gate::Answer(challenge(host));
        };
        let ip_key = format!("port-ip:{}", request.client);
        let pair_key = format!("port|{host}|{}", request.client);
        let labels = home::labels(request.accept_language.as_deref());
        if !reserve(home, &ip_key, &pair_key) {
            return Gate::Answer(home::plain(429, labels.locked));
        }
        let hash = guard.auth.basic_hash.clone();
        // Hash first: timing must not reveal the user name.
        let Ok(secret_ok) =
            super::blocking(move || justdns_auth::verify_secret(&password, &hash)).await
        else {
            refund(home, &ip_key, &pair_key);
            return Gate::Answer(home::plain(503, labels.busy));
        };
        let ok = secret_ok && user == guard.auth.basic_user;
        if !ok {
            let _ = home.audit.record(
                AuditEntry::failure("system", "port.login")
                    .target(&guard.name)
                    .detail(format!("{host}: basic")),
            );
            return Gate::Answer(challenge(host));
        }
        refund(home, &ip_key, &pair_key);
        home.throttle.clear(&pair_key);
        let mut cache = self.basic_ok.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.len() >= BASIC_CACHE_MAX {
            cache.retain(|_, at| at.elapsed() < BASIC_CACHE_TTL);
            if cache.len() >= BASIC_CACHE_MAX {
                cache.clear();
            }
        }
        cache.insert(key, Instant::now());
        pass
    }

    /// `/.justport/…` on a proxied domain: login and logout.
    pub async fn serve(
        &self,
        home: &HomeService,
        guard: Option<&Guard>,
        request: PortalRequest,
    ) -> PortalResponse {
        let labels = home::labels(request.accept_language.as_deref());
        let Some(guard) = guard.filter(|g| g.auth.mode == AuthMode::Justdns && request.proxied)
        else {
            return home::plain(404, labels.not_found);
        };
        if !self.allowed(guard, request.client) {
            return denied(labels);
        }
        let own = request.path.strip_prefix(PROXY_OWN_PATH).unwrap_or("");
        let nonce = home::nonce();
        // Forms: same origin only (login CSRF).
        let foreign = request.method == "POST"
            && request
                .origin
                .as_deref()
                .is_some_and(|o| o != format!("https://{}", request.host));
        if foreign {
            return home::plain(403, labels.port_denied);
        }
        isolated(match (request.method.as_str(), own) {
            ("GET" | "HEAD", "login") => {
                let next = safe_next(&home::form_value(request.query.as_bytes(), "next"));
                if self
                    .session_user(home, guard, request.cookie.as_deref())
                    .is_some()
                {
                    return home::redirect(&next, None);
                }
                home::html(
                    200,
                    &nonce,
                    self.page(&request.host, labels, &nonce, "", &next, None),
                )
            }
            ("POST", "login") => self.login(home, guard, &request, labels, &nonce).await,
            ("GET" | "POST", "logout") => {
                if let Some(token) = home::cookie_value(request.cookie.as_deref(), SESSION_COOKIE) {
                    self.sessions.remove(&token);
                }
                home::redirect(&format!("{PROXY_OWN_PATH}login"), Some(clear_cookie()))
            }
            _ => home::plain(404, labels.not_found),
        })
    }

    fn page(
        &self,
        host: &str,
        labels: &Labels,
        nonce: &str,
        username: &str,
        next: &str,
        error: Option<&str>,
    ) -> String {
        home::login_page(
            &LoginPage {
                host,
                name: host,
                lead: labels.port_lead,
                hidden: &[("next", next)],
            },
            labels,
            nonce,
            username,
            error,
        )
    }

    async fn login(
        &self,
        home: &HomeService,
        guard: &Guard,
        request: &PortalRequest,
        labels: &'static Labels,
        nonce: &str,
    ) -> PortalResponse {
        let username = home::form_value(&request.body, "username").trim().to_owned();
        let password = home::form_value(&request.body, "password");
        let code = home::form_value(&request.body, "code").trim().to_owned();
        let next = safe_next(&home::form_value(&request.body, "next"));
        let host = request.host.as_str();
        let fail = |status: u16, message: &str| {
            home::html(
                status,
                nonce,
                self.page(host, labels, nonce, &username, &next, Some(message)),
            )
        };
        if username.is_empty()
            || username.len() > super::MAX_USERNAME_BYTES
            || password.len() > super::MAX_PASSWORD_BYTES
            || code.len() > 64
        {
            return fail(400, labels.bad_login);
        }
        let ip_key = format!("port-ip:{}", request.client);
        let pair_key = format!("port|{username}|{}", request.client);
        if !reserve(home, &ip_key, &pair_key) {
            return fail(429, labels.locked);
        }
        let users = home.users.clone();
        let (name, pw) = (username.clone(), password);
        let verified = match super::blocking(move || users.verify(&name, &pw)).await {
            Ok(verified) => verified,
            Err(_) => {
                refund(home, &ip_key, &pair_key);
                return fail(503, labels.busy);
            }
        };
        // Attempt already counted by reserve().
        let note = |user: &str, why: &str| {
            let _ = home.audit.record(
                AuditEntry::failure("system", "port.login")
                    .target(&guard.name)
                    .detail(format!("{host}: {user}: {why}")),
            );
        };
        let Some(account) = verified else {
            note(&username, "password");
            return fail(401, labels.bad_login);
        };
        let role = home.users.role_of(&account);
        if home.users.mfa_enabled(&account) {
            if code.is_empty() {
                refund(home, &ip_key, &pair_key);
                return fail(401, labels.need_code);
            }
            let users = home.users.clone();
            let (name, c) = (account.clone(), code);
            let ok = super::blocking(move || {
                users.verify_totp(&name, &c) || users.consume_recovery(&name, &c)
            })
            .await
            .unwrap_or(false);
            if !ok {
                note(&account, "mfa");
                return fail(401, labels.bad_code);
            }
        } else if role != Some(Role::Portal)
            && (home.config.get().require_mfa || home.users.mfa_required_flag(&account))
        {
            refund(home, &ip_key, &pair_key);
            return fail(403, labels.enroll_first);
        }
        if !(guard.auth.users.is_empty() || guard.auth.users.contains(&account)) {
            let _ = home.audit.record(
                AuditEntry::failure(&account, "port.login")
                    .target(&guard.name)
                    .detail(format!("{host}: not allowed")),
            );
            refund(home, &ip_key, &pair_key);
            return fail(403, labels.port_no_access);
        }
        refund(home, &ip_key, &pair_key);
        home.throttle.clear(&pair_key);
        let token = self.sessions.create(&account);
        let _ = home.audit.record(
            AuditEntry::success(&account, "port.login")
                .target(&guard.name)
                .detail(host),
        );
        home::redirect(&next, Some(session_cookie(&token)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(name: &str, value: &str) -> HeaderSetting {
        HeaderSetting {
            name: name.into(),
            value: value.into(),
            remove: false,
        }
    }

    #[test]
    fn defaults_normalise_to_none() {
        assert_eq!(normalise(&ProxySettings::default()), Ok(None));
        let json: ProxySettings = serde_json::from_str("{}").unwrap();
        assert_eq!(json, ProxySettings::default());
    }

    #[test]
    fn header_rules_are_checked() {
        let mut settings = ProxySettings {
            request_headers: vec![rule(" X-Test ", " a b ")],
            ..ProxySettings::default()
        };
        let out = normalise(&settings).unwrap().unwrap();
        assert_eq!(out.request_headers[0].name, "X-Test");
        assert_eq!(out.request_headers[0].value, "a b");
        for bad in ["Host", "content-length", "bad name", "", "Transfer-Encoding"] {
            settings.request_headers = vec![rule(bad, "x")];
            assert!(normalise(&settings).is_err(), "{bad}");
        }
        settings.request_headers = vec![rule("X-A", "line\r\nbreak")];
        assert!(normalise(&settings).is_err());
        settings.request_headers = vec![HeaderSetting {
            name: "X-Drop".into(),
            value: "ignored".into(),
            remove: true,
        }];
        let out = normalise(&settings).unwrap().unwrap();
        assert_eq!(out.request_headers[0].value, "");
        let options = options(Some(&out));
        assert_eq!(options.request_headers[0].value, None);
        assert_eq!(options.request_headers[0].name, "x-drop");
    }

    #[test]
    fn limits_and_networks() {
        let mut settings = ProxySettings {
            response_timeout_secs: 1,
            ..ProxySettings::default()
        };
        assert!(normalise(&settings).is_err());
        settings.response_timeout_secs = 30;
        settings.max_body_mb = 10;
        settings.access.networks = vec!["192.168.20.7/24".into(), "fd00::1".into()];
        let out = normalise(&settings).unwrap().unwrap();
        assert_eq!(out.access.networks, ["192.168.20.0/24", "fd00::1"]);
        let options = options(Some(&out));
        assert_eq!(options.max_body, Some(10 * 1024 * 1024));
        assert_eq!(options.response_timeout, Duration::from_secs(30));
        settings.access.networks = vec!["nas.lan".into()];
        assert!(normalise(&settings).is_err());
    }

    #[test]
    fn basic_auth_needs_a_hash() {
        let mut settings = ProxySettings::default();
        settings.auth.mode = AuthMode::Basic;
        settings.auth.basic_user = "gast".into();
        assert!(normalise(&settings).is_err());
        settings.auth.basic_password = "pw".into();
        assert!(normalise(&settings).is_err());
        settings.auth.basic_password.clear();
        settings.auth.basic_hash = justdns_auth::hash_secret("pw").unwrap();
        let out = normalise(&settings).unwrap().unwrap();
        assert_eq!(out.auth.basic_user, "gast");
        let mut value = serde_json::json!({ "proxy": serde_json::to_value(&out).unwrap() });
        assert!(value["proxy"]["auth"]["basicHash"].is_string());
        redact(&mut value);
        assert!(value["proxy"]["auth"].get("basicHash").is_none());
        assert_eq!(value["proxy"]["auth"]["basicPasswordSet"], true);
    }

    #[test]
    fn presets_come_before_own_rules() {
        let settings = ProxySettings {
            security_headers: vec![SecurityHeader::Frame, SecurityHeader::Hsts],
            response_headers: vec![rule("X-Frame-Options", "DENY")],
            ..ProxySettings::default()
        };
        let out = normalise(&settings).unwrap().unwrap();
        let options = options(Some(&out));
        let names: Vec<_> = options.response_headers.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            ["strict-transport-security", "x-frame-options", "x-frame-options"]
        );
    }

    #[test]
    fn next_stays_local() {
        assert_eq!(safe_next("/a?b=1"), "/a?b=1");
        for bad in ["//evil.com", "https://evil.com", "/\\evil", "", "/.justport/login", "/a b"] {
            assert_eq!(safe_next(bad), "/", "{bad}");
        }
        assert_eq!(encode_query("/a?b=1&c"), "/a%3Fb%3D1%26c");
    }

    #[test]
    fn basic_header_parses() {
        use base64::Engine;
        let header = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode("gast:pw:x")
        );
        assert_eq!(parse_basic(&header), Some(("gast".into(), "pw:x".into())));
        assert_eq!(parse_basic("Bearer abc"), None);
    }

    #[test]
    fn access_list_matches_networks() {
        let settings = ProxySettings {
            access: AccessSettings {
                networks: vec!["192.168.20.0/24".into()],
                groups: Vec::new(),
            },
            ..ProxySettings::default()
        };
        let guard = Guard::new("kino", Some(&settings)).unwrap();
        let keeper = Gatekeeper::default();
        assert!(keeper.allowed(&guard, "192.168.20.9".parse().unwrap()));
        assert!(!keeper.allowed(&guard, "10.0.0.1".parse().unwrap()));
        assert!(Guard::new("kino", Some(&ProxySettings::default())).is_none());
    }
}
