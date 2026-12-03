// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! JustHome: homelab start pages ("portals") served by this node.
//!
//! Each portal answers on its own hostname. The name resolves to this node via
//! a managed rewrite (see [`Rewriter::set_managed`]), and the block-page web
//! server hands every request for a claimed host to [`HomeService`] before the
//! block page sees it. Portals live in [`Settings::home`], so they sync across
//! an HA cluster with the settings. Beta builds only.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use justdns_audit::{AuditEntry, AuditStore};
use justdns_auth::{Role, SessionStore, UserStore};
use justdns_config::{
    ConfigStore, HomeAccess, HomeEntry, HomeIcon, HomePortal, HomeSection, Settings,
};
use justdns_dns::blockpage::{PortalHandler, PortalRequest, PortalResponse};
use justdns_rewrite::Rewriter;
use serde::{Deserialize, Serialize};
use tracing::{debug, info};

use super::{AppState, Identity, LoginThrottle, blocking, record};

pub const MAX_PORTALS: usize = 20;
pub const MAX_SECTIONS: usize = 20;
pub const MAX_ENTRIES: usize = 200;
const MAX_TITLE: usize = 80;
const MAX_DESCRIPTION: usize = 160;
const MAX_URL: usize = 2048;
const MAX_USERS: usize = 100;
const MAX_BRAND_PATH: usize = 4096;
/// Decoded image size cap, per icon.
const MAX_IMAGE_BYTES: usize = 48 * 1024;
/// All image icons of all portals together (settings stay small).
const MAX_IMAGE_TOTAL: usize = 1024 * 1024;
const MAX_ID: usize = 40;

const SESSION_COOKIE: &str = "justhome_session";
const SESSION_TTL: Duration = Duration::from_secs(12 * 60 * 60);
const CHECK_INTERVAL: Duration = Duration::from_secs(60);
const CHECK_TIMEOUT: Duration = Duration::from_secs(3);
const CHECK_PARALLEL: usize = 16;

const COLORS: [&str; 6] = ["green", "blue", "violet", "amber", "rose", "slate"];
const ICON_KINDS: [&str; 5] = ["symbol", "brand", "emoji", "letter", "image"];
const IMAGE_PREFIXES: [&str; 3] = [
    "data:image/png;base64,",
    "data:image/jpeg;base64,",
    "data:image/webp;base64,",
];

/// Built-in symbols: id, German label, inner SVG for a 24x24 stroke icon.
pub const SYMBOLS: &[(&str, &str, &str)] = &[
    (
        "globe",
        "Web",
        r#"<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.5 2.6 3.7 5.4 3.7 8.5s-1.2 5.9-3.7 8.5c-2.5-2.6-3.7-5.4-3.7-8.5S9.5 6.1 12 3.5z"/>"#,
    ),
    (
        "home",
        "Haus",
        r#"<path d="M4 11.5 12 5l8 6.5V20H4z"/><path d="M10 20v-5h4v5"/>"#,
    ),
    (
        "cloud",
        "Cloud",
        r#"<path d="M7 18h10a4 4 0 0 0 .6-7.96A6 6 0 0 0 6.1 9.2 4.5 4.5 0 0 0 7 18z"/>"#,
    ),
    (
        "server",
        "Server",
        r#"<rect x="4" y="4" width="16" height="7" rx="1.5"/><rect x="4" y="13" width="16" height="7" rx="1.5"/><path d="M8 7.5h.01M8 16.5h.01"/>"#,
    ),
    (
        "router",
        "Router",
        r#"<rect x="3" y="13" width="18" height="7" rx="1.5"/><path d="M7 16.5h.01M11 16.5h.01M8 13l-2-6M16 13l2-6M9 6.5a4 4 0 0 1 6 0"/>"#,
    ),
    (
        "shield",
        "Schutz",
        r#"<path d="M12 3l7 3v5.5c0 4.4-3 7.8-7 9.5-4-1.7-7-5.1-7-9.5V6z"/><path d="m9 12 2 2 4-4"/>"#,
    ),
    (
        "lock",
        "Schloss",
        r#"<rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>"#,
    ),
    (
        "key",
        "Schlüssel",
        r#"<circle cx="8" cy="15" r="4"/><path d="m11 12 8-8M16 7l2 2M14 9l2 2"/>"#,
    ),
    (
        "cert",
        "Zertifikat",
        r#"<rect x="4" y="4" width="16" height="12" rx="2"/><circle cx="12" cy="10" r="2.5"/><path d="m10.5 12.5-1 7.5 2.5-1.5 2.5 1.5-1-7.5"/>"#,
    ),
    (
        "film",
        "Filme",
        r#"<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M3 9h18M3 15h18M8 5v4M16 5v4M8 15v4M16 15v4"/>"#,
    ),
    (
        "tv",
        "TV",
        r#"<rect x="3" y="5" width="18" height="12" rx="2"/><path d="M8 21h8M12 17v4"/>"#,
    ),
    (
        "music",
        "Musik",
        r#"<path d="M9 18V6l10-2v12"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="16.5" cy="16" r="2.5"/>"#,
    ),
    (
        "image",
        "Fotos",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="9" cy="9.5" r="1.8"/><path d="m4 18 5-5 4 4 3-3 4 4"/>"#,
    ),
    (
        "camera",
        "Kamera",
        r#"<path d="M4 8h3l2-2.5h6L17 8h3v11H4z"/><circle cx="12" cy="13" r="3.5"/>"#,
    ),
    (
        "book",
        "Buch",
        r#"<path d="M5 4h9a4 4 0 0 1 4 4v12H9a4 4 0 0 1-4-4z"/><path d="M5 16a4 4 0 0 1 4-4h9"/>"#,
    ),
    (
        "folder",
        "Ordner",
        r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#,
    ),
    (
        "mail",
        "Mail",
        r#"<rect x="3" y="5" width="18" height="14" rx="2"/><path d="m4 7 8 6 8-6"/>"#,
    ),
    (
        "printer",
        "Drucker",
        r#"<path d="M7 9V4h10v5"/><rect x="4" y="9" width="16" height="7" rx="1.5"/><path d="M7 14h10v6H7z"/>"#,
    ),
    (
        "chart",
        "Statistik",
        r#"<path d="M4 20V4M4 20h16"/><path d="m7 15 4-4 3 3 5-6"/>"#,
    ),
    (
        "cpu",
        "Hardware",
        r#"<rect x="6" y="6" width="12" height="12" rx="2"/><rect x="9.5" y="9.5" width="5" height="5"/><path d="M9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3"/>"#,
    ),
    (
        "game",
        "Spiele",
        r#"<path d="M7 9h10a4 4 0 0 1 4 4.5l-.6 3a2 2 0 0 1-3.4 1L15 15.5H9l-2 2a2 2 0 0 1-3.4-1l-.6-3A4 4 0 0 1 7 9z"/><path d="M8 11.5v3M6.5 13h3M15.5 12h.01M17.5 14h.01"/>"#,
    ),
    (
        "user",
        "Person",
        r#"<circle cx="12" cy="8.5" r="3.5"/><path d="M5 20a7 7 0 0 1 14 0"/>"#,
    ),
    (
        "users",
        "Gruppe",
        r#"<circle cx="9" cy="9" r="3.2"/><path d="M3 19.5a6 6 0 0 1 12 0"/><path d="M15.5 6a3 3 0 0 1 0 6M17.5 14.5a6 6 0 0 1 3.5 5"/>"#,
    ),
    (
        "eye",
        "Überwachung",
        r#"<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="3"/>"#,
    ),
    (
        "link",
        "Link",
        r#"<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1"/><path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"/>"#,
    ),
    (
        "layout",
        "Dashboard",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 9h18M9 9v11"/>"#,
    ),
    (
        "sun",
        "Wetter",
        r#"<circle cx="12" cy="12" r="4"/><path d="M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4"/>"#,
    ),
    (
        "search",
        "Suche",
        r#"<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4 4"/>"#,
    ),
];

fn symbol(name: &str) -> &'static str {
    SYMBOLS
        .iter()
        .find(|(id, _, _)| *id == name)
        .map_or(SYMBOLS[0].2, |(_, _, svg)| svg)
}

