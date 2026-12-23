// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Seitenanalyse: records one device's queries for up to two minutes, in memory
//! only, and turns them into a per-domain waterfall.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use justdns_clients::{ClientResolver, ClientStore};
use justdns_dns::observer::{AnswerSource, BlockStage, QueryRecord};
use justdns_geoip::GeoDb;
use serde::{Deserialize, Serialize};

use crate::{AppState, Identity, record};

/// Longest capture.
pub const MAX_SECONDS: u32 = 120;
/// Shortest capture.
const MIN_SECONDS: u32 = 10;
/// Stored hits per capture.
const MAX_HITS: usize = 3000;
/// Same name again after this gap counts as a new lookup.
const RETRY_GAP_MS: u64 = 1000;
/// Finished capture is dropped after this.
const KEEP_MS: u64 = 30 * 60 * 1000;

/// OS and browser background traffic, matched as suffix.
const BACKGROUND: &[&str] = &[
    "ocsp.digicert.com",
    "ocsp.pki.goog",
    "ocsp.sectigo.com",
    "ocsp.globalsign.com",
    "ocsp.apple.com",
    "o.lencr.org",
    "crl.microsoft.com",
    "data.microsoft.com",
    "msftconnecttest.com",
    "msftncsi.com",
    "windowsupdate.com",
    "update.microsoft.com",
    "push.apple.com",
    "time.apple.com",
    "time.windows.com",
    "pool.ntp.org",
    "connectivitycheck.gstatic.com",
    "safebrowsing.googleapis.com",
    "update.googleapis.com",
    "detectportal.firefox.com",
    "firefox.settings.services.mozilla.com",
    "edge.microsoft.com",
    "smartscreen.microsoft.com",
];

/// Company for well-known roots outside the tracker catalogue.
const OWNERS: &[(&str, &str)] = &[
    ("google.com", "Google"),
    ("google.de", "Google"),
    ("google.at", "Google"),
    ("gstatic.com", "Google"),
    ("googleapis.com", "Google"),
    ("googleusercontent.com", "Google"),
    ("googlevideo.com", "Google"),
    ("youtube.com", "Google"),
    ("ytimg.com", "Google"),
    ("ggpht.com", "Google"),
    ("facebook.com", "Meta"),
    ("fbcdn.net", "Meta"),
    ("instagram.com", "Meta"),
    ("cdninstagram.com", "Meta"),
    ("whatsapp.net", "Meta"),
    ("microsoft.com", "Microsoft"),
    ("live.com", "Microsoft"),
    ("msn.com", "Microsoft"),
    ("bing.com", "Microsoft"),
    ("azureedge.net", "Microsoft"),
    ("apple.com", "Apple"),
    ("icloud.com", "Apple"),
    ("mzstatic.com", "Apple"),
    ("amazon.com", "Amazon"),
    ("amazonaws.com", "Amazon"),
    ("cloudfront.net", "Amazon"),
    ("media-amazon.com", "Amazon"),
    ("akamaihd.net", "Akamai"),
    ("akamaized.net", "Akamai"),
    ("cloudflare.com", "Cloudflare"),
    ("cdnjs.cloudflare.com", "Cloudflare"),
];

/// Catalogue orgs folded into their parent.
const PARENTS: &[(&str, &str)] = &[("Google Analytics", "Google")];

fn company_of(name: &str) -> (String, Option<&'static justdns_filter::Tracker>) {
    let tracker = justdns_filter::classify_tracker(name);
    let root = crate::notify::registrable_root(name);
    let company = match tracker {
        Some(t) => PARENTS
            .iter()
            .find(|(org, _)| *org == t.org)
            .map_or(t.org, |(_, parent)| *parent)
            .to_owned(),
        None => owner(&root).map_or(root, str::to_owned),
    };
    (company, tracker)
}

fn owner(root: &str) -> Option<&'static str> {
    OWNERS
        .iter()
        .find(|(domain, _)| *domain == root)
        .map(|(_, org)| *org)
}

/// One recorded query.
#[derive(Clone)]
struct Hit {
    at_ms: u64,
    name: String,
    source: AnswerSource,
    stage: Option<BlockStage>,
    list: Option<Arc<str>>,
    duration_ms: u32,
    addresses: Vec<IpAddr>,
    response_code: u16,
}

#[derive(Clone)]
struct Session {
    /// Exact address only, never a range.
    client: IpAddr,
    device: Option<String>,
    started_ms: u64,
    until_ms: u64,
    ended_ms: Option<u64>,
    hits: Vec<Hit>,
    dropped: u32,
}

