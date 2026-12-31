// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! JustHome: homelab start pages ("portals") served by this node.
//!
//! Each portal answers on its own hostname. The name resolves to this node via
//! a managed rewrite (see [`Rewriter::set_managed`]), and the module web
//! server hands every request for a claimed host to [`HomeService`] before any
//! other handler sees it. Portals live in [`Settings::home`], so they sync across
//! an HA cluster with the settings. Beta builds only.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use justdns_audit::{AuditEntry, AuditStore};
use justdns_auth::{Role, SessionStore, UserStore};
use justdns_config::{
    ConfigStore, HomeAccess, HomeEntry, HomeIcon, HomeLayout, HomePortal, HomeSection, HomeStyle,
    Settings,
};
use justdns_dns::cert_store::{ALPN_HTTPS, CertStore};
use justdns_dns::local_ca::LocalCa;
use justdns_dns::portal::{PortalHandler, PortalRequest, PortalResponse};
use justdns_rewrite::Rewriter;
use serde::{Deserialize, Serialize};
use tracing::{debug, info};

use super::{AppState, Identity, LoginThrottle, blocking, record};

pub const MAX_PORTALS: usize = 20;
pub const MAX_SECTIONS: usize = 20;
/// Portal grid: columns, narrowest section, lowest row.
const GRID_COLS: u32 = 12;
const GRID_MIN_W: u32 = 3;
const GRID_MAX_Y: u32 = 20_000;

/// Keep a section inside the grid.
fn clean_layout(layout: HomeLayout) -> HomeLayout {
    let w = layout.w.clamp(GRID_MIN_W, GRID_COLS);
    HomeLayout {
        x: layout.x.min(GRID_COLS - w),
        y: layout.y.min(GRID_MAX_Y),
        w,
    }
}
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
/// Dock places per portal.
pub const MAX_DOCK: usize = 6;
/// Decoded size cap of a background photo.
const MAX_PHOTO_BYTES: usize = 600 * 1024;
/// All background photos together (settings travel through HA sync).
const MAX_PHOTO_TOTAL: usize = 2 * 1024 * 1024;
const BACKGROUNDS: [&str; 6] = ["berge", "see", "duenen", "wald", "ruhig", "foto"];
const THEMES: [&str; 4] = ["auto", "zeit", "light", "dark"];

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

/// Fixed zone of every portal address (`<label>.justdns`).
pub const PORTAL_DOMAIN: &str = "justdns";

/// Free address for a new portal: `home.justdns`, then `<name>.justdns`.
pub fn auto_host(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let first = format!("home.{PORTAL_DOMAIN}");
    if !taken(&first) {
        return first;
    }
    unique_host(&slug(name), taken)
}

/// `<base>.justdns`, `<base>-2.justdns`, ... whichever is free first.
fn unique_host(base: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut candidate = format!("{base}.{PORTAL_DOMAIN}");
    let mut n = 2;
    while taken(&candidate) {
        candidate = format!("{base}-{n}.{PORTAL_DOMAIN}");
        n += 1;
    }
    candidate
}

/// Moves portals from older addresses (e.g. `home.lan`) to `<label>.justdns`.
/// Returns whether anything changed.
pub fn migrate_hosts(portals: &mut [HomePortal]) -> bool {
    let mut changed = false;
    for i in 0..portals.len() {
        if normalize_host(&portals[i].host).as_deref() == Ok(portals[i].host.as_str()) {
            continue;
        }
        let first = portals[i]
            .host
            .split('.')
            .next()
            .unwrap_or_default()
            .to_owned();
        let base = slug(&first);
        let host = unique_host(&base, |h| {
            portals
                .iter()
                .enumerate()
                .any(|(j, p)| j != i && p.host == h)
        });
        portals[i].host = host;
        changed = true;
    }
    changed
}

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

/// `name` or `name.justdns` to `name.justdns`; only the part before the dot is free.
fn normalize_host(host: &str) -> Result<String, String> {
    let host = justdns_rewrite::normalise(host);
    let suffix = format!(".{PORTAL_DOMAIN}");
    let label = host.strip_suffix(&suffix).unwrap_or(&host);
    let ok = !label.is_empty()
        && label.len() <= 63
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !label.starts_with('-')
        && !label.ends_with('-');
    if !ok {
        return Err(format!(
            "the address is a name before .{PORTAL_DOMAIN}: letters a to z, digits and -, at most 63"
        ));
    }
    Ok(format!("{label}{suffix}"))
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
    let mut renamed: HashMap<String, String> = HashMap::new();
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
            let claimed = claim_id(&entry.id, "entry", &mut taken);
            renamed
                .entry(entry.id.clone())
                .or_insert_with(|| claimed.clone());
            entries.push(HomeEntry {
                id: claimed,
                title: title.to_owned(),
                url: url.to_owned(),
                description: description.to_owned(),
                icon,
                check: entry.check,
                size: entry.size,
            });
        }
        sections.push(HomeSection {
            id: claim_id(&section.id, "section", &mut taken),
            title: title.to_owned(),
            entries,
            layout: section.layout.map(clean_layout),
        });
    }
    let mut dock: Vec<String> = Vec::new();
    for id in portal.dock.iter().filter_map(|id| renamed.get(id)) {
        if !dock.contains(id) && dock.len() < MAX_DOCK {
            dock.push(id.clone());
        }
    }
    let style = normalize_style(&portal.style)?;
    let custom_domain = super::justport::normalise_public_name(portal.custom_domain.as_deref())
        .map_err(|e| format!("custom domain: {e}"))?;
    let cert = portal.cert.cleaned().unwrap_or_default();
    if portal.local_tls && custom_domain.is_some() {
        return Err("local HTTPS and a custom domain exclude each other".into());
    }
    match (&custom_domain, cert.is_empty()) {
        (Some(_), true) => return Err("a custom domain needs a certificate".into()),
        (None, false) => return Err("a certificate needs a custom domain".into()),
        _ => {}
    }
    Ok(HomePortal {
        id,
        name: name.to_owned(),
        host,
        access: portal.access,
        users,
        sections,
        dock,
        style,
        local_tls: portal.local_tls,
        custom_domain,
        cert,
    })
}