/// Whether this build shows beta-only features: release candidates
/// (`vX.Y.Z-rcN`) and local/dev builds. Stable tags never do.
pub fn beta_features(version: &str) -> bool {
    let version = version.trim();
    version.is_empty() || version == "dev" || version.contains("-rc")
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

fn clip_chars(value: &str) -> usize {
    value.chars().count()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn new_id(prefix: &str, taken: &HashSet<String>) -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let rng = SystemRandom::new();
    loop {
        let mut bytes = [0u8; 6];
        if rng.fill(&mut bytes).is_err() {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            bytes.copy_from_slice(&nanos.to_le_bytes()[..6]);
        }
        let id = format!(
            "{prefix}-{}",
            bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
        );
        if !taken.contains(&id) {
            return id;
        }
    }
}

/// Keep a valid, unused id or mint a new one.
fn claim_id(id: &str, prefix: &str, taken: &mut HashSet<String>) -> String {
    let id = if valid_id(id) && !taken.contains(id) {
        id.to_owned()
    } else {
        new_id(prefix, taken)
    };
    taken.insert(id.clone());
    id
}

/// Prefixes `http://` when the URL has no scheme.
fn with_scheme(url: &str) -> String {
    // `name:port` is a host, `word:rest` another scheme (left to fail).
    let other_scheme = url.split_once(':').is_some_and(|(head, rest)| {
        !head.contains('/') && !rest.starts_with(|c: char| c.is_ascii_digit())
    });
    if url.is_empty() || other_scheme {
        url.to_owned()
    } else {
        format!("http://{url}")
    }
}

/// Lowercase DNS label from a portal name.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        let mapped = match c {
            'ä' => "ae",
            'ö' => "oe",
            'ü' => "ue",
            'ß' => "ss",
            c if c.is_ascii_alphanumeric() => {
                out.push(c);
                continue;
            }
            _ => "-",
        };
        if mapped == "-" {
            if !out.is_empty() && !out.ends_with('-') {
                out.push('-');
            }
        } else {
            out.push_str(mapped);
        }
    }
    out.truncate(40);
    let out = out.trim_matches('-').to_owned();
    if out.is_empty() {
        "portal".to_owned()
    } else {
        out
    }
}

/// Free address for a new portal: `home.lan`, then `<name>.home.lan`.
pub fn auto_host(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(AUTO_DOMAIN) {
        return AUTO_DOMAIN.to_owned();
    }
    let base = slug(name);
    let mut candidate = format!("{base}.{AUTO_DOMAIN}");
    let mut n = 2;
    while taken(&candidate) {
        candidate = format!("{base}-{n}.{AUTO_DOMAIN}");
        n += 1;
    }
    candidate
}

const AUTO_DOMAIN: &str = "home.lan";

/// Whether `url` is an absolute http(s) URL without whitespace or controls.
fn valid_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"));
    let Some(rest) = rest else {
        return false;
    };
    !rest.is_empty()
        && !rest.starts_with('/')
        && url.len() <= MAX_URL
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn valid_base64(data: &str) -> Option<usize> {
    if data.is_empty() || data.len() % 4 != 0 {
        return None;
    }
    let ok = data
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=');
    ok.then(|| data.len() / 4 * 3)
}

/// Decoded size of an image icon, `None` if it is not an accepted image.
fn image_size(value: &str) -> Option<usize> {
    let data = IMAGE_PREFIXES
        .iter()
        .find_map(|prefix| value.strip_prefix(prefix))?;
    valid_base64(data)
}

fn valid_brand_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_BRAND_PATH
        && path.bytes().all(|b| {
            b.is_ascii_digit() || b" .,-+eE".contains(&b) || b"MmLlHhVvCcSsQqTtAaZz".contains(&b)
        })
}

fn normalize_icon(icon: &HomeIcon) -> Result<HomeIcon, String> {
    let kind = icon.kind.trim().to_ascii_lowercase();
    if !ICON_KINDS.contains(&kind.as_str()) {
        return Err(format!("unknown icon kind: {}", icon.kind));
    }
    let color = if COLORS.contains(&icon.color.as_str()) {
        icon.color.clone()
    } else {
        "slate".to_owned()
    };
    let mut out = HomeIcon {
        kind: kind.clone(),
        name: String::new(),
        value: String::new(),
        color,
    };
    match kind.as_str() {
        "symbol" => {
            out.name = if SYMBOLS.iter().any(|(id, _, _)| *id == icon.name) {
                icon.name.clone()
            } else {
                "globe".to_owned()
            };
        }
        "brand" => {
            if !valid_brand_path(icon.value.trim()) {
                return Err("invalid brand icon".to_owned());
            }
            out.name = icon.name.chars().take(64).collect();
            out.value = icon.value.trim().to_owned();
        }
        "emoji" => {
            let value = icon.value.trim();
            if value.is_empty() || value.len() > 16 {
                return Err("an emoji icon needs one emoji".to_owned());
            }
            out.value = value.to_owned();
        }
        "letter" => {
            let value = icon.value.trim();
            let count = clip_chars(value);
            if count == 0 || count > 2 {
                return Err("a letter icon needs 1 or 2 characters".to_owned());
            }
            out.value = value.to_owned();
        }
        _ => {
            let size = image_size(&icon.value).ok_or("invalid image icon")?;
            if size > MAX_IMAGE_BYTES {
                return Err(format!(
                    "image icon too large (max {} KB)",
                    MAX_IMAGE_BYTES / 1024
                ));
            }
            out.value = icon.value.clone();
        }
    }
    Ok(out)
}

fn normalize_host(host: &str) -> Result<String, String> {
    let host = justdns_rewrite::normalise(host);
    if !justdns_rewrite::valid_host(&host) {
        return Err(format!("invalid host name: {host}"));
    }
    if host.parse::<IpAddr>().is_ok() || host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err("the host must be a name, not an IP address".to_owned());
    }
    Ok(host)
}

/// Validate and clean one portal. `others` are the remaining portals (for the
/// unique host check and id collisions).
pub fn normalize_portal(portal: &HomePortal, others: &[HomePortal]) -> Result<HomePortal, String> {
    let name = portal.name.trim();
    if name.is_empty() || clip_chars(name) > MAX_TITLE {
        return Err(format!("the name needs 1 to {MAX_TITLE} characters"));
    }
    let host = normalize_host(&portal.host)?;
    if others.iter().any(|other| other.host == host) {
        return Err(format!("another portal already uses {host}"));
    }
    let mut users: Vec<String> = Vec::new();
    for user in &portal.users {
        let user = user.trim();
        if user.is_empty() || user.len() > 64 {
            continue;
        }
        if !users.iter().any(|known| known == user) {
            users.push(user.to_owned());
        }
    }
    if users.len() > MAX_USERS {
        return Err(format!("at most {MAX_USERS} users"));
    }
    if portal.sections.len() > MAX_SECTIONS {
        return Err(format!("at most {MAX_SECTIONS} sections"));
    }
    let total: usize = portal.sections.iter().map(|s| s.entries.len()).sum();
    if total > MAX_ENTRIES {
        return Err(format!("at most {MAX_ENTRIES} entries per portal"));
    }

    let mut taken: HashSet<String> = others
        .iter()
        .flat_map(|other| {
            std::iter::once(other.id.clone()).chain(other.sections.iter().flat_map(|s| {
                std::iter::once(s.id.clone()).chain(s.entries.iter().map(|e| e.id.clone()))
            }))
        })
        .collect();
    let id = claim_id(&portal.id, "portal", &mut taken);
    let mut sections = Vec::with_capacity(portal.sections.len());
    for section in &portal.sections {
        let title = section.title.trim();
        if clip_chars(title) > MAX_TITLE {
            return Err(format!(
                "section titles have at most {MAX_TITLE} characters"
            ));
        }
        let mut entries = Vec::with_capacity(section.entries.len());
        for entry in &section.entries {
            let title = entry.title.trim();
            if title.is_empty() || clip_chars(title) > MAX_TITLE {
                return Err(format!("entry titles need 1 to {MAX_TITLE} characters"));
            }
            let url = with_scheme(entry.url.trim());
            let url = url.as_str();
            if !valid_url(url) {
                return Err(format!(
                    "{title}: the URL must start with http:// or https://"
                ));
            }
            let description = entry.description.trim();
            if clip_chars(description) > MAX_DESCRIPTION {
                return Err(format!(
                    "{title}: the description has at most {MAX_DESCRIPTION} characters"
                ));
            }
            let icon = normalize_icon(&entry.icon).map_err(|e| format!("{title}: {e}"))?;
            entries.push(HomeEntry {
                id: claim_id(&entry.id, "entry", &mut taken),
                title: title.to_owned(),
                url: url.to_owned(),
                description: description.to_owned(),
                icon,
                check: entry.check,
            });
        }
        sections.push(HomeSection {
            id: claim_id(&section.id, "section", &mut taken),
            title: title.to_owned(),
            entries,
        });
    }
    Ok(HomePortal {
        id,
        name: name.to_owned(),
        host,
        access: portal.access,
        users,
        sections,
    })
}