/// The node's single capture slot.
#[derive(Default)]
pub struct PageCapture {
    active: AtomicBool,
    /// Recorded address as key, checked before the lock.
    client: AtomicU64,
    session: Mutex<Option<Session>>,
}

/// Lock-free filter key: v4 as is, v6 folded (collisions only cost a lock).
fn client_key(ip: IpAddr) -> u64 {
    match ip {
        IpAddr::V4(v4) => u64::from(u32::from(v4)),
        IpAddr::V6(v6) => {
            let bits = u128::from(v6);
            (bits as u64) ^ ((bits >> 64) as u64) ^ (1 << 63)
        }
    }
}

static CAPTURE: OnceLock<PageCapture> = OnceLock::new();

/// The process-wide capture, fed by the query observer.
pub fn global() -> &'static PageCapture {
    CAPTURE.get_or_init(PageCapture::default)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

impl PageCapture {
    /// Hot path: one atomic load while idle.
    pub fn offer(&self, record: &QueryRecord) {
        if !self.active.load(Ordering::Relaxed) {
            return;
        }
        self.offer_at(record, now_ms());
    }

    fn offer_at(&self, record: &QueryRecord, now: u64) {
        // Other clients: skip without the lock.
        if self.client.load(Ordering::Relaxed) != client_key(record.client.to_canonical()) {
            return;
        }
        let Ok(mut guard) = self.session.lock() else {
            return;
        };
        let Some(session) = guard.as_mut() else {
            self.active.store(false, Ordering::Relaxed);
            return;
        };
        if session.ended_ms.is_some() || now >= session.until_ms {
            session.ended_ms.get_or_insert(session.until_ms.min(now));
            self.active.store(false, Ordering::Relaxed);
            return;
        }
        if record.client.to_canonical() != session.client {
            return;
        }
        if session.hits.len() >= MAX_HITS {
            session.dropped = session.dropped.saturating_add(1);
            return;
        }
        session.hits.push(Hit {
            at_ms: now,
            name: record.name.trim_end_matches('.').to_ascii_lowercase(),
            source: record.source,
            stage: record.block_stage,
            list: record.block_list.clone(),
            duration_ms: u32::try_from(record.duration.as_millis()).unwrap_or(u32::MAX),
            addresses: record.addresses.clone(),
            response_code: record.response_code,
        });
    }

    fn start(&self, client: IpAddr, device: Option<String>, seconds: u32, now: u64) {
        let seconds = seconds.clamp(MIN_SECONDS, MAX_SECONDS);
        let session = Session {
            client,
            device,
            started_ms: now,
            until_ms: now + u64::from(seconds) * 1000,
            ended_ms: None,
            hits: Vec::new(),
            dropped: 0,
        };
        if let Ok(mut guard) = self.session.lock() {
            *guard = Some(session);
            self.client.store(client_key(client), Ordering::Relaxed);
            self.active.store(true, Ordering::Relaxed);
        }
    }

    fn stop(&self, now: u64) {
        if let Ok(mut guard) = self.session.lock() {
            if let Some(session) = guard.as_mut() {
                session.ended_ms.get_or_insert(now.min(session.until_ms));
            }
            self.active.store(false, Ordering::Relaxed);
        }
    }

    fn view(&self, geo: Option<&GeoDb>, now: u64) -> CaptureView {
        let snapshot = {
            let Ok(mut guard) = self.session.lock() else {
                return CaptureView::idle(now);
            };
            if let Some(session) = guard.as_mut() {
                if session.ended_ms.is_none() && now >= session.until_ms {
                    session.ended_ms = Some(session.until_ms);
                    self.active.store(false, Ordering::Relaxed);
                }
                if session
                    .ended_ms
                    .is_some_and(|ended| now.saturating_sub(ended) > KEEP_MS)
                {
                    *guard = None;
                }
            }
            guard.clone()
        };
        // Built outside the lock, the DNS path keeps going.
        match snapshot {
            Some(session) => build_view(&session, geo, now),
            None => CaptureView::idle(now),
        }
    }
}

/// Start body.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartBody {
    client: String,
    #[serde(default)]
    seconds: Option<u32>,
}

/// Capture state plus the per-domain rows.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureView {
    /// `idle`, `running` or `done`.
    state: &'static str,
    now_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    client: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    device: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    started_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    until_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ended_ms: Option<u64>,
    /// First query of the capture, base for the row offsets.
    #[serde(skip_serializing_if = "Option::is_none")]
    first_ms: Option<u64>,
    queries: usize,
    dropped: u32,
    /// Addresses of the device that asked.
    addresses: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    site: Option<String>,
    /// Company of the site, first group in the waterfall.
    #[serde(skip_serializing_if = "Option::is_none")]
    site_company: Option<String>,
    domains: Vec<DomainRow>,
}