fn normalize_style(style: &HomeStyle) -> Result<HomeStyle, String> {
    let mut background = if BACKGROUNDS.contains(&style.background.as_str()) {
        style.background.clone()
    } else {
        HomeStyle::default().background
    };
    let photo = style.photo.trim();
    let photo = if photo.is_empty() {
        String::new()
    } else {
        match image_size(photo) {
            Some(size) if size <= MAX_PHOTO_BYTES => photo.to_owned(),
            Some(_) => {
                return Err(format!(
                    "the background photo is larger than {} KB",
                    MAX_PHOTO_BYTES / 1024
                ));
            }
            None => return Err("the background photo must be PNG, JPEG or WebP".to_owned()),
        }
    };
    if background == "foto" && photo.is_empty() {
        background = HomeStyle::default().background;
    }
    let theme = if THEMES.contains(&style.theme.as_str()) {
        style.theme.clone()
    } else {
        HomeStyle::default().theme
    };
    Ok(HomeStyle {
        background,
        photo,
        blur: style.blur.min(48),
        opacity: style.opacity.clamp(20, 90),
        theme,
        checks: style.checks,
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
    /// When the state last changed (ms since epoch).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
}

#[derive(Default)]
struct Table {
    active: bool,
    by_host: HashMap<String, Arc<HomePortal>>,
    /// custom_domain → portal host (for SNI dispatch).
    by_custom: HashMap<String, String>,
}

use super::justport::CertResolver;

struct HomeTlsSource {
    store: Arc<CertStore>,
    resolve: CertResolver,
}

/// Serves the portals and runs the reachability checks.
pub struct HomeService {
    pub(crate) config: ConfigStore,
    pub(crate) users: UserStore,
    pub(crate) audit: AuditStore,
    rewriter: Arc<Rewriter>,
    sessions: SessionStore,
    pub(crate) throttle: LoginThrottle,
    pub(crate) ip_throttle: LoginThrottle,
    table: RwLock<Arc<Table>>,
    status: Mutex<HashMap<String, EntryStatus>>,
    /// Runs the checks at once after a change instead of waiting a full round.
    wake: tokio::sync::Notify,
    /// The shared HTTP listener (port 80 of the module web server) is up.
    web_up: std::sync::atomic::AtomicBool,
    /// This node's LAN address, found without any input (see [`detect_lan_ipv4`]).
    detected: RwLock<Option<std::net::Ipv4Addr>>,
    /// JustDNS CA for portals with HTTPS (shared with JustPort).
    local_ca: OnceLock<Arc<LocalCa>>,
    /// Public certificates (JustACME) for portals with custom domain.
    tls_source: OnceLock<HomeTlsSource>,
}

impl HomeService {
    pub fn new(
        config: ConfigStore,
        users: UserStore,
        audit: AuditStore,
        rewriter: Arc<Rewriter>,
    ) -> Arc<Self> {
        let this = Arc::new(Self {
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
            local_ca: OnceLock::new(),
            tls_source: OnceLock::new(),
        });
        // Older betas used `home.lan`; addresses now live under `.justdns`.
        if this
            .config
            .get()
            .home
            .portals
            .iter()
            .any(|p| !p.host.ends_with(".justdns"))
        {
            match this
                .config
                .update(|settings| migrate_hosts(&mut settings.home.portals))
            {
                Ok(true) => info!("JustHome portal addresses moved to .{PORTAL_DOMAIN}"),
                Ok(false) => {}
                Err(error) => tracing::warn!(%error, "could not move JustHome portal addresses"),
            }
        }
        let settings = this.config.get();
        this.refresh(&settings);
        this
    }

    /// Whether this build offers JustHome at all (always; the API field stays
    /// for older dashboards).
    pub fn available(&self) -> bool {
        true
    }

    /// Whether portals are being served right now.
    pub fn active(&self) -> bool {
        self.table().active
    }

    /// JustDNS CA for portal HTTPS.
    pub fn set_local_ca(&self, ca: Arc<LocalCa>) {
        ca.register("justhome", &self.local_hosts());
        let _ = self.local_ca.set(ca);
    }

    pub fn set_tls_source(&self, store: Arc<CertStore>, resolve: CertResolver) {
        let _ = self.tls_source.set(HomeTlsSource { store, resolve });
    }

    /// Served portal names with HTTPS from the JustDNS CA.
    pub fn local_hosts(&self) -> Vec<String> {
        let table = self.table();
        let mut hosts: Vec<String> = table
            .by_host
            .values()
            .filter(|p| p.local_tls)
            .map(|p| p.host.clone())
            .collect();
        hosts.sort();
        hosts
    }

    /// Whether a portal uses HTTPS from the JustDNS CA (saved settings).
    pub fn uses_local_tls(&self) -> bool {
        let settings = self.config.get();
        settings.modules.just_home.enabled && settings.home.portals.iter().any(|p| p.local_tls)
    }

    /// TLS config for a portal with HTTPS, minting its leaf when needed.
    fn local_config(&self, host: &str) -> Option<Arc<rustls::ServerConfig>> {
        let table = self.table();
        let portal = table.by_host.get(host).filter(|p| table.active && p.local_tls)?;
        self.local_ca.get()?.config_for(&portal.host, ALPN_HTTPS)
    }

    /// TLS config for a portal with a custom domain (JustACME cert).
    fn custom_config(&self, sni: &str) -> Option<Arc<rustls::ServerConfig>> {
        let table = self.table();
        if !table.active {
            return None;
        }
        let portal_host = table.by_custom.get(sni)?;
        let portal = table.by_host.get(portal_host)?;
        if portal.cert.is_empty() {
            return None;
        }
        let source = self.tls_source.get()?;
        let id = (source.resolve)(&portal.cert)?;
        if !source.store.exists(&id) {
            return None;
        }
        match source.store.build_config(Some(&id), ALPN_HTTPS) {
            Ok(config) => Some(Arc::new(config)),
            Err(error) => {
                tracing::warn!(%sni, %error, "JustHome custom domain certificate unusable");
                None
            }
        }
    }

    /// Pre-issue the leaf of a portal with HTTPS.
    pub(crate) fn tls_config_for(&self, host: &str) -> Option<Arc<rustls::ServerConfig>> {
        self.local_config(host).or_else(|| self.custom_config(host))
    }

    fn retain_leaves(&self) {
        if let Some(ca) = self.local_ca.get() {
            ca.retain("justhome", &self.local_hosts());
        }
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
        let active = settings.modules.just_home.enabled && !settings.home.portals.is_empty();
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
        let by_custom: HashMap<String, String> = if active {
            settings
                .home
                .portals
                .iter()
                .filter_map(|p| {
                    p.custom_domain
                        .as_ref()
                        .map(|d| (d.clone(), p.host.clone()))
                })
                .collect()
        } else {
            HashMap::new()
        };
        let ips = self.effective_ips(settings);
        let mut managed: Vec<(String, Vec<IpAddr>)> = by_host
            .keys()
            .map(|host| (host.clone(), ips.clone()))
            .collect();
        for domain in by_custom.keys() {
            managed.push((domain.clone(), ips.clone()));
        }
        self.rewriter.set_managed("home", managed);
        // Only checked entries keep status and open problems.
        let live: HashSet<&str> = by_host
            .values()
            .filter(|p| p.style.checks)
            .flat_map(|p| p.sections.iter())
            .flat_map(|s| s.entries.iter())
            .filter(|e| e.check)
            .map(|e| e.id.as_str())
            .collect();
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|id, _| live.contains(id.as_str()));
        // Removed or unchecked entries: their check problems no longer apply.
        justdns_journal::resolve_keys(
            justdns_journal::Area::Home,
            |key| {
                key.strip_prefix("check:")
                    .is_some_and(|id| !live.contains(id))
            },
            "check removed",
        );
        *self.table.write().unwrap_or_else(PoisonError::into_inner) =
            Arc::new(Table { active, by_host, by_custom });
        self.retain_leaves();
        if active {
            self.wake.notify_one();
        }
        justdns_journal::info(justdns_journal::Area::Home, "refresh")
            .detail(format!(
                "JustHome {}: module {}, {} portals, names point to {:?}",
                if active { "active" } else { "inactive" },
                if settings.modules.just_home.enabled {
                    "on"
                } else {
                    "off"
                },
                settings.home.portals.len(),
                ips
            ))
            .record();
        active
    }

    /// The addresses portal names resolve to: the configured server address,
    /// else the detected one.
    pub(crate) fn node_ips(&self, settings: &Settings) -> Vec<IpAddr> {
        self.effective_ips(settings)
    }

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
            .filter(|p| p.style.checks)
            .flat_map(|p| p.sections.iter())
            .flat_map(|s| s.entries.iter())
            .filter(|e| e.check)
            .filter_map(|e| url_target(&e.url).map(|(host, port)| (e.id.clone(), host, port)))
            .collect();
        let gate = Arc::new(tokio::sync::Semaphore::new(CHECK_PARALLEL));
        let mut tasks = tokio::task::JoinSet::new();
        let names: HashMap<String, String> = targets
            .iter()
            .map(|(id, host, port)| (id.clone(), format!("{host}:{port}")))
            .collect();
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
            let state = if latency.is_some() {
                CheckState::Up
            } else {
                CheckState::Down
            };
            let target = names.get(&id).map(String::as_str).unwrap_or("?");
            justdns_journal::transition(
                justdns_journal::Area::Home,
                &format!("check:{id}"),
                latency.is_some(),
                "check",
                if latency.is_some() {
                    format!("{target} reachable again")
                } else {
                    format!("{target} not reachable from this node")
                },
            );
            let mut statuses = self.status.lock().unwrap_or_else(PoisonError::into_inner);
            // Keep the change time while the state holds.
            let since = match statuses.get(&id) {
                Some(old) if old.state == state => old.since.or(Some(now)),
                _ => Some(now),
            };
            statuses.insert(
                id,
                EntryStatus {
                    state,
                    latency_ms: latency,
                    checked_at: Some(now),
                    since,
                },
            );
        }
    }
}