fn image_total(portals: &[HomePortal]) -> usize {
    portals
        .iter()
        .flat_map(|p| p.sections.iter())
        .flat_map(|s| s.entries.iter())
        .filter(|e| e.icon.kind == "image")
        .map(|e| e.icon.value.len())
        .sum()
}

// ---------------------------------------------------------------------------
// Service
// ---------------------------------------------------------------------------

/// Reachability of one entry target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckState {
    Up,
    Down,
    Unknown,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryStatus {
    pub state: CheckState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<u64>,
}

#[derive(Default)]
struct Table {
    active: bool,
    timezone: String,
    by_host: HashMap<String, Arc<HomePortal>>,
}

/// Serves the portals and runs the reachability checks.
pub struct HomeService {
    beta: bool,
    config: ConfigStore,
    users: UserStore,
    audit: AuditStore,
    rewriter: Arc<Rewriter>,
    sessions: SessionStore,
    throttle: LoginThrottle,
    ip_throttle: LoginThrottle,
    table: RwLock<Arc<Table>>,
    status: Mutex<HashMap<String, EntryStatus>>,
    /// Runs the checks at once after a change instead of waiting a full round.
    wake: tokio::sync::Notify,
    /// The shared HTTP listener (port 80, also the block page) is up.
    web_up: std::sync::atomic::AtomicBool,
    /// This node's LAN address, found without any input (see [`detect_lan_ipv4`]).
    detected: RwLock<Option<std::net::Ipv4Addr>>,
}

impl HomeService {
    pub fn new(
        beta: bool,
        config: ConfigStore,
        users: UserStore,
        audit: AuditStore,
        rewriter: Arc<Rewriter>,
    ) -> Arc<Self> {
        let this = Arc::new(Self {
            beta,
            config,
            users,
            audit,
            rewriter,
            sessions: SessionStore::new(SESSION_TTL),
            throttle: LoginThrottle::new(),
            ip_throttle: LoginThrottle::with_limit(super::MAX_IP_LOGIN_ATTEMPTS),
            table: RwLock::new(Arc::new(Table::default())),
            status: Mutex::new(HashMap::new()),
            wake: tokio::sync::Notify::new(),
            web_up: std::sync::atomic::AtomicBool::new(false),
            detected: RwLock::new(detect_lan_ipv4()),
        });
        let settings = this.config.get();
        this.refresh(&settings);
        this
    }

    /// Whether this build offers JustHome at all.
    pub fn available(&self) -> bool {
        self.beta
    }

    /// Whether portals are being served right now.
    pub fn active(&self) -> bool {
        self.table().active
    }

    fn table(&self) -> Arc<Table> {
        self.table
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Rebuild the host table and the managed names from `settings`. Returns
    /// whether portals are served (the web listeners must then run).
    pub fn refresh(&self, settings: &Settings) -> bool {
        let active =
            self.beta && settings.modules.just_home.enabled && !settings.home.portals.is_empty();
        let by_host: HashMap<String, Arc<HomePortal>> = if active {
            settings
                .home
                .portals
                .iter()
                .map(|portal| (portal.host.clone(), Arc::new(portal.clone())))
                .collect()
        } else {
            HashMap::new()
        };
        let ips = self.effective_ips(settings);
        self.rewriter.set_managed(
            by_host
                .keys()
                .map(|host| (host.clone(), ips.clone()))
                .collect::<Vec<_>>(),
        );
        let live: HashSet<&str> = by_host
            .values()
            .flat_map(|p| p.sections.iter())
            .flat_map(|s| s.entries.iter())
            .map(|e| e.id.as_str())
            .collect();
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|id, _| live.contains(id.as_str()));
        *self.table.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(Table {
            active,
            timezone: settings.timezone.clone(),
            by_host,
        });
        if active {
            self.wake.notify_one();
        }
        active
    }

    /// The addresses portal names resolve to: the configured server address,
    /// else the detected one.
    fn effective_ips(&self, settings: &Settings) -> Vec<IpAddr> {
        let configured = server_ips(settings);
        if !configured.is_empty() {
            return configured;
        }
        self.detected
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .map(|v4| vec![IpAddr::V4(v4)])
            .unwrap_or_default()
    }

    fn effective_ipv4(&self, settings: &Settings) -> String {
        self.effective_ips(settings)
            .into_iter()
            .find(IpAddr::is_ipv4)
            .map(|ip| ip.to_string())
            .unwrap_or_default()
    }

    pub fn statuses(&self) -> HashMap<String, EntryStatus> {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Start the background reachability loop. Idle while no portal is served.
    pub fn spawn_checks(self: &Arc<Self>) {
        let this = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if this.active() {
                    this.run_checks().await;
                }
                tokio::select! {
                    () = tokio::time::sleep(CHECK_INTERVAL) => {}
                    () = this.wake.notified() => {}
                }
            }
        });
    }

    async fn run_checks(&self) {
        let table = self.table();
        let targets: Vec<(String, String, u16)> = table
            .by_host
            .values()
            .flat_map(|p| p.sections.iter())
            .flat_map(|s| s.entries.iter())
            .filter(|e| e.check)
            .filter_map(|e| url_target(&e.url).map(|(host, port)| (e.id.clone(), host, port)))
            .collect();
        let gate = Arc::new(tokio::sync::Semaphore::new(CHECK_PARALLEL));
        let mut tasks = tokio::task::JoinSet::new();
        for (id, host, port) in targets {
            let gate = gate.clone();
            // Own rewrites first: the container resolver may only know public IPs.
            let own = self.rewriter.lookup(&host).unwrap_or_default();
            tasks.spawn(async move {
                let _permit = gate.acquire_owned().await;
                (id, probe(&host, &own, port).await)
            });
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        while let Some(result) = tasks.join_next().await {
            let Ok((id, latency)) = result else {
                continue;
            };
            let status = EntryStatus {
                state: if latency.is_some() {
                    CheckState::Up
                } else {
                    CheckState::Down
                },
                latency_ms: latency,
                checked_at: Some(now),
            };
            self.status
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(id, status);
        }
    }
}

fn server_ips(settings: &Settings) -> Vec<IpAddr> {
    [
        &settings.block_page.server_ipv4,
        &settings.block_page.server_ipv6,
    ]
    .iter()
    .filter_map(|value| value.trim().parse::<IpAddr>().ok())
    .collect()
}

/// A LAN address worth pointing portal names at: private IPv4, not loopback,
/// not link-local.
fn usable_lan(ip: std::net::Ipv4Addr) -> bool {
    ip.is_private() && !ip.is_loopback() && !ip.is_link_local()
}

/// The address of the interface that routes outward. No packet is sent. Inside
/// Docker a bridge address (172.16.0.0/12) is not reachable from the LAN and is
/// skipped.
fn detect_lan_ipv4() -> Option<std::net::Ipv4Addr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:53").ok()?;
    let IpAddr::V4(ip) = socket.local_addr().ok()?.ip() else {
        return None;
    };
    let docker_bridge = ip.octets()[0] == 172 && (16..=31).contains(&ip.octets()[1]);
    let in_docker = std::path::Path::new("/.dockerenv").exists();
    (usable_lan(ip) && !(in_docker && docker_bridge)).then_some(ip)
}

/// The address the dashboard was opened with, when it names this node: an IPv4
/// literal, or a name with a rewrite on an IPv4.
fn address_from_host(host: &str, rewriter: &Rewriter) -> Option<std::net::Ipv4Addr> {
    let host = host.trim();
    let bare = if host.starts_with('[') {
        return None;
    } else {
        host.rsplit_once(':').map_or(host, |(name, _)| name)
    };
    let ip = match bare.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => Some(ip),
        Err(_) => rewriter.lookup(bare).and_then(|ips| {
            ips.into_iter().find_map(|ip| match ip {
                IpAddr::V4(v4) => Some(v4),
                IpAddr::V6(_) => None,
            })
        }),
    };
    ip.filter(|ip| usable_lan(*ip))
}