impl CaptureView {
    fn idle(now: u64) -> Self {
        Self {
            state: "idle",
            now_ms: now,
            client: None,
            device: None,
            started_ms: None,
            until_ms: None,
            ended_ms: None,
            first_ms: None,
            queries: 0,
            dropped: 0,
            addresses: Vec::new(),
            site: None,
            site_company: None,
            domains: Vec::new(),
        }
    }
}

/// One domain in the waterfall.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainRow {
    name: String,
    /// Offset of the first query from the capture's first query.
    start_ms: u64,
    /// Offset of the last query.
    last_ms: u64,
    count: u32,
    /// `ok`, `cache`, `blocked` or `local`.
    status: &'static str,
    /// `name`, `phishing`, `cname` or `responseIp`.
    #[serde(skip_serializing_if = "Option::is_none")]
    stage: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    list: Option<String>,
    /// Slowest upstream answer.
    duration_ms: u32,
    company: String,
    /// Company from the tracker catalogue (not just the domain).
    tracker: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    country: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    network: Option<String>,
    /// Blocked, but the page likely needs it.
    needed: bool,
    /// OS or browser background, not the page.
    background: bool,
    nxdomain: bool,
}

fn stage_label(stage: BlockStage) -> &'static str {
    match stage {
        BlockStage::NameBlock => "name",
        BlockStage::Phishing => "phishing",
        BlockStage::CnameUncloak => "cname",
        BlockStage::ResponseIp => "responseIp",
        BlockStage::GeoBlock => "geoBlock",
    }
}

fn is_background(name: &str) -> bool {
    name == "wpad"
        || name.starts_with("wpad.")
        || BACKGROUND.iter().any(|suffix| {
            name == *suffix
                || name
                    .strip_suffix(suffix)
                    .is_some_and(|head| head.ends_with('.'))
        })
}

struct Accum<'a> {
    first: u64,
    last: u64,
    count: u32,
    /// Queries more than RETRY_GAP_MS apart, one per page fetch.
    lookups: u32,
    blocked: Option<&'a Hit>,
    upstream: bool,
    cache: bool,
    local: bool,
    duration_ms: u32,
    address: Option<IpAddr>,
    nxdomain: bool,
}

fn build_view(session: &Session, geo: Option<&GeoDb>, now: u64) -> CaptureView {
    let first_ms = session.hits.first().map(|hit| hit.at_ms);
    let base = first_ms.unwrap_or(session.started_ms);
    let mut order: Vec<&str> = Vec::new();
    let mut by_name: HashMap<&str, Accum<'_>> = HashMap::new();
    for hit in &session.hits {
        let offset = hit.at_ms.saturating_sub(base);
        let entry = by_name.entry(hit.name.as_str()).or_insert_with(|| {
            order.push(hit.name.as_str());
            Accum {
                first: offset,
                last: offset,
                count: 0,
                lookups: 0,
                blocked: None,
                upstream: false,
                cache: false,
                local: false,
                duration_ms: 0,
                address: None,
                nxdomain: false,
            }
        });
        if entry.count == 0 || offset.saturating_sub(entry.last) > RETRY_GAP_MS {
            entry.lookups = entry.lookups.saturating_add(1);
        }
        entry.last = offset;
        entry.count = entry.count.saturating_add(1);
        match hit.source {
            AnswerSource::Blocked => {
                entry.blocked.get_or_insert(hit);
            }
            AnswerSource::Upstream => {
                entry.upstream = true;
                entry.duration_ms = entry.duration_ms.max(hit.duration_ms);
            }
            AnswerSource::Cache => entry.cache = true,
            AnswerSource::Local | AnswerSource::Rewrite => entry.local = true,
        }
        if entry.address.is_none() {
            entry.address = hit.addresses.first().copied();
        }
        if hit.response_code == 3 && hit.source != AnswerSource::Blocked {
            entry.nxdomain = true;
        }
    }
    // Site: first answered page domain, no background, no known tracker.
    let site_name = order.iter().copied().find(|name| {
        !is_background(name)
            && justdns_filter::classify_tracker(name).is_none()
            && by_name.get(name).is_some_and(|acc| acc.blocked.is_none())
    });
    let site = site_name.map(crate::notify::registrable_root);
    let site_company = site_name.map(|name| company_of(name).0);
    let domains = order
        .iter()
        .filter_map(|name| by_name.get(name).map(|acc| (*name, acc)))
        .map(|(name, acc)| {
            let (company, tracker) = company_of(name);
            let root = crate::notify::registrable_root(name);
            let geo_info = acc.address.and_then(|ip| geo.and_then(|db| db.lookup(ip)));
            let status = if acc.blocked.is_some() {
                "blocked"
            } else if acc.upstream {
                "ok"
            } else if acc.cache {
                "cache"
            } else {
                "local"
            };
            let stage = acc.blocked.and_then(|hit| hit.stage).map(stage_label);
            let background = is_background(name);
            let needed = acc.blocked.is_some()
                && tracker.is_none()
                && !background
                && matches!(stage, None | Some("name"))
                && (acc.lookups >= 3 || site.as_deref() == Some(root.as_str()));
            DomainRow {
                name: name.to_owned(),
                start_ms: acc.first,
                last_ms: acc.last,
                count: acc.count,
                status,
                stage,
                list: acc
                    .blocked
                    .and_then(|hit| hit.list.as_deref())
                    .filter(|key| !key.is_empty())
                    .map(str::to_owned),
                duration_ms: acc.duration_ms,
                company,
                tracker: tracker.is_some(),
                category: tracker.map(|t| t.category),
                country: geo_info.as_ref().and_then(|info| info.country.clone()),
                network: geo_info.and_then(|info| info.org),
                needed,
                background,
                nxdomain: acc.nxdomain,
            }
        })
        .collect();
    CaptureView {
        state: if session.ended_ms.is_some() {
            "done"
        } else {
            "running"
        },
        now_ms: now,
        client: Some(session.client.to_string()),
        device: session.device.clone(),
        started_ms: Some(session.started_ms),
        until_ms: Some(session.until_ms),
        ended_ms: session.ended_ms,
        first_ms,
        queries: session.hits.len(),
        dropped: session.dropped,
        addresses: if session.hits.is_empty() {
            Vec::new()
        } else {
            vec![session.client.to_string()]
        },
        site,
        site_company,
        domains,
    }
}