fn server_ips(settings: &Settings) -> Vec<IpAddr> {
    [
        &settings.portal.server_ipv4,
        &settings.portal.server_ipv6,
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
pub(crate) fn detect_lan_ipv4() -> Option<std::net::Ipv4Addr> {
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
    probe_with(host, own, port, CHECK_TIMEOUT).await
}

/// TCP connect time in ms within `timeout`, `None` when unreachable.
pub(crate) async fn probe_with(
    host: &str,
    own: &[IpAddr],
    port: u16,
    timeout: Duration,
) -> Option<u64> {
    let started = Instant::now();
    let result = if own.is_empty() {
        tokio::time::timeout(timeout, tokio::net::TcpStream::connect((host, port))).await
    } else {
        let addrs: Vec<std::net::SocketAddr> = own
            .iter()
            .map(|ip| std::net::SocketAddr::new(*ip, port))
            .collect();
        tokio::time::timeout(timeout, tokio::net::TcpStream::connect(&addrs[..])).await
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

pub(crate) struct Labels {
    pub(crate) lang: &'static str,
    pub(crate) login_title: &'static str,
    login_lead: &'static str,
    pub(crate) port_lead: &'static str,
    username: &'static str,
    password: &'static str,
    code: &'static str,
    code_hint: &'static str,
    sign_in: &'static str,
    pub(crate) bad_login: &'static str,
    pub(crate) need_code: &'static str,
    pub(crate) bad_code: &'static str,
    pub(crate) locked: &'static str,
    no_access: &'static str,
    pub(crate) port_no_access: &'static str,
    pub(crate) port_denied: &'static str,
    pub(crate) enroll_first: &'static str,
    pub(crate) busy: &'static str,
    pub(crate) not_found: &'static str,
}

const DE: Labels = Labels {
    lang: "de",
    login_title: "Anmelden",
    login_lead: "Melde dich mit deinem JustDNS-Konto an, um das Portal zu öffnen.",
    port_lead: "Melde dich mit deinem JustDNS-Konto an, um diese Seite zu öffnen.",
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
    port_no_access: "Dieses Konto hat keinen Zugriff auf diese Seite.",
    port_denied: "Von hier aus ist kein Zugriff auf diese Seite erlaubt.",
    enroll_first: "Richte zuerst im JustDNS-Dashboard die Zwei-Faktor-Anmeldung ein.",
    busy: "Gerade ausgelastet, bitte gleich nochmal versuchen.",
    not_found: "Diese Seite gibt es nicht.",
};

const EN: Labels = Labels {
    lang: "en",
    login_title: "Sign in",
    login_lead: "Sign in with your JustDNS account to open the portal.",
    port_lead: "Sign in with your JustDNS account to open this site.",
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
    port_no_access: "This account has no access to this site.",
    port_denied: "Access to this site is not allowed from here.",
    enroll_first: "Set up two-factor sign-in in the JustDNS dashboard first.",
    busy: "Busy right now, please try again shortly.",
    not_found: "This page does not exist.",
};

pub(crate) fn labels(accept_language: Option<&str>) -> &'static Labels {
    let first = accept_language
        .and_then(|value| value.split(',').next())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if first.starts_with("en") { &EN } else { &DE }
}

pub(crate) fn escape(value: &str) -> String {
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

pub(crate) fn nonce() -> String {
    use base64::Engine;
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 16];
    let _ = SystemRandom::new().fill(&mut bytes);
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn session_token(cookie: Option<&str>) -> Option<String> {
    cookie_value(cookie, SESSION_COOKIE)
}

/// Value of the cookie `wanted` in a `Cookie` header.
pub(crate) fn cookie_value(cookie: Option<&str>, wanted: &str) -> Option<String> {
    cookie?.split(';').find_map(|pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == wanted && !value.is_empty()).then(|| value.to_owned())
    })
}

pub(crate) fn form_value(body: &[u8], key: &str) -> String {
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

/// Portal fonts (SIL OFL 1.1, see assets/home-fonts/LICENSE.md).
const FONTS: [(&str, &[u8]); 5] = [
    (
        "bricolage-latin.woff2",
        include_bytes!("../assets/home-fonts/bricolage-grotesque-400-800-latin.woff2"),
    ),
    (
        "bricolage-latin-ext.woff2",
        include_bytes!("../assets/home-fonts/bricolage-grotesque-400-800-latin-ext.woff2"),
    ),
    (
        "hanken-latin.woff2",
        include_bytes!("../assets/home-fonts/hanken-grotesk-400-700-latin.woff2"),
    ),
    (
        "hanken-latin-ext.woff2",
        include_bytes!("../assets/home-fonts/hanken-grotesk-400-700-latin-ext.woff2"),
    ),
    (
        "plex-mono-latin.woff2",
        include_bytes!("../assets/home-fonts/ibm-plex-mono-400-latin.woff2"),
    ),
];

fn font(name: &str) -> Option<PortalResponse> {
    let (_, data) = FONTS.iter().find(|(file, _)| *file == name)?;
    Some(PortalResponse {
        status: 200,
        content_type: "font/woff2",
        headers: vec![(
            "cache-control",
            "public, max-age=31536000, immutable".to_owned(),
        )],
        body: Bytes::from_static(data),
    })
}

const FONT_FACES: &str = r#"
@font-face{font-family:"Bricolage Grotesque";font-weight:400 800;font-display:swap;src:url(/_justhome/fonts/bricolage-latin-ext.woff2) format("woff2");unicode-range:U+0100-02BA,U+02BD-02C5,U+02C7-02CC,U+02CE-02D7,U+02DD-02FF,U+0304,U+0308,U+0329,U+1D00-1DBF,U+1E00-1E9F,U+1EF2-1EFF,U+2020,U+20A0-20AB,U+20AD-20C4,U+2113,U+2C60-2C7F,U+A720-A7FF}
@font-face{font-family:"Bricolage Grotesque";font-weight:400 800;font-display:swap;src:url(/_justhome/fonts/bricolage-latin.woff2) format("woff2");unicode-range:U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD}
@font-face{font-family:"Hanken Grotesk";font-weight:400 700;font-display:swap;src:url(/_justhome/fonts/hanken-latin-ext.woff2) format("woff2");unicode-range:U+0100-02BA,U+02BD-02C5,U+02C7-02CC,U+02CE-02D7,U+02DD-02FF,U+0304,U+0308,U+0329,U+1D00-1DBF,U+1E00-1E9F,U+1EF2-1EFF,U+2020,U+20A0-20AB,U+20AD-20C4,U+2113,U+2C60-2C7F,U+A720-A7FF}
@font-face{font-family:"Hanken Grotesk";font-weight:400 700;font-display:swap;src:url(/_justhome/fonts/hanken-latin.woff2) format("woff2");unicode-range:U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD}
@font-face{font-family:"IBM Plex Mono";font-weight:400;font-display:swap;src:url(/_justhome/fonts/plex-mono-latin.woff2) format("woff2")}
"#;

const CSS: &str = r#"
:root{--bg:#091a19;--panel:#0c2321;--plate:#10302d;--plate-hi:#143a37;--text:#e7ece9;--muted:#9fb2ad;--faint:#7d938e;--line:color-mix(in srgb,#e7ece9 11%,transparent);--line-strong:color-mix(in srgb,#e7ece9 22%,transparent);--signal:#37a97e;--signal-hi:#4cc193;--danger:#e0695f;--focus:color-mix(in srgb,#4cc193 70%,transparent);--display:"Bricolage Grotesque","Hanken Grotesk",system-ui,sans-serif;--body:"Hanken Grotesk",system-ui,-apple-system,"Segoe UI",sans-serif;--mono:"IBM Plex Mono",ui-monospace,Consolas,monospace;color-scheme:dark light}
@media (prefers-color-scheme:light){:root{--bg:#eef2f0;--panel:#e2e9e6;--plate:#fff;--plate-hi:#f2f7f5;--text:#0f2b2a;--muted:#4f6260;--faint:#5f716f;--line:color-mix(in srgb,#0f2b2a 11%,transparent);--line-strong:color-mix(in srgb,#0f2b2a 22%,transparent);--signal:#1c8c66;--signal-hi:#156b4e;--danger:#b23f37;--focus:color-mix(in srgb,#1c8c66 60%,transparent)}}
*{box-sizing:border-box;margin:0}
html{background:var(--bg);color:var(--text);-webkit-text-size-adjust:100%;scrollbar-color:var(--line-strong) var(--bg)}
body{font-family:var(--body);font-size:16px;line-height:1.45;min-height:100vh}
::selection{background:color-mix(in srgb,var(--signal) 45%,transparent);color:var(--text)}
a{color:inherit;text-decoration:none}
:focus-visible{outline:2px solid var(--focus);outline-offset:3px;border-radius:8px}
button{font:inherit;color:inherit}
.page{max-width:1320px;margin:0 auto;padding:48px 48px 40px;display:grid;grid-template-columns:minmax(300px,380px) 1fr;gap:56px;align-items:start}
.sign{position:sticky;top:48px;display:flex;flex-direction:column;min-height:calc(100vh - 96px)}
.host{display:flex;align-items:center;gap:10px;font-family:var(--mono);font-size:13px;color:var(--muted);min-width:0;overflow-wrap:anywhere}
.host svg{width:18px;height:18px;flex:none;color:var(--signal-hi);fill:none;stroke:currentColor;stroke-width:1.8;stroke-linecap:round;stroke-linejoin:round}
h1{font-family:var(--display);font-weight:800;font-size:clamp(44px,2rem + 2.6vw,76px);line-height:.95;letter-spacing:-.035em;margin-top:22px;text-wrap:balance;overflow-wrap:anywhere}
.hello{margin-top:22px;font-size:20px;line-height:1.4;max-width:30ch;text-wrap:pretty}
.hello b{font-weight:600}
.hello .bad{color:var(--danger)}
.find{margin-top:28px}
.search{position:relative;display:flex;align-items:center}
.search svg{position:absolute;left:16px;width:19px;height:19px;color:var(--muted);pointer-events:none;fill:none;stroke:currentColor;stroke-width:1.8;stroke-linecap:round}
.search input{width:100%;height:52px;border-radius:14px;border:1px solid var(--line-strong);background:var(--panel);color:var(--text);font:inherit;font-size:16px;padding:0 16px 0 46px;caret-color:var(--signal-hi)}
.search input::placeholder{color:var(--faint)}
.search input:focus{outline:none;border-color:var(--signal);box-shadow:0 0 0 3px color-mix(in srgb,var(--signal) 25%,transparent)}
.tip{margin-top:10px;font-size:13.5px;color:var(--muted)}
.tip kbd{font-family:var(--mono);font-size:12px;border:1px solid var(--line-strong);border-radius:5px;padding:0 6px;color:var(--text)}
.key{margin-top:36px;display:flex;flex-direction:column;gap:10px;font-size:14px;color:var(--muted)}
.key div{display:flex;align-items:center;gap:12px}
.bell.s{width:34px;height:34px;border-width:1.5px}
.bell.s b{font-size:11px}
.bell.s.down{border-color:var(--danger);background:none}
.bell.s.down b{color:var(--danger)}
.bell.s.unknown{border:1.5px dashed var(--faint);background:none}
.bell.s.unknown b{color:var(--muted)}
.who{margin-top:auto;padding-top:32px;display:flex;align-items:center;gap:12px}
.av{width:38px;height:38px;border-radius:50%;display:grid;place-items:center;background:rgba(168,144,230,.2);color:#c7b6f2;font-family:var(--display);font-weight:700;flex:none}
.who .me{flex:1;min-width:0;line-height:1.3}
.who .me b{display:block;font-weight:600;font-size:15px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.who .me span{font-size:13px;color:var(--muted)}
.out{height:36px;padding:0 14px;border-radius:10px;border:1px solid var(--line-strong);background:transparent;cursor:pointer;font-size:14px;font-weight:500}
.out:hover{background:var(--plate)}
.made{margin-top:18px;font-size:12.5px;color:var(--faint)}
.board{border-radius:22px;background:var(--panel);border:1px solid var(--line);padding:10px;box-shadow:0 30px 60px -30px rgba(0,0,0,.55)}
.floor{display:grid;grid-template-columns:150px 1fr;gap:10px}
.floor.bare{grid-template-columns:1fr}
.floor+.floor{margin-top:10px;padding-top:10px;border-top:1px solid var(--line)}
.floor h2{font-family:var(--display);font-weight:600;font-size:19px;letter-spacing:-.01em;padding:18px 12px 0 14px;line-height:1.2;overflow-wrap:anywhere}
.floor h2 small{display:block;margin-top:4px;font-family:var(--body);font-weight:400;font-size:13px;color:var(--muted);letter-spacing:0}
.plates{display:flex;flex-direction:column;gap:2px;border-radius:14px;overflow:hidden}
.plate{display:grid;grid-template-columns:44px minmax(0,1fr) auto 52px;align-items:center;gap:16px;padding:12px 14px;min-height:76px;background:var(--plate);transition:background .25s cubic-bezier(.2,.8,.2,1)}
.plate:hover,.plate.sel{background:var(--plate-hi)}
.plate:focus-visible{outline-offset:-2px;border-radius:14px}
.ic{width:44px;height:44px;border-radius:12px;display:grid;place-items:center;overflow:hidden}
.ic svg{width:22px;height:22px}
.ic svg.st{fill:none;stroke:currentColor;stroke-width:1.7;stroke-linecap:round;stroke-linejoin:round}
.ic svg.br{fill:currentColor;width:21px;height:21px}
.ic img{width:100%;height:100%;object-fit:cover}
.ic .le{font-family:var(--display);font-weight:700;font-size:20px}
.ic .em{font-size:22px;line-height:1}
.c-green{background:rgba(55,169,126,.2);color:#6fd3a8}.c-blue{background:rgba(107,176,234,.2);color:#9fcdf3}.c-violet{background:rgba(168,144,230,.2);color:#c7b6f2}.c-amber{background:rgba(230,165,50,.2);color:#f0c56f}.c-rose{background:rgba(224,105,95,.2);color:#f09a92}.c-slate{background:rgba(159,178,173,.16);color:#c9d6d2}
@media (prefers-color-scheme:light){.av{color:#5e45a6}.c-green{color:#16704f}.c-blue{color:#255d93}.c-violet{color:#5e45a6}.c-amber{color:#8a5a08}.c-rose{color:#a63a32}.c-slate{color:#43514f}}
.name{min-width:0}
.name b{display:block;font-family:var(--display);font-weight:600;font-size:21px;letter-spacing:-.012em;line-height:1.2;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.name span{display:block;font-size:14.5px;color:var(--muted);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.url{font-family:var(--mono);font-size:12.5px;color:var(--faint);white-space:nowrap;max-width:24ch;overflow:hidden;text-overflow:ellipsis}
.bell{width:52px;height:52px;border-radius:50%;display:grid;place-items:center;align-content:center;border:2px solid var(--signal);background:radial-gradient(circle at 50% 40%,color-mix(in srgb,var(--signal) 26%,transparent),transparent 70%);font-family:var(--mono);font-variant-numeric:tabular-nums;line-height:1;transition:transform .25s cubic-bezier(.2,.8,.2,1)}
.bell b{font-size:15px;font-weight:500}
.bell small{font-size:11px;color:var(--muted);margin-top:2px}
.plate:hover .bell,.plate.sel .bell{transform:scale(1.06)}
.down .bell{border-color:var(--danger);background:radial-gradient(circle at 50% 40%,color-mix(in srgb,var(--danger) 22%,transparent),transparent 70%)}
.down .bell b{font-size:12.5px;color:var(--danger)}
.down .name span{color:var(--danger)}
.down .ic{filter:grayscale(1);opacity:.55}
.unknown .bell{border:2px dashed var(--faint);background:none}
.unknown .bell b{font-size:12px;color:var(--muted)}
.plate.hide{display:none}
.floor[hidden]{display:none}
.none{display:none;padding:28px 22px;color:var(--muted)}
.none.show{display:block}
.empty{padding:36px 24px;color:var(--muted);text-align:center}
.sr{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0);white-space:nowrap}
.login{min-height:100vh;display:grid;place-items:center;padding:32px 16px}
.card{width:100%;max-width:400px}
.card h1{font-size:clamp(40px,8vw,56px);margin-top:18px}
.card .lead{margin-top:14px;color:var(--muted);font-size:16px}
.card form{margin-top:28px;display:flex;flex-direction:column;gap:6px}
.card label{font-size:14px;color:var(--muted);margin-top:12px}
.card input{height:48px;border-radius:12px;border:1px solid var(--line-strong);background:var(--panel);color:var(--text);font:inherit;padding:0 14px}
.card input:focus{outline:none;border-color:var(--signal);box-shadow:0 0 0 3px color-mix(in srgb,var(--signal) 25%,transparent)}
.card .hint{font-size:12.5px;color:var(--faint)}
.card .err{margin-top:20px;border:1px solid color-mix(in srgb,var(--danger) 45%,transparent);background:color-mix(in srgb,var(--danger) 12%,transparent);color:var(--danger);border-radius:12px;padding:12px 14px;font-size:14.5px}
.card .go{margin-top:22px;height:50px;border:0;border-radius:12px;background:var(--signal);color:#06201a;font-weight:600;font-size:16px;cursor:pointer}
.card .go:hover{background:var(--signal-hi)}
@media (max-width:1100px){.url{display:none}.plate{grid-template-columns:44px minmax(0,1fr) 52px}}
@media (max-width:860px){.page{grid-template-columns:1fr;gap:28px;padding:20px 16px 28px}.sign{position:static;min-height:0;display:grid;grid-template-columns:1fr auto;align-items:center}.sign>*:not(.host):not(.who){grid-column:1/-1}.host{grid-column:1;grid-row:1}.who{grid-column:2;grid-row:1;gap:10px;margin:0;padding:0}.who .me b{display:none}.av{width:34px;height:34px}.out{height:34px;padding:0 12px}.key,.tip,.made{display:none}h1{margin-top:14px;font-size:44px}.hello{margin-top:12px;font-size:17px;max-width:none}.find{margin-top:18px}.board{border-radius:18px;padding:6px}.floor{grid-template-columns:1fr;gap:0}.floor+.floor{margin-top:6px;padding-top:6px}.floor h2{padding:12px 10px 10px;display:flex;align-items:baseline;gap:8px;font-size:17px}.floor h2 small{display:inline;margin:0}.plate{grid-template-columns:40px minmax(0,1fr) 46px;gap:12px;padding:10px 10px 10px 12px;min-height:68px}.ic{width:40px;height:40px}.name b{font-size:18px}.name span{font-size:13.5px}.bell{width:46px;height:46px}.bell b{font-size:14px}}
@media (max-width:860px){.who .me span{display:none}.who:not(:has(form)) .me span{display:inline}}
@media (prefers-reduced-motion:reduce){*{transition:none!important}}
"#;

const ICON_LOCK: &str = "<path d=\"M5 12.5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2zM8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5\"/>";

fn html_page(lang: &str, title: &str, nonce: &str, body: &str, script: &str) -> String {
    format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<meta name=\"robots\" content=\"noindex\"><meta name=\"color-scheme\" content=\"dark light\"><title>{title}</title>\
<style nonce=\"{nonce}\">{FONT_FACES}{CSS}</style></head><body>{body}\
<script nonce=\"{nonce}\">{script}</script></body></html>"
    )
}

const GLASS_CSS: &str = include_str!("../assets/home-glass/glass.css");
pub(crate) const GLASS_JS: &str = include_str!("../assets/home-glass/glass.js");

/// Where the glass page gets its script: inline with a nonce (portal) or as a
/// same-origin file (admin designer, whose CSP has no nonce).
enum GlassScript<'a> {
    Inline(&'a str),
    External(&'a str),
}

fn script_json(value: &serde_json::Value) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "{}".to_owned())
        .replace('<', r"\u003c")
}

fn symbol_map() -> serde_json::Map<String, serde_json::Value> {
    SYMBOLS
        .iter()
        .map(|(id, _, svg)| ((*id).to_owned(), serde_json::Value::from(*svg)))
        .collect()
}

/// Plain links for browsers without JavaScript.
fn noscript_links(portal: &HomePortal) -> String {
    let mut out = String::from("<ul class=\"nos\">");
    for entry in portal.sections.iter().flat_map(|s| &s.entries) {
        out.push_str(&format!(
            "<li><a href=\"{}\" rel=\"noopener noreferrer\">{}</a></li>",
            escape(&entry.url),
            escape(&entry.title)
        ));
    }
    out.push_str("</ul>");
    out
}

fn glass_page(
    lang: &str,
    portal: &HomePortal,
    fonts: &str,
    script: GlassScript<'_>,
    data: &serde_json::Value,
) -> String {
    let faces = FONT_FACES.replace("/_justhome/fonts/", fonts);
    let (nonce_attr, script_tag) = match script {
        GlassScript::Inline(nonce) => (
            format!(" nonce=\"{nonce}\""),
            format!("<script nonce=\"{nonce}\">{GLASS_JS}</script>"),
        ),
        GlassScript::External(src) => (String::new(), format!("<script src=\"{src}\"></script>")),
    };
    format!(
        "<!doctype html><html lang=\"{lang}\" data-theme=\"light\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1,viewport-fit=cover\">\
<meta name=\"robots\" content=\"noindex\"><meta name=\"color-scheme\" content=\"light dark\">\
<title>{title}</title><style{nonce_attr}>{faces}{GLASS_CSS}</style></head>\
<body><div id=\"bg\" aria-hidden=\"true\"></div><div id=\"app\"></div><noscript>{links}</noscript>\
<script type=\"application/json\" id=\"jh-data\">{json}</script>{script_tag}</body></html>",
        title = escape(&portal.name),
        links = noscript_links(portal),
        json = script_json(data),
    )
}

/// Reachability of the checked entries of one portal.
fn portal_statuses(
    portal: &HomePortal,
    all: &HashMap<String, EntryStatus>,
) -> HashMap<String, EntryStatus> {
    if !portal.style.checks {
        return HashMap::new();
    }
    portal
        .sections
        .iter()
        .flat_map(|s| s.entries.iter())
        .filter(|e| e.check)
        .filter_map(|e| all.get(&e.id).map(|s| (e.id.clone(), *s)))
        .collect()
}

fn render_portal(
    portal: &HomePortal,
    user: Option<&str>,
    statuses: &HashMap<String, EntryStatus>,
    labels: &Labels,
    nonce: &str,
) -> String {
    let mut public = portal.clone();
    public.users.clear();
    let data = serde_json::json!({
        "mode": "view",
        "lang": labels.lang,
        "user": user,
        "portal": public,
        "statuses": portal_statuses(portal, statuses),
        "symbols": symbol_map(),
        "statusUrl": "status.json",
    });
    glass_page(
        labels.lang,
        portal,
        "/_justhome/fonts/",
        GlassScript::Inline(nonce),
        &data,
    )
}

fn render_login(
    portal: &HomePortal,
    labels: &Labels,
    nonce: &str,
    username: &str,
    error: Option<&str>,
) -> String {
    login_page(
        &LoginPage {
            host: &portal.host,
            name: &portal.name,
            lead: labels.login_lead,
            hidden: &[],
        },
        labels,
        nonce,
        username,
        error,
    )
}

/// What a login page shows besides the form.
pub(crate) struct LoginPage<'a> {
    pub(crate) host: &'a str,
    pub(crate) name: &'a str,
    pub(crate) lead: &'static str,
    /// Hidden form fields (name, value).
    pub(crate) hidden: &'a [(&'a str, &'a str)],
}

/// Login page posting to `login` next to the current path.
pub(crate) fn login_page(
    page: &LoginPage<'_>,
    labels: &Labels,
    nonce: &str,
    username: &str,
    error: Option<&str>,
) -> String {
    let error = error
        .map(|e| format!("<p class=\"err\" role=\"alert\">{}</p>", escape(e)))
        .unwrap_or_default();
    let hidden: String = page
        .hidden
        .iter()
        .map(|(name, value)| {
            format!(
                "<input type=\"hidden\" name=\"{}\" value=\"{}\">",
                escape(name),
                escape(value)
            )
        })
        .collect();
    let body = format!(
        "<main class=\"login\"><div class=\"card\"><div class=\"host\"><svg viewBox=\"0 0 24 24\" aria-hidden=\"true\">{ICON_LOCK}</svg>{host}</div>\
<h1>{name}</h1><p class=\"lead\">{lead}</p>{error}\
<form method=\"post\" action=\"login\">{hidden}\
<label for=\"u\">{user_label}</label><input id=\"u\" name=\"username\" autocomplete=\"username\" required value=\"{username}\">\
<label for=\"p\">{pw_label}</label><input id=\"p\" name=\"password\" type=\"password\" autocomplete=\"current-password\" required>\
<label for=\"c\">{code_label}</label><input id=\"c\" name=\"code\" inputmode=\"numeric\" autocomplete=\"one-time-code\"><p class=\"hint\">{code_hint}</p>\
<button class=\"go\" type=\"submit\">{submit}</button></form></div></main>",
        host = escape(page.host),
        name = escape(page.name),
        lead = page.lead,
        user_label = labels.username,
        username = escape(username),
        pw_label = labels.password,
        code_label = labels.code,
        code_hint = labels.code_hint,
        submit = labels.sign_in,
    );
    html_page(
        labels.lang,
        &format!("{} · {}", labels.login_title, escape(page.name)),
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
                "default-src 'none'; style-src 'nonce-{nonce}'; script-src 'nonce-{nonce}'; img-src data: blob:; font-src 'self'; connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'"
            ),
        ),
        ("x-content-type-options", "nosniff".to_owned()),
        ("referrer-policy", "same-origin".to_owned()),
        ("cache-control", "no-store".to_owned()),
    ]
}

pub(crate) fn html(status: u16, nonce: &str, page: String) -> PortalResponse {
    PortalResponse {
        status,
        content_type: "text/html; charset=utf-8",
        headers: security_headers(nonce),
        body: Bytes::from(page),
    }
}

pub(crate) fn redirect(location: &str, cookie: Option<String>) -> PortalResponse {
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

pub(crate) fn plain(status: u16, text: &'static str) -> PortalResponse {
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
        let portal = table
            .by_host
            .get(&request.host)
            .or_else(|| {
                table
                    .by_custom
                    .get(&request.host)
                    .and_then(|h| table.by_host.get(h))
            })
            .cloned();
        let Some(portal) = portal else {
            return plain(404, "not found");
        };
        let is_custom = portal.custom_domain.as_deref() == Some(request.host.as_str());
        // HTTPS on: every plain HTTP request moves over (no login over HTTP),
        // once a certificate exists.
        if !request.https
            && (portal.local_tls && self.local_config(&request.host).is_some()
                || is_custom && self.custom_config(&request.host).is_some())
        {
            let query = if request.query.is_empty() {
                String::new()
            } else {
                format!("?{}", request.query)
            };
            return redirect(&format!("https://{}{}{query}", request.host, request.path), None);
        }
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
                let page =
                    render_portal(&portal, user.as_deref(), &self.statuses(), labels, &nonce);
                html(200, &nonce, page)
            }
            ("GET" | "HEAD", path) if path.starts_with("/_justhome/fonts/") => {
                font(&path["/_justhome/fonts/".len()..])
                    .unwrap_or_else(|| plain(404, labels.not_found))
            }
            ("GET", "/status.json") => {
                if protected && user.is_none() {
                    return plain(401, "unauthorized");
                }
                let mine = portal_statuses(&portal, &self.statuses());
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
            // At most once a minute (rotating clients would flood the area).
            static LAST_LOCK_MS: std::sync::atomic::AtomicU64 =
                std::sync::atomic::AtomicU64::new(0);
            let now = justdns_journal::now_ms();
            let last = LAST_LOCK_MS.load(std::sync::atomic::Ordering::Relaxed);
            if now.saturating_sub(last) >= 60_000 {
                LAST_LOCK_MS.store(now, std::sync::atomic::Ordering::Relaxed);
                justdns_journal::warn(justdns_journal::Area::Home, "login-locked")
                    .detail(format!("portal login locked for {}", request.client))
                    .record();
                let _ = self.audit.record(
                    AuditEntry::failure("system", "home.login.throttled")
                        .target(username.as_str())
                        .detail("portal login locked"),
                );
            }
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
        table.active && (table.by_host.contains_key(host) || table.by_custom.contains_key(host))
    }

    fn serve(
        &self,
        request: PortalRequest,
    ) -> Pin<Box<dyn Future<Output = PortalResponse> + Send + '_>> {
        Box::pin(self.handle(request))
    }

    fn tls_config(&self, sni: &str) -> Option<Arc<rustls::ServerConfig>> {
        self.local_config(sni).or_else(|| self.custom_config(sni))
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

pub(crate) fn view(state: &AppState) -> HomeView {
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
        server_ipv6: settings.portal.server_ipv6.clone(),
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
    if !state.home.available() || !state.config.get().portal.server_ipv4.trim().is_empty() {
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
        if settings.portal.server_ipv4.trim().is_empty() {
            settings.portal.server_ipv4 = ip.to_string();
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
        settings.portal.server_ipv4 = v4.clone();
        settings.portal.server_ipv6 = v6.clone();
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

/// Whether a JustPort entry (on or off) owns `host`.
fn justport_uses(state: &AppState, host: &str) -> bool {
    state
        .port
        .snapshot()
        .iter()
        .any(|entry| super::justport::host_of(&entry.name) == host)
}

/// Whether a JustPort entry already uses `domain` as its own domain.
fn justport_uses_domain(state: &AppState, domain: &str) -> bool {
    state
        .port
        .snapshot()
        .iter()
        .any(|entry| entry.public_name.as_deref() == Some(domain))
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
                    others.iter().any(|p| p.host == host)
                        || state.home.rewriter.has_manual(host)
                        || justport_uses(state, host)
                }),
            };
        }
        // Custom domain without cert: trigger JustACME order.
        if body.custom_domain.is_some() && body.cert.is_empty() {
            body.cert.acme_order_id = Some("check".to_owned());
        }
        let portal = match normalize_portal(&body, &others) {
            Ok(portal) => portal,
            Err(message) => {
                outcome = Err((StatusCode::UNPROCESSABLE_ENTITY, message));
                return;
            }
        };
        let renamed = index.is_none_or(|i| portals[i].host != portal.host);
        if renamed && justport_uses(state, &portal.host) {
            outcome = Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                "this address is already used by JustPort".to_owned(),
            ));
            return;
        }
        if let Some(domain) = &portal.custom_domain {
            let old_domain = index.and_then(|i| portals[i].custom_domain.as_deref());
            if old_domain != Some(domain.as_str()) {
                if others.iter().any(|p| p.custom_domain.as_deref() == Some(domain.as_str())) {
                    outcome = Err((
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "this custom domain is already used by another portal".to_owned(),
                    ));
                    return;
                }
                if justport_uses_domain(state, domain) {
                    outcome = Err((
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "this domain is already used by JustPort".to_owned(),
                    ));
                    return;
                }
                if state.home.rewriter.has_manual(domain) {
                    outcome = Err((
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "this domain already has a manual rewrite".to_owned(),
                    ));
                    return;
                }
            }
        }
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
        if next.iter().map(|p| p.style.photo.len()).sum::<usize>() > MAX_PHOTO_TOTAL {
            outcome = Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "background photos use more than {} KB in total",
                    MAX_PHOTO_TOTAL / 1024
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

/// HTTPS switched on: CA (main node) and the portal's leaf before the answer.
async fn tend_ca(state: &AppState, portal: &HomePortal) {
    if !portal.local_tls {
        return;
    }
    let state = state.clone();
    let _ = tokio::task::spawn_blocking(move || super::justport::tend_local_ca(&state)).await;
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
            tend_ca(&state, &portal).await;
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
    Json(mut value): Json<serde_json::Value>,
) -> Response {
    if !state.home.available() {
        return not_available();
    }
    if let Some(map) = value.as_object_mut()
        && map.get("localTls").is_some_and(serde_json::Value::is_null)
    {
        map.remove("localTls");
    }
    let sent_tls = value.get("localTls").is_some();
    let sent_domain = value.get("customDomain").is_some();
    let mut body: HomePortal = match serde_json::from_value(value) {
        Ok(body) => body,
        Err(e) => return unprocessable(e.to_string()),
    };
    // Older dashboards send no localTls: keep the stored switch.
    if !sent_tls {
        body.local_tls = state
            .config
            .get()
            .home
            .portals
            .iter()
            .any(|p| p.id == id && p.local_tls);
    }
    // Older dashboards send no customDomain/cert: keep stored values.
    if !sent_domain {
        if let Some(stored) = state.config.get().home.portals.iter().find(|p| p.id == id) {
            body.custom_domain.clone_from(&stored.custom_domain);
            body.cert = stored.cert.clone();
        }
    }
    match save_portal(&state, Some(&id), body) {
        Ok(portal) => {
            record(
                &state,
                AuditEntry::success(&identity.username, "home.update")
                    .target(&portal.id)
                    .detail(&portal.host),
            );
            tend_ca(&state, &portal).await;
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
    Json(suggestions(&state))
}

fn suggestions(state: &AppState) -> Vec<Suggestion> {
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
    state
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
        .collect()
}

/// `GET /api/home/portals/{id}/designer`: the glass page in edit mode (admin).
pub(crate) async fn designer(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    headers: axum::http::HeaderMap,
) -> Response {
    if !state.home.available() {
        return not_available();
    }
    let settings = state.config.get();
    let Some(portal) = settings.home.portals.iter().find(|p| p.id == id) else {
        return error(StatusCode::NOT_FOUND, "unknown portal");
    };
    let labels = labels(
        headers
            .get(axum::http::header::ACCEPT_LANGUAGE)
            .and_then(|v| v.to_str().ok()),
    );
    let data = serde_json::json!({
        "mode": "edit",
        "lang": labels.lang,
        "user": identity.username,
        "portal": portal,
        "statuses": state.home.statuses(),
        "symbols": symbol_map(),
        "suggestions": suggestions(&state),
        "statusUrl": "/api/home/status",
        "saveUrl": format!("/api/home/portals/{}", portal.id),
        "backUrl": "/justhome",
    });
    let page = glass_page(
        labels.lang,
        portal,
        "/api/home/fonts/",
        GlassScript::External("/api/home/glass.js"),
        &data,
    );
    (
        [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
        page,
    )
        .into_response()
}

/// `GET /api/home/glass.js`
pub(crate) async fn glass_script() -> Response {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "text/javascript; charset=utf-8",
        )],
        GLASS_JS,
    )
        .into_response()
}

/// `GET /api/home/fonts/{name}`
pub(crate) async fn get_font(Path(name): Path<String>) -> Response {
    match font(&name) {
        Some(found) => (
            [
                (axum::http::header::CONTENT_TYPE, "font/woff2"),
                (
                    axum::http::header::CACHE_CONTROL,
                    "public, max-age=31536000, immutable",
                ),
            ],
            found.body,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_pages_keep_origin_on_post() {
        let headers = security_headers("n");
        let policy = headers.iter().find(|(name, _)| *name == "referrer-policy");
        assert_eq!(policy.map(|(_, v)| v.as_str()), Some("same-origin"));
    }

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
    fn layout_stays_inside_the_grid() {
        let lay = |x, y, w| Some(HomeLayout { x, y, w });
        let mut p = portal("home");
        assert_eq!(normalize_portal(&p, &[]).unwrap().sections[0].layout, None);
        p.sections[0].layout = lay(11, 99_999, 1);
        let out = normalize_portal(&p, &[]).unwrap().sections[0].layout;
        assert_eq!(out, lay(9, 20_000, 3));
        p.sections[0].layout = lay(4, 30, 40);
        let out = normalize_portal(&p, &[]).unwrap().sections[0].layout;
        assert_eq!(out, lay(0, 30, 12));
    }

    #[test]
    fn section_without_layout_still_reads() {
        let json = r#"{"id":"a","title":"T","entries":[]}"#;
        let s: HomeSection = serde_json::from_str(json).unwrap();
        assert_eq!(s.layout, None);
        assert!(!serde_json::to_string(&s).unwrap().contains("layout"));
    }

    #[test]
    fn normalize_assigns_ids_and_cleans_host() {
        let p = normalize_portal(&portal(" Home.JustDNS. "), &[]).unwrap();
        assert_eq!(p.host, "home.justdns");
        assert!(p.id.starts_with("portal-"));
        assert!(p.sections[0].id.starts_with("section-"));
        assert!(p.sections[0].entries[0].id.starts_with("entry-"));
        // Ids survive a second save.
        let again = normalize_portal(&p, &[]).unwrap();
        assert_eq!(again.sections[0].entries[0].id, p.sections[0].entries[0].id);
    }

    #[test]
    fn auto_host_starts_with_home_lan_and_stays_unique() {
        assert_eq!(auto_host("Familie", |_| false), "home.justdns");
        assert_eq!(
            auto_host("Für Kinder", |h| h == "home.justdns"),
            "fuer-kinder.justdns"
        );
        assert_eq!(
            auto_host("Admins", |h| h == "home.justdns" || h == "admins.justdns"),
            "admins-2.justdns"
        );
        assert_eq!(auto_host("!!!", |h| h == "home.justdns"), "portal.justdns");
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
    fn migrate_moves_old_addresses_to_justdns() {
        let mut portals = vec![
            portal("home.lan"),
            portal("home.justdns"),
            portal("gaeste-wohnung.home.lan"),
        ];
        assert!(migrate_hosts(&mut portals));
        let hosts: Vec<&str> = portals.iter().map(|p| p.host.as_str()).collect();
        assert_eq!(
            hosts,
            ["home-2.justdns", "home.justdns", "gaeste-wohnung.justdns"]
        );
        assert!(!migrate_hosts(&mut portals));
    }

    #[test]
    fn fonts_are_served_and_unknown_names_are_not() {
        let hit = font("hanken-latin.woff2").expect("font");
        assert_eq!(hit.content_type, "font/woff2");
        assert!(hit.body.len() > 1000);
        assert!(font("../home.rs").is_none());
        assert!(font("nope.woff2").is_none());
    }

    #[test]
    fn style_and_dock_are_cleaned() {
        let mut p = portal("home");
        let first = p.sections[0].entries[0].id.clone();
        p.dock = vec![first.clone(), "gone".into(), first.clone()];
        p.style = HomeStyle {
            background: "mars".into(),
            photo: String::new(),
            blur: 200,
            opacity: 5,
            theme: "neon".into(),
            checks: true,
        };
        let out = normalize_portal(&p, &[]).unwrap();
        assert_eq!(out.dock, vec![out.sections[0].entries[0].id.clone()]);
        assert_eq!(out.style.background, "berge");
        assert_eq!(out.style.blur, 48);
        assert_eq!(out.style.opacity, 20);
        assert_eq!(out.style.theme, "auto");

        p.dock.clear();
        p.style = HomeStyle {
            background: "foto".into(),
            ..HomeStyle::default()
        };
        assert_eq!(normalize_portal(&p, &[]).unwrap().style.background, "berge");
        p.style.photo = "data:text/html;base64,PGI+".into();
        assert!(normalize_portal(&p, &[]).is_err());
    }

    #[test]
    fn page_checks_off_hides_statuses() {
        let mut p = normalize_portal(&portal("home"), &[]).unwrap();
        let id = p.sections[0].entries[0].id.clone();
        let all = HashMap::from([(
            id.clone(),
            EntryStatus {
                state: CheckState::Down,
                latency_ms: None,
                checked_at: Some(1),
                since: Some(1),
            },
        )]);
        assert!(portal_statuses(&p, &all).contains_key(&id));
        p.style.checks = false;
        assert!(portal_statuses(&p, &all).is_empty());
        // Older configs without the field keep checking.
        let old: HomeStyle = serde_json::from_str(r#"{"background":"see"}"#).unwrap();
        assert!(old.checks);
    }

    #[test]
    fn normalize_adds_missing_scheme() {
        let mut p = portal("home");
        p.sections[0].entries[0].url = "jellyfin.lan:8096".to_owned();
        let p = normalize_portal(&p, &[]).unwrap();
        assert_eq!(p.sections[0].entries[0].url, "http://jellyfin.lan:8096");
    }

    #[test]
    fn normalize_rejects_bad_input() {
        let existing = normalize_portal(&portal("home"), &[]).unwrap();
        assert!(normalize_portal(&portal("home"), &[existing]).is_err());
        assert!(normalize_portal(&portal("192.168.1.5"), &[]).is_err());
        assert!(normalize_portal(&portal("bad_host"), &[]).is_err());
        assert!(
            normalize_portal(&portal("home.lan"), &[]).is_err(),
            "only .justdns"
        );
        assert!(normalize_portal(&portal("-x"), &[]).is_err());
        let mut p = portal("a");
        p.sections[0].entries[0].url = "javascript:alert(1)".to_owned();
        assert!(normalize_portal(&p, &[]).is_err());
        let mut p = portal("a");
        p.sections[0].entries[0].icon = HomeIcon {
            kind: "image".to_owned(),
            name: String::new(),
            value: "data:image/svg+xml;base64,PHN2Zz4=".to_owned(),
            color: "green".to_owned(),
        };
        assert!(normalize_portal(&p, &[]).is_err());
        let mut p = portal("a");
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
        let mut p = normalize_portal(&portal("home"), &[]).unwrap();
        p.name = "<b>x</b>".to_owned();
        p.sections[0].entries[0].title = "\"><script>".to_owned();
        p.sections[0].entries[0].description = "</script><script>alert(1)</script>".to_owned();
        p.users = vec!["anna".to_owned()];
        let page = render_portal(&p, None, &HashMap::new(), &DE, "n");
        assert!(!page.contains("<b>x</b>"));
        assert!(!page.contains("\"><script>"));
        assert!(!page.contains("</script><script>alert"));
        assert!(page.contains("&lt;b&gt;x&lt;/b&gt;"));
        assert!(!page.contains("anna"));
        assert!(page.contains("<script nonce=\"n\">"));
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