/// Host and port a URL points at (default 80/443).
fn url_target(url: &str) -> Option<(String, u16)> {
    let lower = url.to_ascii_lowercase();
    let (rest, default) = if let Some(rest) = lower.strip_prefix("https://") {
        (rest, 443)
    } else {
        (lower.strip_prefix("http://")?, 80)
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = rest[..end]
        .rsplit_once('@')
        .map_or(&rest[..end], |(_, h)| h);
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let (host, after) = inner.split_once(']')?;
        let port = after.strip_prefix(':').map(str::parse).transpose().ok()?;
        (host.to_owned(), port)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        (host.to_owned(), Some(port.parse().ok()?))
    } else {
        (authority.to_owned(), None)
    };
    if host.is_empty() {
        return None;
    }
    Some((host, port.unwrap_or(default)))
}

/// TCP connect time in ms, `None` when unreachable.
async fn probe(host: &str, own: &[IpAddr], port: u16) -> Option<u64> {
    let started = Instant::now();
    let result = if own.is_empty() {
        tokio::time::timeout(CHECK_TIMEOUT, tokio::net::TcpStream::connect((host, port))).await
    } else {
        let addrs: Vec<std::net::SocketAddr> = own
            .iter()
            .map(|ip| std::net::SocketAddr::new(*ip, port))
            .collect();
        tokio::time::timeout(CHECK_TIMEOUT, tokio::net::TcpStream::connect(&addrs[..])).await
    };
    match result {
        Ok(Ok(_)) => Some(started.elapsed().as_millis() as u64),
        Ok(Err(error)) => {
            debug!(%host, port, %error, "JustHome check failed");
            None
        }
        Err(_) => None,
    }
}

// ---------------------------------------------------------------------------
// Portal pages
// ---------------------------------------------------------------------------

struct Labels {
    lang: &'static str,
    morning: &'static str,
    day: &'static str,
    evening: &'static str,
    night: &'static str,
    subtitle: &'static str,
    reachable: &'static str,
    search: &'static str,
    public: &'static str,
    private: &'static str,
    logout: &'static str,
    login_title: &'static str,
    username: &'static str,
    password: &'static str,
    code: &'static str,
    code_hint: &'static str,
    sign_in: &'static str,
    bad_login: &'static str,
    need_code: &'static str,
    bad_code: &'static str,
    locked: &'static str,
    no_access: &'static str,
    enroll_first: &'static str,
    busy: &'static str,
    empty: &'static str,
    not_found: &'static str,
    up: &'static str,
    down: &'static str,
}

const DE: Labels = Labels {
    lang: "de",
    morning: "Guten Morgen",
    day: "Guten Tag",
    evening: "Guten Abend",
    night: "Gute Nacht",
    subtitle: "Alle Dienste im Heimnetz an einem Ort.",
    reachable: "erreichbar",
    search: "Dienst suchen",
    public: "Öffentlich im Heimnetz",
    private: "Angemeldet als",
    logout: "Abmelden",
    login_title: "Anmelden",
    username: "Benutzername",
    password: "Passwort",
    code: "Code",
    code_hint: "Nur wenn die Zwei-Faktor-Anmeldung aktiv ist",
    sign_in: "Anmelden",
    bad_login: "Benutzername oder Passwort stimmt nicht.",
    need_code: "Bitte gib zusätzlich den Code aus deiner Authenticator-App ein.",
    bad_code: "Der Code stimmt nicht.",
    locked: "Zu viele Versuche. Bitte warte ein paar Minuten.",
    no_access: "Dieses Konto hat keinen Zugriff auf dieses Portal.",
    enroll_first: "Richte zuerst im JustDNS-Dashboard die Zwei-Faktor-Anmeldung ein.",
    busy: "Gerade ausgelastet, bitte gleich nochmal versuchen.",
    empty: "Hier ist noch nichts. Einträge kommen im JustDNS-Dashboard unter JustHome dazu.",
    not_found: "Diese Seite gibt es nicht.",
    up: "erreichbar",
    down: "nicht erreichbar",
};

const EN: Labels = Labels {
    lang: "en",
    morning: "Good morning",
    day: "Hello",
    evening: "Good evening",
    night: "Good night",
    subtitle: "Every service in your network in one place.",
    reachable: "reachable",
    search: "Search services",
    public: "Open to the home network",
    private: "Signed in as",
    logout: "Sign out",
    login_title: "Sign in",
    username: "Username",
    password: "Password",
    code: "Code",
    code_hint: "Only if two-factor sign-in is on",
    sign_in: "Sign in",
    bad_login: "Wrong username or password.",
    need_code: "Please also enter the code from your authenticator app.",
    bad_code: "The code is wrong.",
    locked: "Too many attempts. Please wait a few minutes.",
    no_access: "This account has no access to this portal.",
    enroll_first: "Set up two-factor sign-in in the JustDNS dashboard first.",
    busy: "Busy right now, please try again shortly.",
    empty: "Nothing here yet. Entries are added in the JustDNS dashboard under JustHome.",
    not_found: "This page does not exist.",
    up: "reachable",
    down: "not reachable",
};

fn labels(accept_language: Option<&str>) -> &'static Labels {
    let first = accept_language
        .and_then(|value| value.split(',').next())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if first.starts_with("en") { &EN } else { &DE }
}

fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn nonce() -> String {
    use base64::Engine;
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 16];
    let _ = SystemRandom::new().fill(&mut bytes);
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn session_token(cookie: Option<&str>) -> Option<String> {
    cookie?.split(';').find_map(|pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == SESSION_COOKIE && !value.is_empty()).then(|| value.to_owned())
    })
}