/// Display name of the device behind `client`; ranges do not count.
fn device_name(clients: &ClientStore, client: IpAddr) -> Option<String> {
    ClientResolver::new(clients.snapshot())
        .resolve(client)
        .filter(|device| device.target.parse::<IpAddr>().is_ok())
        .map(|device| device.name.clone())
}

/// `POST /api/diag/page-capture`: start recording one device. Admin.
pub async fn start(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<StartBody>,
) -> Result<Json<CaptureView>, (StatusCode, String)> {
    let client: IpAddr = body.client.trim().parse().map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            format!("invalid client address: {}", body.client),
        )
    })?;
    let client = client.to_canonical();
    let device = device_name(&state.clients, client);
    let now = now_ms();
    let capture = global();
    capture.start(client, device, body.seconds.unwrap_or(MAX_SECONDS), now);
    record(
        &state,
        justdns_audit::AuditEntry::success(&identity.username, "diag.page_capture.start")
            .target(client.to_string()),
    );
    Ok(Json(capture.view(state.geo.as_deref(), now)))
}

/// `DELETE /api/diag/page-capture`: stop early, keep the result. Admin.
pub async fn stop(State(state): State<AppState>, identity: Identity) -> Json<CaptureView> {
    let now = now_ms();
    let capture = global();
    capture.stop(now);
    record(
        &state,
        justdns_audit::AuditEntry::success(&identity.username, "diag.page_capture.stop"),
    );
    Json(capture.view(state.geo.as_deref(), now))
}