fn form_value(body: &[u8], key: &str) -> String {
    let text = String::from_utf8_lossy(body);
    text.split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(name, _)| *name == key)
        .map(|(_, value)| percent_decode(&value.replace('+', " ")))
        .unwrap_or_default()
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(byte) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const CSS: &str = r#"
:root{--bg:#0b1f1e;--surface:#10302e;--surface-2:#133735;--text:#e7ece9;--muted:#9fb2ad;--line:rgba(231,236,233,.13);--line-strong:rgba(231,236,233,.24);--signal:#37a97e;--amber:#e6a532;--danger:#e0695f;color-scheme:dark}
*{box-sizing:border-box;margin:0}
body{font-family:system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;color:var(--text);min-height:100vh;background:radial-gradient(1200px 500px at 20% -10%,rgba(55,169,126,.16),transparent),var(--bg);line-height:1.45}
a{color:inherit;text-decoration:none}
.wrap{max-width:1240px;margin:0 auto;padding:26px 32px 30px}
.top{display:flex;justify-content:space-between;align-items:center;gap:16px;flex-wrap:wrap}
.brand{display:flex;align-items:center;gap:10px;font-weight:700;font-size:18px}
.brand i{width:12px;height:12px;border-radius:4px;background:var(--signal);box-shadow:0 0 0 4px rgba(55,169,126,.22)}
.who{display:flex;gap:10px;align-items:center;font-size:14px;color:var(--muted)}
.btn{display:inline-flex;align-items:center;gap:8px;border:1px solid var(--line-strong);border-radius:8px;padding:8px 14px;background:transparent;color:var(--text);font:inherit;font-size:14px;cursor:pointer}
.btn:hover{border-color:var(--signal)}
.btn.primary{background:var(--signal);border-color:var(--signal);color:#06201a;font-weight:600}
.hero{padding:30px 0 22px}
.hero h1{font-size:clamp(30px,5vw,44px);letter-spacing:-.02em;line-height:1.1}
.hero p{color:var(--muted);margin-top:6px}
.pills{display:flex;gap:10px;margin-top:16px;flex-wrap:wrap}
.pill{border:1px solid var(--line-strong);border-radius:999px;padding:4px 12px;font-size:13px;color:var(--muted)}
.pill.ok{border-color:rgba(55,169,126,.5);color:#6fd3a8}
.search{display:flex;align-items:center;gap:10px;background:var(--surface);border:1px solid var(--line-strong);border-radius:12px;padding:0 16px;max-width:560px;margin-bottom:26px}
.search input{flex:1;background:transparent;border:0;color:var(--text);font:inherit;padding:12px 0;outline:none}
.search kbd{font-family:ui-monospace,monospace;font-size:12px;border:1px solid var(--line-strong);border-radius:5px;padding:1px 6px;color:var(--muted)}
.secs{display:grid;gap:26px}
.secs h2{font-size:14px;text-transform:uppercase;letter-spacing:.08em;color:var(--muted);font-weight:500;margin-bottom:12px}
.grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(250px,1fr));gap:12px}
.tile{display:flex;gap:14px;align-items:center;background:var(--surface);border:1px solid var(--line);border-radius:12px;padding:14px 16px;position:relative;transition:transform .12s,border-color .12s}
.tile:hover,.tile:focus-visible{border-color:var(--signal);transform:translateY(-1px);outline:none}
.tt{flex:1;min-width:0}.tt b{display:block;font-size:15px;font-weight:600;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.tt span{display:block;font-size:13px;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.ic{width:44px;height:44px;border-radius:11px;display:grid;place-items:center;flex:none;overflow:hidden}
.ic svg{width:24px;height:24px}.ic svg.st{fill:none;stroke:currentColor;stroke-width:1.7;stroke-linecap:round;stroke-linejoin:round}.ic svg.br{fill:currentColor;width:22px;height:22px}
.ic img{width:100%;height:100%;object-fit:cover}.ic .em{font-size:24px;line-height:1}.ic .le{font-weight:700;font-size:18px}
.c-green{background:rgba(55,169,126,.22);color:#6fd3a8}.c-blue{background:rgba(107,176,234,.22);color:#9fcdf3}.c-violet{background:rgba(168,144,230,.22);color:#c7b6f2}.c-amber{background:rgba(230,165,50,.22);color:#f0c56f}.c-rose{background:rgba(224,105,95,.22);color:#f09a92}.c-slate{background:rgba(159,178,173,.18);color:#c9d6d2}
.dot{width:8px;height:8px;border-radius:50%;flex:none;background:var(--line-strong)}
.dot.up{background:var(--signal);box-shadow:0 0 0 3px rgba(55,169,126,.22)}.dot.down{background:var(--danger)}
.empty{color:var(--muted);border:1px dashed var(--line-strong);border-radius:12px;padding:28px;text-align:center}
.foot{margin-top:34px;display:flex;justify-content:space-between;color:var(--muted);font-size:12.5px;gap:12px;flex-wrap:wrap}
.hide{display:none!important}
.card{max-width:380px;margin:12vh auto 0;background:var(--surface);border:1px solid var(--line);border-radius:14px;padding:28px}
.card h1{font-size:24px;margin:14px 0 18px}
.card label{display:block;font-size:13px;color:var(--muted);margin:12px 0 6px}
.card input{width:100%;background:#0c2423;border:1px solid var(--line-strong);border-radius:8px;padding:10px 12px;color:var(--text);font:inherit}
.card .hint{font-size:12px;color:var(--muted);margin-top:4px}
.card .err{background:rgba(224,105,95,.14);border:1px solid rgba(224,105,95,.4);color:#f09a92;border-radius:8px;padding:10px 12px;font-size:14px;margin-bottom:6px}
.card .btn{width:100%;justify-content:center;margin-top:20px;padding:11px}
@media (max-width:600px){.wrap{padding:18px 16px}}
"#;

fn html_page(lang: &str, title: &str, nonce: &str, body: &str, script: &str) -> String {
    format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<meta name=\"robots\" content=\"noindex\"><title>{title}</title>\
<style nonce=\"{nonce}\">{CSS}</style></head><body>{body}\
<script nonce=\"{nonce}\">{script}</script></body></html>"
    )
}

fn icon_html(icon: &HomeIcon) -> String {
    let color = if COLORS.contains(&icon.color.as_str()) {
        icon.color.as_str()
    } else {
        "slate"
    };
    let inner = match icon.kind.as_str() {
        "brand" if valid_brand_path(&icon.value) => format!(
            "<svg class=\"br\" viewBox=\"0 0 24 24\" aria-hidden=\"true\"><path d=\"{}\"/></svg>",
            escape(&icon.value)
        ),
        "emoji" => format!("<span class=\"em\">{}</span>", escape(&icon.value)),
        "letter" => format!("<span class=\"le\">{}</span>", escape(&icon.value)),
        "image" if image_size(&icon.value).is_some() => {
            format!("<img src=\"{}\" alt=\"\">", escape(&icon.value))
        }
        _ => format!(
            "<svg class=\"st\" viewBox=\"0 0 24 24\" aria-hidden=\"true\">{}</svg>",
            symbol(&icon.name)
        ),
    };
    format!("<div class=\"ic c-{color}\">{inner}</div>")
}

fn greeting(timezone: &str, labels: &Labels) -> &'static str {
    use chrono::Timelike;
    let hour = timezone
        .parse::<chrono_tz::Tz>()
        .map(|tz| chrono::Utc::now().with_timezone(&tz).hour())
        .unwrap_or_else(|_| chrono::Utc::now().hour());
    match hour {
        5..=10 => labels.morning,
        11..=17 => labels.day,
        18..=22 => labels.evening,
        _ => labels.night,
    }
}

const PORTAL_SCRIPT: &str = r#"
(function(){
var q=document.getElementById('q');
function filter(){var v=q.value.trim().toLowerCase();document.querySelectorAll('section[data-sec]').forEach(function(s){var any=false;s.querySelectorAll('.tile').forEach(function(t){var hit=!v||t.dataset.k.indexOf(v)>=0;t.classList.toggle('hide',!hit);if(hit)any=true;});s.classList.toggle('hide',!any);});}
if(q){q.addEventListener('input',filter);document.addEventListener('keydown',function(e){if(e.key==='/'&&document.activeElement!==q){e.preventDefault();q.focus();}if(e.key==='Escape'){q.value='';filter();}});}
var labels=document.querySelector('.wrap').dataset;
function poll(){fetch('status.json',{cache:'no-store',credentials:'same-origin'}).then(function(r){return r.ok?r.json():null}).then(function(d){if(!d)return;var up=0,all=0;document.querySelectorAll('.dot[data-id]').forEach(function(el){var s=d[el.dataset.id];if(!s)return;all++;if(s.state==='up')up++;el.className='dot '+s.state;el.title=s.state==='up'?labels.up+(s.latencyMs!=null?' · '+s.latencyMs+' ms':''):labels.down;});var p=document.getElementById('sum');if(p&&all){p.textContent=up+' / '+all+' '+labels.reachable;p.classList.remove('hide');}}).catch(function(){});}
poll();setInterval(poll,60000);
})();
"#;

fn render_portal(
    portal: &HomePortal,
    user: Option<&str>,
    timezone: &str,
    statuses: &HashMap<String, EntryStatus>,
    labels: &Labels,
    nonce: &str,
) -> String {
    let mut body = String::with_capacity(4096);
    let who = match user {
        Some(user) => format!(
            "<span>{} {}</span><form method=\"post\" action=\"logout\"><button class=\"btn\" type=\"submit\">{}</button></form>",
            labels.private,
            escape(user),
            labels.logout
        ),
        None => format!("<span>{}</span>", labels.public),
    };
    body.push_str(&format!(
        "<div class=\"wrap\" data-up=\"{up}\" data-down=\"{down}\" data-reachable=\"{reachable}\"><header class=\"top\"><div class=\"brand\"><i></i>{name}</div><div class=\"who\">{who}</div></header>",
        up = labels.up,
        down = labels.down,
        reachable = labels.reachable,
        name = escape(&portal.name),
    ));
    body.push_str(&format!(
        "<div class=\"hero\"><h1>{}</h1><p>{}</p><div class=\"pills\"><span class=\"pill ok hide\" id=\"sum\"></span></div></div>",
        greeting(timezone, labels),
        labels.subtitle
    ));
    let entries: usize = portal.sections.iter().map(|s| s.entries.len()).sum();
    if entries == 0 {
        body.push_str(&format!("<p class=\"empty\">{}</p>", labels.empty));
    } else {
        body.push_str(&format!(
            "<label class=\"search\"><input id=\"q\" type=\"search\" placeholder=\"{}\" autocomplete=\"off\" aria-label=\"{}\"><kbd>/</kbd></label><div class=\"secs\">",
            labels.search, labels.search
        ));
        for section in &portal.sections {
            if section.entries.is_empty() {
                continue;
            }
            body.push_str("<section data-sec=\"1\">");
            if !section.title.is_empty() {
                body.push_str(&format!("<h2>{}</h2>", escape(&section.title)));
            }
            body.push_str("<div class=\"grid\">");
            for entry in &section.entries {
                let key =
                    format!("{} {} {}", entry.title, entry.description, entry.url).to_lowercase();
                let dot = if entry.check {
                    let state = statuses
                        .get(&entry.id)
                        .map_or(CheckState::Unknown, |s| s.state);
                    let class = match state {
                        CheckState::Up => "up",
                        CheckState::Down => "down",
                        CheckState::Unknown => "unknown",
                    };
                    format!(
                        "<span class=\"dot {class}\" data-id=\"{}\"></span>",
                        escape(&entry.id)
                    )
                } else {
                    String::new()
                };
                let description = if entry.description.is_empty() {
                    String::new()
                } else {
                    format!("<span>{}</span>", escape(&entry.description))
                };
                body.push_str(&format!(
                    "<a class=\"tile\" href=\"{url}\" rel=\"noopener noreferrer\" data-k=\"{key}\">{icon}<div class=\"tt\"><b>{title}</b>{description}</div>{dot}</a>",
                    url = escape(&entry.url),
                    key = escape(&key),
                    icon = icon_html(&entry.icon),
                    title = escape(&entry.title),
                ));
            }
            body.push_str("</div></section>");
        }
        body.push_str("</div>");
    }
    body.push_str(&format!(
        "<footer class=\"foot\"><span>JustHome · {}</span><span>JustDNS</span></footer></div>",
        escape(&portal.host)
    ));
    html_page(
        labels.lang,
        &escape(&portal.name),
        nonce,
        &body,
        PORTAL_SCRIPT,
    )
}

fn render_login(
    portal: &HomePortal,
    labels: &Labels,
    nonce: &str,
    username: &str,
    error: Option<&str>,
) -> String {
    let error = error
        .map(|e| format!("<p class=\"err\" role=\"alert\">{}</p>", escape(e)))
        .unwrap_or_default();
    let body = format!(
        "<main class=\"card\"><div class=\"brand\"><i></i>{name}</div><h1>{title}</h1>{error}\
<form method=\"post\" action=\"login\">\
<label for=\"u\">{user_label}</label><input id=\"u\" name=\"username\" autocomplete=\"username\" required value=\"{username}\">\
<label for=\"p\">{pw_label}</label><input id=\"p\" name=\"password\" type=\"password\" autocomplete=\"current-password\" required>\
<label for=\"c\">{code_label}</label><input id=\"c\" name=\"code\" inputmode=\"numeric\" autocomplete=\"one-time-code\"><p class=\"hint\">{code_hint}</p>\
<button class=\"btn primary\" type=\"submit\">{submit}</button></form></main>",
        name = escape(&portal.name),
        title = labels.login_title,
        user_label = labels.username,
        username = escape(username),
        pw_label = labels.password,
        code_label = labels.code,
        code_hint = labels.code_hint,
        submit = labels.sign_in,
    );
    html_page(
        labels.lang,
        &format!("{} · {}", labels.login_title, escape(&portal.name)),
        nonce,
        &body,
        "",
    )
}

fn security_headers(nonce: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "content-security-policy",
            format!(
                "default-src 'none'; style-src 'nonce-{nonce}'; script-src 'nonce-{nonce}'; img-src data:; connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'"
            ),
        ),
        ("x-content-type-options", "nosniff".to_owned()),
        ("referrer-policy", "no-referrer".to_owned()),
        ("cache-control", "no-store".to_owned()),
    ]
}

fn html(status: u16, nonce: &str, page: String) -> PortalResponse {
    PortalResponse {
        status,
        content_type: "text/html; charset=utf-8",
        headers: security_headers(nonce),
        body: Bytes::from(page),
    }
}

fn redirect(location: &str, cookie: Option<String>) -> PortalResponse {
    let mut headers = vec![
        ("location", location.to_owned()),
        ("cache-control", "no-store".to_owned()),
    ];
    if let Some(cookie) = cookie {
        headers.push(("set-cookie", cookie));
    }
    PortalResponse {
        status: 303,
        content_type: "text/plain; charset=utf-8",
        headers,
        body: Bytes::new(),
    }
}

fn plain(status: u16, text: &'static str) -> PortalResponse {
    PortalResponse {
        status,
        content_type: "text/plain; charset=utf-8",
        headers: vec![("cache-control", "no-store".to_owned())],
        body: Bytes::from_static(text.as_bytes()),
    }
}

fn session_cookie(token: &str, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
        SESSION_TTL.as_secs()
    )
}

fn clear_cookie() -> String {
    format!("{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0")
}

impl HomeService {
    /// The signed-in user allowed into `portal`, if any.
    fn portal_user(&self, portal: &HomePortal, cookie: Option<&str>) -> Option<String> {
        let token = session_token(cookie)?;
        let username = self.sessions.username_for(&token)?;
        self.users.role_of(&username)?;
        (portal.users.is_empty() || portal.users.iter().any(|u| u == &username)).then_some(username)
    }

    async fn handle(&self, request: PortalRequest) -> PortalResponse {
        let table = self.table();
        if !table.active {
            return plain(404, "not found");
        }
        let Some(portal) = table.by_host.get(&request.host).cloned() else {
            return plain(404, "not found");
        };
        let labels = labels(request.accept_language.as_deref());
        let nonce = nonce();
        let protected = portal.access == HomeAccess::Login;
        let user = if protected {
            self.portal_user(&portal, request.cookie.as_deref())
        } else {
            None
        };
        match (request.method.as_str(), request.path.as_str()) {
            ("GET" | "HEAD", "/") => {
                if protected && user.is_none() {
                    return redirect("/login", None);
                }
                let page = render_portal(
                    &portal,
                    user.as_deref(),
                    &table.timezone,
                    &self.statuses(),
                    labels,
                    &nonce,
                );
                html(200, &nonce, page)
            }
            ("GET", "/status.json") => {
                if protected && user.is_none() {
                    return plain(401, "unauthorized");
                }
                let all = self.statuses();
                let mine: HashMap<&str, &EntryStatus> = portal
                    .sections
                    .iter()
                    .flat_map(|s| s.entries.iter())
                    .filter(|e| e.check)
                    .filter_map(|e| all.get(&e.id).map(|s| (e.id.as_str(), s)))
                    .collect();
                PortalResponse {
                    status: 200,
                    content_type: "application/json",
                    headers: vec![("cache-control", "no-store".to_owned())],
                    body: Bytes::from(serde_json::to_vec(&mine).unwrap_or_default()),
                }
            }
            ("GET", "/login") => {
                if !protected || user.is_some() {
                    return redirect("/", None);
                }
                html(200, &nonce, render_login(&portal, labels, &nonce, "", None))
            }
            ("POST", "/login") if protected => self.login(&portal, &request, labels, &nonce).await,
            ("POST", "/logout") => {
                if let Some(token) = session_token(request.cookie.as_deref()) {
                    self.sessions.remove(&token);
                }
                redirect("/", Some(clear_cookie()))
            }
            _ => plain(404, labels.not_found),
        }
    }

    async fn login(
        &self,
        portal: &HomePortal,
        request: &PortalRequest,
        labels: &'static Labels,
        nonce: &str,
    ) -> PortalResponse {
        let username = form_value(&request.body, "username").trim().to_owned();
        let password = form_value(&request.body, "password");
        let code = form_value(&request.body, "code").trim().to_owned();
        let fail = |status: u16, message: &str| {
            html(
                status,
                nonce,
                render_login(portal, labels, nonce, &username, Some(message)),
            )
        };
        if username.is_empty()
            || username.len() > super::MAX_USERNAME_BYTES
            || password.len() > super::MAX_PASSWORD_BYTES
            || code.len() > 64
        {
            return fail(400, labels.bad_login);
        }
        let ip_key = format!("home-ip:{}", request.client);
        let pair_key = format!("home|{username}|{}", request.client);
        if self.ip_throttle.is_locked(&ip_key) || self.throttle.is_locked(&pair_key) {
            return fail(429, labels.locked);
        }

        let users = self.users.clone();
        let (name, pw) = (username.clone(), password.clone());
        let verified = match blocking(move || users.verify(&name, &pw)).await {
            Ok(verified) => verified,
            Err(_) => return fail(503, labels.busy),
        };
        let Some(account) = verified else {
            self.note_failure(&ip_key, &pair_key, &username, &portal.host, "password");
            return fail(401, labels.bad_login);
        };
        let role = self.users.role_of(&account);
        if self.users.mfa_enabled(&account) {
            if code.is_empty() {
                return fail(401, labels.need_code);
            }
            let users = self.users.clone();
            let (name, c) = (account.clone(), code.clone());
            let ok =
                blocking(move || users.verify_totp(&name, &c) || users.consume_recovery(&name, &c))
                    .await
                    .unwrap_or(false);
            if !ok {
                self.note_failure(&ip_key, &pair_key, &account, &portal.host, "mfa");
                return fail(401, labels.bad_code);
            }
        } else if role != Some(Role::Portal)
            && (self.config.get().require_mfa || self.users.mfa_required_flag(&account))
        {
            return fail(403, labels.enroll_first);
        }
        if !(portal.users.is_empty() || portal.users.iter().any(|u| u == &account)) {
            let _ = self.audit.record(
                AuditEntry::failure(&account, "home.login")
                    .target(&portal.host)
                    .detail("not allowed"),
            );
            return fail(403, labels.no_access);
        }
        self.throttle.clear(&pair_key);
        let token = self.sessions.create(&account);
        let _ = self
            .audit
            .record(AuditEntry::success(&account, "home.login").target(&portal.host));
        redirect("/", Some(session_cookie(&token, request.https)))
    }

    fn note_failure(&self, ip_key: &str, pair_key: &str, user: &str, host: &str, why: &str) {
        self.ip_throttle.note_failure(ip_key);
        self.throttle.note_failure(pair_key);
        let _ = self.audit.record(
            AuditEntry::failure("system", "home.login")
                .target(user)
                .detail(format!("{host}: {why}")),
        );
    }
}

impl PortalHandler for HomeService {
    fn set_listening(&self, up: bool) {
        self.web_up.store(up, std::sync::atomic::Ordering::Relaxed);
    }

    fn claims(&self, host: &str) -> bool {
        let table = self.table();
        table.active && table.by_host.contains_key(host)
    }

    fn serve(
        &self,
        request: PortalRequest,
    ) -> Pin<Box<dyn Future<Output = PortalResponse> + Send + '_>> {
        Box::pin(self.handle(request))
    }
}

// ---------------------------------------------------------------------------
// Dashboard API
// ---------------------------------------------------------------------------

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": message.into() }))).into_response()
}

fn unprocessable(message: impl Into<String>) -> Response {
    error(StatusCode::UNPROCESSABLE_ENTITY, message)
}

fn not_available() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "JustHome is not available in this build",
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HomeView {
    available: bool,
    enabled: bool,
    server_ipv4: String,
    server_ipv6: String,
    listening: bool,
    portals: Vec<HomePortal>,
    host_conflicts: Vec<String>,
}

fn view(state: &AppState) -> HomeView {
    let home = &state.home;
    if !home.available() {
        return HomeView {
            available: false,
            enabled: false,
            server_ipv4: String::new(),
            server_ipv6: String::new(),
            listening: false,
            portals: Vec::new(),
            host_conflicts: Vec::new(),
        };
    }
    let settings = state.config.get();
    let host_conflicts = settings
        .home
        .portals
        .iter()
        .filter(|p| home.rewriter.has_manual(&p.host))
        .map(|p| p.host.clone())
        .collect();
    HomeView {
        available: true,
        enabled: settings.modules.just_home.enabled,
        server_ipv4: home.effective_ipv4(&settings),
        server_ipv6: settings.block_page.server_ipv6.clone(),
        listening: home.web_up.load(std::sync::atomic::Ordering::Relaxed),
        portals: settings.home.portals,
        host_conflicts,
    }
}