/// `GET /api/diag/page-capture`: state and rows. Admin.
pub async fn get(State(state): State<AppState>) -> Json<CaptureView> {
    Json(global().view(state.geo.as_deref(), now_ms()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use justdns_dns::observer::ClientTransport;

    fn record(client: &str, name: &str, source: AnswerSource) -> QueryRecord {
        QueryRecord {
            transport: ClientTransport::Plain,
            client: client.parse().unwrap(),
            name: format!("{name}."),
            record_type: 1,
            response_code: 0,
            source,
            duration: Duration::from_millis(12),
            answers: 1,
            addresses: Vec::new(),
            resolver: None,
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_stage: (source == AnswerSource::Blocked).then_some(BlockStage::NameBlock),
            block_list: None,
            paused: false,
            forward: None,
            zone: None,
            geo_block: None,
        }
    }

    #[test]
    fn idle_ignores_queries() {
        let capture = PageCapture::default();
        capture.offer(&record("10.0.0.2", "a.example", AnswerSource::Upstream));
        assert_eq!(capture.view(None, 1).state, "idle");
    }

    #[test]
    fn records_only_the_device_and_groups_per_domain() {
        let capture = PageCapture::default();
        capture.start("10.0.0.2".parse().unwrap(), None, 60, 1000);
        capture.offer_at(
            &record("10.0.0.2", "www.shop.de", AnswerSource::Upstream),
            1100,
        );
        capture.offer_at(
            &record("10.0.0.9", "other.de", AnswerSource::Upstream),
            1150,
        );
        capture.offer_at(
            &record("10.0.0.2", "www.shop.de", AnswerSource::Cache),
            1300,
        );
        capture.offer_at(
            &record("10.0.0.2", "connect.facebook.net", AnswerSource::Blocked),
            2100,
        );
        capture.offer_at(
            &record("10.0.0.2", "api.shop.de", AnswerSource::Blocked),
            2200,
        );
        capture.offer_at(
            &record("10.0.0.2", "ocsp.digicert.com", AnswerSource::Cache),
            2300,
        );
        let view = capture.view(None, 2400);
        assert_eq!(view.state, "running");
        assert_eq!(view.queries, 5);
        assert_eq!(view.site.as_deref(), Some("shop.de"));
        let names: Vec<&str> = view.domains.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "www.shop.de",
                "connect.facebook.net",
                "api.shop.de",
                "ocsp.digicert.com"
            ]
        );
        let www = &view.domains[0];
        assert_eq!(
            (www.status, www.count, www.start_ms, www.last_ms),
            ("ok", 2, 0, 200)
        );
        let fb = &view.domains[1];
        assert_eq!((fb.status, fb.tracker, fb.needed), ("blocked", true, false));
        assert_eq!(fb.company, "Meta");
        let api = &view.domains[2];
        assert!(api.needed, "first-party block counts as needed");
        assert!(view.domains[3].background);
    }

    #[test]
    fn ends_at_deadline_and_on_stop() {
        let capture = PageCapture::default();
        capture.start("10.0.0.2".parse().unwrap(), None, 10, 0);
        capture.offer_at(&record("10.0.0.2", "a.de", AnswerSource::Upstream), 11_000);
        let view = capture.view(None, 11_000);
        assert_eq!((view.state, view.queries), ("done", 0));
        assert_eq!(view.ended_ms, Some(10_000));

        capture.start("10.0.0.2".parse().unwrap(), None, 60, 0);
        capture.stop(5_000);
        capture.offer_at(&record("10.0.0.2", "a.de", AnswerSource::Upstream), 6_000);
        assert_eq!(capture.view(None, 6_000).queries, 0);
        assert_eq!(capture.view(None, 5_000 + KEEP_MS + 1).state, "idle");
    }

    #[test]
    fn needed_wants_spaced_retries() {
        let capture = PageCapture::default();
        capture.start("10.0.0.2".parse().unwrap(), None, 60, 0);
        capture.offer_at(
            &record("10.0.0.2", "www.shop.de", AnswerSource::Upstream),
            0,
        );
        for at in [100, 110, 120] {
            capture.offer_at(
                &record("10.0.0.2", "burst.example", AnswerSource::Blocked),
                at,
            );
        }
        for at in [200, 1500, 2800] {
            capture.offer_at(
                &record("10.0.0.2", "retry.example", AnswerSource::Blocked),
                at,
            );
        }
        let view = capture.view(None, 3000);
        let row = |name: &str| view.domains.iter().find(|row| row.name == name).unwrap();
        assert!(
            !row("burst.example").needed,
            "A/AAAA/HTTPS burst is one lookup"
        );
        assert!(row("retry.example").needed);
    }

    #[test]
    fn ipv4_mapped_client_matches() {
        let capture = PageCapture::default();
        capture.start("10.0.0.2".parse().unwrap(), None, 60, 0);
        capture.offer_at(
            &record("::ffff:10.0.0.2", "a.de", AnswerSource::Upstream),
            5,
        );
        assert_eq!(capture.view(None, 10).queries, 1);
    }

    #[test]
    fn caps_stored_hits() {
        let capture = PageCapture::default();
        capture.start("10.0.0.2".parse().unwrap(), None, 60, 0);
        for i in 0..MAX_HITS + 5 {
            capture.offer_at(&record("10.0.0.2", "a.de", AnswerSource::Cache), i as u64);
        }
        let view = capture.view(None, 10);
        assert_eq!((view.queries, view.dropped), (MAX_HITS, 5));
    }
}