/// `GET /api/home`
pub(crate) async fn get_home(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Json<HomeView> {
    learn_address(&state, &headers);
    Json(view(&state))
}

/// With no server address set, take the one the dashboard was opened with and
/// keep it, so nobody has to type an IP.
fn learn_address(state: &AppState, headers: &axum::http::HeaderMap) {
    if !state.home.available() || !state.config.get().block_page.server_ipv4.trim().is_empty() {
        return;
    }
    let Some(ip) = headers
        .get(axum::http::header::HOST)
        .and_then(|value| value.to_str().ok())
        .and_then(|host| address_from_host(host, &state.home.rewriter))
    else {
        return;
    };
    let result = state.config.update(|settings| {
        if settings.block_page.server_ipv4.trim().is_empty() {
            settings.block_page.server_ipv4 = ip.to_string();
        }
    });
    if result.is_ok() {
        info!(%ip, "JustHome server address taken from the dashboard address");
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerBody {
    #[serde(default)]
    server_ipv4: String,
    #[serde(default)]
    server_ipv6: String,
}

/// `PUT /api/home/server`
pub(crate) async fn put_server(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<ServerBody>,
) -> Response {
    if !state.home.available() {
        return not_available();
    }
    let v4 = body.server_ipv4.trim().to_owned();
    let v6 = body.server_ipv6.trim().to_owned();
    if !v4.is_empty() && !matches!(v4.parse::<IpAddr>(), Ok(IpAddr::V4(_))) {
        return unprocessable("invalid IPv4 address");
    }
    if !v6.is_empty() && !matches!(v6.parse::<IpAddr>(), Ok(IpAddr::V6(_))) {
        return unprocessable("invalid IPv6 address");
    }
    let result = state.config.update(|settings| {
        settings.block_page.server_ipv4 = v4.clone();
        settings.block_page.server_ipv6 = v6.clone();
    });
    if let Err(e) = result {
        return error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    record(
        &state,
        AuditEntry::success(&identity.username, "home.server").detail(format!("{v4} {v6}")),
    );
    Json(view(&state)).into_response()
}

fn save_portal(
    state: &AppState,
    id: Option<&str>,
    body: HomePortal,
) -> Result<HomePortal, (StatusCode, String)> {
    let mut outcome: Result<HomePortal, (StatusCode, String)> =
        Err((StatusCode::NOT_FOUND, String::new()));
    let result = state.config.update(|settings| {
        let portals = &mut settings.home.portals;
        let index = match id {
            Some(id) => match portals.iter().position(|p| p.id == id) {
                Some(index) => Some(index),
                None => {
                    outcome = Err((StatusCode::NOT_FOUND, "unknown portal".to_owned()));
                    return;
                }
            },
            None if portals.len() >= MAX_PORTALS => {
                outcome = Err((
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("at most {MAX_PORTALS} portals"),
                ));
                return;
            }
            None => None,
        };
        let others: Vec<HomePortal> = portals
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != index)
            .map(|(_, p)| p.clone())
            .collect();
        let mut body = body;
        if let Some(index) = index {
            body.id = portals[index].id.clone();
        } else {
            body.id = String::new();
        }
        if body.host.trim().is_empty() {
            body.host = match index {
                Some(index) => portals[index].host.clone(),
                None => auto_host(&body.name, |host| {
                    others.iter().any(|p| p.host == host) || state.home.rewriter.has_manual(host)
                }),
            };
        }
        let portal = match normalize_portal(&body, &others) {
            Ok(portal) => portal,
            Err(message) => {
                outcome = Err((StatusCode::UNPROCESSABLE_ENTITY, message));
                return;
            }
        };
        let mut next = others.clone();
        next.push(portal.clone());
        if image_total(&next) > MAX_IMAGE_TOTAL {
            outcome = Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "custom images use more than {} KB in total",
                    MAX_IMAGE_TOTAL / 1024
                ),
            ));
            return;
        }
        match index {
            Some(index) => portals[index] = portal.clone(),
            None => portals.push(portal.clone()),
        }
        outcome = Ok(portal);
    });
    if let Err(e) = result {
        return Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
    }
    outcome
}

/// `POST /api/home/portals`
pub(crate) async fn create_portal(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<HomePortal>,
) -> Response {
    if !state.home.available() {
        return not_available();
    }
    match save_portal(&state, None, body) {
        Ok(portal) => {
            record(
                &state,
                AuditEntry::success(&identity.username, "home.create")
                    .target(&portal.id)
                    .detail(&portal.host),
            );
            info!(host = %portal.host, "JustHome portal created");
            (StatusCode::CREATED, Json(portal)).into_response()
        }
        Err((status, message)) => error(status, message),
    }
}

/// `PUT /api/home/portals/{id}`
pub(crate) async fn update_portal(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<HomePortal>,
) -> Response {
    if !state.home.available() {
        return not_available();
    }
    match save_portal(&state, Some(&id), body) {
        Ok(portal) => {
            record(
                &state,
                AuditEntry::success(&identity.username, "home.update")
                    .target(&portal.id)
                    .detail(&portal.host),
            );
            Json(portal).into_response()
        }
        Err((status, message)) => error(status, message),
    }
}

/// `DELETE /api/home/portals/{id}`
pub(crate) async fn delete_portal(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
) -> Response {
    if !state.home.available() {
        return not_available();
    }
    let mut removed = None;
    let result = state.config.update(|settings| {
        let portals = &mut settings.home.portals;
        if let Some(index) = portals.iter().position(|p| p.id == id) {
            removed = Some(portals.remove(index));
        }
    });
    if let Err(e) = result {
        return error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    match removed {
        Some(portal) => {
            record(
                &state,
                AuditEntry::success(&identity.username, "home.delete")
                    .target(&portal.id)
                    .detail(&portal.host),
            );
            StatusCode::NO_CONTENT.into_response()
        }
        None => error(StatusCode::NOT_FOUND, "unknown portal"),
    }
}

#[derive(Serialize)]
pub(crate) struct StatusView {
    entries: HashMap<String, EntryStatus>,
}

/// `GET /api/home/status`
pub(crate) async fn get_status(State(state): State<AppState>) -> Json<StatusView> {
    Json(StatusView {
        entries: state.home.statuses(),
    })
}

#[derive(Serialize)]
pub(crate) struct IconView {
    id: &'static str,
    label: &'static str,
    svg: &'static str,
}

/// `GET /api/home/icons`
pub(crate) async fn get_icons() -> Json<Vec<IconView>> {
    Json(
        SYMBOLS
            .iter()
            .map(|(id, label, svg)| IconView { id, label, svg })
            .collect(),
    )
}

#[derive(Serialize)]
pub(crate) struct Suggestion {
    name: String,
    url: String,
}

/// `GET /api/home/suggestions`: enabled rewrites not yet on any portal.
pub(crate) async fn get_suggestions(State(state): State<AppState>) -> Json<Vec<Suggestion>> {
    let settings = state.config.get();
    let mut used: HashSet<String> = settings
        .home
        .portals
        .iter()
        .map(|p| p.host.clone())
        .collect();
    for entry in settings
        .home
        .portals
        .iter()
        .flat_map(|p| p.sections.iter())
        .flat_map(|s| s.entries.iter())
    {
        if let Some((host, _)) = url_target(&entry.url) {
            used.insert(host);
        }
    }
    let suggestions = state
        .rewrites
        .view()
        .rewrites
        .into_iter()
        .filter(|r| r.enabled)
        .map(|r| justdns_rewrite::normalise(&r.name))
        .filter(|name| !used.contains(name))
        .map(|name| Suggestion {
            url: format!("http://{name}"),
            name,
        })
        .collect();
    Json(suggestions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(title: &str, url: &str) -> HomeEntry {
        HomeEntry {
            title: title.to_owned(),
            url: url.to_owned(),
            ..HomeEntry::default()
        }
    }

    fn portal(host: &str) -> HomePortal {
        HomePortal {
            name: "Familie".to_owned(),
            host: host.to_owned(),
            sections: vec![HomeSection {
                title: "Alltag".to_owned(),
                entries: vec![entry("Jellyfin", "http://jellyfin.lan:8096")],
                ..HomeSection::default()
            }],
            ..HomePortal::default()
        }
    }

    #[test]
    fn beta_only_on_release_candidates_and_dev() {
        assert!(beta_features("v0.55.0-rc1"));
        assert!(beta_features("dev"));
        assert!(beta_features(""));
        assert!(!beta_features("v0.55.0"));
        assert!(!beta_features("0.54.0"));
    }

    #[test]
    fn normalize_assigns_ids_and_cleans_host() {
        let p = normalize_portal(&portal(" Home.LAN. "), &[]).unwrap();
        assert_eq!(p.host, "home.lan");
        assert!(p.id.starts_with("portal-"));
        assert!(p.sections[0].id.starts_with("section-"));
        assert!(p.sections[0].entries[0].id.starts_with("entry-"));
        // Ids survive a second save.
        let again = normalize_portal(&p, &[]).unwrap();
        assert_eq!(again.sections[0].entries[0].id, p.sections[0].entries[0].id);
    }

    #[test]
    fn auto_host_starts_with_home_lan_and_stays_unique() {
        assert_eq!(auto_host("Familie", |_| false), "home.lan");
        assert_eq!(
            auto_host("Für Kinder", |h| h == "home.lan"),
            "fuer-kinder.home.lan"
        );
        assert_eq!(
            auto_host("Admins", |h| h == "home.lan" || h == "admins.home.lan"),
            "admins-2.home.lan"
        );
        assert_eq!(auto_host("!!!", |h| h == "home.lan"), "portal.home.lan");
        assert_eq!(slug("Große Straße"), "grosse-strasse");
    }

    #[tokio::test]
    async fn probe_uses_own_rewrite_addresses_first() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let own = [IpAddr::from([127, 0, 0, 1])];
        // The name is unresolvable on purpose: only the rewrite address can work.
        assert!(probe("nas.invalid", &own, port).await.is_some());
    }

    #[test]
    fn normalize_adds_missing_scheme() {
        let mut p = portal("home.lan");
        p.sections[0].entries[0].url = "jellyfin.lan:8096".to_owned();
        let p = normalize_portal(&p, &[]).unwrap();
        assert_eq!(p.sections[0].entries[0].url, "http://jellyfin.lan:8096");
    }

    #[test]
    fn normalize_rejects_bad_input() {
        let existing = normalize_portal(&portal("home.lan"), &[]).unwrap();
        assert!(normalize_portal(&portal("home.lan"), &[existing]).is_err());
        assert!(normalize_portal(&portal("192.168.1.5"), &[]).is_err());
        assert!(normalize_portal(&portal("bad_host.lan"), &[]).is_err());
        let mut p = portal("a.lan");
        p.sections[0].entries[0].url = "javascript:alert(1)".to_owned();
        assert!(normalize_portal(&p, &[]).is_err());
        let mut p = portal("a.lan");
        p.sections[0].entries[0].icon = HomeIcon {
            kind: "image".to_owned(),
            name: String::new(),
            value: "data:image/svg+xml;base64,PHN2Zz4=".to_owned(),
            color: "green".to_owned(),
        };
        assert!(normalize_portal(&p, &[]).is_err());
        let mut p = portal("a.lan");
        p.sections[0].entries[0].icon = HomeIcon {
            kind: "brand".to_owned(),
            name: "x".to_owned(),
            value: "M0 0\"/><script>".to_owned(),
            color: "green".to_owned(),
        };
        assert!(normalize_portal(&p, &[]).is_err());
    }

    #[test]
    fn unknown_symbol_and_color_fall_back() {
        let icon = normalize_icon(&HomeIcon {
            kind: "symbol".to_owned(),
            name: "nope".to_owned(),
            value: String::new(),
            color: "pink".to_owned(),
        })
        .unwrap();
        assert_eq!(icon.name, "globe");
        assert_eq!(icon.color, "slate");
    }

    #[test]
    fn url_targets() {
        assert_eq!(url_target("http://nas.lan"), Some(("nas.lan".into(), 80)));
        assert_eq!(
            url_target("https://NAS.lan:8443/x?y"),
            Some(("nas.lan".into(), 8443))
        );
        assert_eq!(
            url_target("http://user@[fd00::1]:81/"),
            Some(("fd00::1".into(), 81))
        );
        assert_eq!(url_target("ftp://x"), None);
    }

    #[test]
    fn render_escapes_user_text() {
        let mut p = normalize_portal(&portal("home.lan"), &[]).unwrap();
        p.name = "<b>x</b>".to_owned();
        p.sections[0].entries[0].title = "\"><script>".to_owned();
        let page = render_portal(&p, None, "UTC", &HashMap::new(), &DE, "n");
        assert!(!page.contains("<b>x</b>"));
        assert!(!page.contains("\"><script>"));
        assert!(page.contains("&lt;b&gt;x&lt;/b&gt;"));
    }

    #[test]
    fn form_and_cookie_parsing() {
        assert_eq!(
            form_value(b"username=a+b&password=p%26w", "password"),
            "p&w"
        );
        assert_eq!(form_value(b"username=a+b", "username"), "a b");
        assert_eq!(
            session_token(Some("x=1; justhome_session=abc; y=2")),
            Some("abc".to_owned())
        );
        assert_eq!(session_token(Some("justhome_session=")), None);
    }
}
