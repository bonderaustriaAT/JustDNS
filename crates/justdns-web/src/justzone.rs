// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! JustZone: zones file, live table and dashboard API.
//!
//! Zones live in their own JSON file (`zones.json`), written atomically. The
//! live table in [`justdns_zone::Zones`] is filled only while the module is on.

use std::collections::HashSet;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use justdns_audit::AuditEntry;
use justdns_config::ConfigStore;
use justdns_rewrite::{Rewriter, normalise};
use justdns_zone::{
    Answer, DEFAULT_TTL, Lookup, MAX_RECORDS, MAX_TTL, MAX_ZONES, RecordKind, Zone, ZoneError,
    Zones, clean_zone, clean_zones, full_name,
};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use super::{AppState, Identity, record};

/// On-disk form.
#[derive(Serialize, Deserialize, Default)]
struct Stored {
    #[serde(default)]
    zones: Vec<serde_json::Value>,
}

#[derive(Serialize)]
struct StoredOut<'a> {
    zones: &'a [Zone],
}

/// Store error: HTTP status and message.
pub type ZoneApiError = (StatusCode, String);

fn bad(error: ZoneError) -> ZoneApiError {
    (StatusCode::UNPROCESSABLE_ENTITY, error.to_string())
}

/// The JustZone service: stored zones and the live table.
pub struct ZoneService {
    path: PathBuf,
    config: ConfigStore,
    rewriter: Arc<Rewriter>,
    live: Arc<Zones>,
    zones: RwLock<Arc<Vec<Zone>>>,
    /// Serialises read-modify-write of the file.
    write: Mutex<()>,
    /// Serialises `refresh`, which always reads the newest state.
    refreshing: Mutex<()>,
}

impl ZoneService {
    /// Load `path` (missing = empty). A broken file is moved aside, never lost.
    pub fn load(
        path: impl Into<PathBuf>,
        config: ConfigStore,
        rewriter: Arc<Rewriter>,
        live: Arc<Zones>,
    ) -> Arc<Self> {
        let path = path.into();
        let zones = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Stored>(&bytes) {
                Ok(stored) => keep_copy(
                    &path,
                    stored.zones.len(),
                    lenient(
                        stored
                            .zones
                            .into_iter()
                            .filter_map(|value| match serde_json::from_value(value) {
                                Ok(zone) => Some(zone),
                                Err(error) => {
                                    warn!(%error, "JustZone zone unreadable, skipped");
                                    None
                                }
                            })
                            .collect(),
                    ),
                ),
                Err(error) => {
                    let aside = path.with_extension(format!("json.broken-{}", super::now_ms()));
                    warn!(%error, aside = %aside.display(), "JustZone file unreadable, moved aside");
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
            live,
            zones: RwLock::new(Arc::new(zones)),
            write: Mutex::new(()),
            refreshing: Mutex::new(()),
        });
        this.refresh();
        this
    }

    /// The stored zones, sorted by name.
    pub fn snapshot(&self) -> Vec<Zone> {
        self.zones
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .clone()
    }

    /// Fill or empty the live table after a settings or zone change.
    pub fn refresh(&self) {
        let _guard = self
            .refreshing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.config.get().modules.just_zone.enabled {
            self.live.set(&self.snapshot());
        } else {
            self.live.clear();
        }
    }

    /// Replace all zones (HA sync, backup restore). Invalid zones are skipped.
    pub fn replace(&self, zones: Vec<Zone>) -> Result<(), ZoneApiError> {
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let zones = lenient(zones);
        if zones == self.snapshot() {
            return Ok(());
        }
        self.store(zones)
    }

    /// Create (`old` = `None`) or replace the zone named `old`.
    pub fn save(&self, old: Option<&str>, zone: Zone) -> Result<Zone, ZoneApiError> {
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let mut zones = self.snapshot();
        let index = match old {
            Some(old) => {
                let old = normalise(old);
                Some(
                    zones
                        .iter()
                        .position(|z| z.name == old)
                        .ok_or((StatusCode::NOT_FOUND, "unknown zone".to_owned()))?,
                )
            }
            None => None,
        };
        let zone = clean_zone(zone, &self.alias_names()).map_err(bad)?;
        if zones
            .iter()
            .enumerate()
            .any(|(i, z)| z.name == zone.name && Some(i) != index)
        {
            return Err(bad(ZoneError::DuplicateZone(zone.name)));
        }
        match index {
            Some(index) => zones[index] = zone.clone(),
            None => zones.push(zone.clone()),
        }
        let zones = clean_zones(zones, &self.alias_names()).map_err(bad)?;
        self.store(zones)?;
        Ok(zone)
    }

    /// Remove zone `name`.
    pub fn remove(&self, name: &str) -> Result<Option<Zone>, ZoneApiError> {
        let name = normalise(name);
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let mut zones = self.snapshot();
        let Some(index) = zones.iter().position(|z| z.name == name) else {
            return Ok(None);
        };
        let removed = zones.remove(index);
        self.store(zones)?;
        Ok(Some(removed))
    }

    /// Zones whose entries point at address object `alias`.
    pub fn alias_users(&self, alias: &str) -> Vec<String> {
        let alias = normalise(alias);
        self.snapshot()
            .into_iter()
            .filter(|zone| {
                zone.records
                    .iter()
                    .any(|record| record.aliases.contains(&alias))
            })
            .map(|zone| zone.name)
            .collect()
    }

    /// Remove address object `alias` via `remove`, refused while a zone uses
    /// it. Holds the zone lock so no save adds a reference meanwhile.
    pub fn remove_alias_unused<T>(
        &self,
        alias: &str,
        remove: impl FnOnce() -> Result<T, ZoneApiError>,
    ) -> Result<T, ZoneApiError> {
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let users = self.alias_users(alias);
        if !users.is_empty() {
            return Err((
                StatusCode::CONFLICT,
                format!(
                    "address object is used by JustZone zone {}",
                    users.join(", ")
                ),
            ));
        }
        remove()
    }

    /// Rename address object `old` via `rename`, then follow it in the zones.
    /// `undo` puts the old name back when the zones cannot be written.
    pub fn rename_alias<T>(
        &self,
        old: &str,
        new: &str,
        rename: impl FnOnce() -> Result<T, ZoneApiError>,
        undo: impl FnOnce(),
    ) -> Result<T, ZoneApiError> {
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let done = rename()?;
        let (old, new) = (normalise(old), normalise(new));
        if old == new {
            return Ok(done);
        }
        let mut zones = self.snapshot();
        let mut changed = false;
        for record in zones.iter_mut().flat_map(|zone| zone.records.iter_mut()) {
            for alias in record.aliases.iter_mut().filter(|alias| **alias == old) {
                alias.clone_from(&new);
                changed = true;
            }
        }
        if changed && let Err(error) = self.store(zones) {
            undo();
            return Err(error);
        }
        Ok(done)
    }

    fn alias_names(&self) -> HashSet<String> {
        self.rewriter.alias_names().into_iter().collect()
    }

    fn store(&self, mut zones: Vec<Zone>) -> Result<(), ZoneApiError> {
        zones.sort_by(|a, b| a.name.cmp(&b.name));
        write_atomic(&self.path, &zones)
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
        *self.zones.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(zones);
        self.refresh();
        Ok(())
    }

    /// Drain last-seen timestamps from the live table into the stored zones
    /// and persist them. Called periodically.
    pub fn flush_last_seen(&self) {
        let hits = self.live.drain_last_seen();
        if hits.is_empty() {
            return;
        }
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let mut zones = self.snapshot();
        let mut changed = false;
        for ((zone_name, label), ts) in &hits {
            if let Some(zone) = zones.iter_mut().find(|z| z.name.as_str() == &**zone_name) {
                if let Some(record) = zone.records.iter_mut().find(|r| r.label.as_str() == &**label)
                {
                    let dominated = record.last_seen.is_some_and(|old| old >= *ts);
                    if !dominated {
                        record.last_seen = Some(*ts);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            let _ = write_atomic(&self.path, &zones);
            *self.zones.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(zones);
        }
    }
}

/// Keep a copy of the file when loading skipped zones, so a later save
/// never loses them for good.
fn keep_copy(path: &FsPath, read: usize, zones: Vec<Zone>) -> Vec<Zone> {
    if zones.len() < read {
        let copy = path.with_extension(format!("json.skipped-{}", super::now_ms()));
        warn!(copy = %copy.display(), "JustZone zones skipped, file copied");
        let _ = std::fs::copy(path, &copy);
    }
    zones
}

/// Keep every zone with a valid shape (HA sync, restore, load). Missing
/// address objects or set-wide rules never drop a zone: a dropped zone would
/// turn into a cluster-wide delete. The pipeline's depth limit covers loops.
fn lenient(zones: Vec<Zone>) -> Vec<Zone> {
    let mut out: Vec<Zone> = Vec::new();
    for zone in zones {
        let name = zone.name.clone();
        if out.len() >= MAX_ZONES {
            warn!(zone = %name, "JustZone zone skipped, too many zones");
            continue;
        }
        let refs = own_aliases(&zone);
        match clean_zone(zone, &refs) {
            Ok(zone) if !out.iter().any(|z| z.name == zone.name) => out.push(zone),
            Ok(_) => {}
            Err(error) => warn!(zone = %name, %error, "JustZone zone skipped"),
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn own_aliases(zone: &Zone) -> HashSet<String> {
    zone.records
        .iter()
        .flat_map(|record| record.aliases.iter().map(|alias| normalise(alias)))
        .collect()
}

/// Whether a synced zone is usable here (shape only, objects come with it).
pub fn readable(zone: &Zone) -> bool {
    clean_zone(zone.clone(), &own_aliases(zone)).is_ok()
}

fn write_atomic(path: &FsPath, zones: &[Zone]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(&StoredOut { zones }).map_err(std::io::Error::other)?;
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

/// `GET /api/justzone`
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ZoneView {
    enabled: bool,
    max_zones: usize,
    max_records: usize,
    max_ttl: u32,
    default_ttl: u32,
    zones: Vec<Zone>,
    /// Address object names to pick from.
    aliases: Vec<String>,
    /// Full names a rewrite or module name answers first.
    shadowed: Vec<String>,
    /// Full names of CNAME entries whose target goes upstream unfiltered.
    unfiltered: Vec<String>,
}

fn view(state: &AppState) -> ZoneView {
    let service = &state.zones;
    let mut zones = service.snapshot();
    // Live timestamps die noch nicht geflusht wurden einmischen.
    let pending = service.live.peek_last_seen();
    for ((zone_name, label), ts) in &pending {
        if let Some(zone) = zones.iter_mut().find(|z| z.name.as_str() == &**zone_name) {
            if let Some(record) = zone.records.iter_mut().find(|r| r.label.as_str() == &**label) {
                let dominated = record.last_seen.is_some_and(|old| old >= *ts);
                if !dominated {
                    record.last_seen = Some(*ts);
                }
            }
        }
    }
    let shadowed = zones
        .iter()
        .flat_map(|zone| {
            zone.records
                .iter()
                .filter(|record| !record.label.starts_with('*'))
                .map(|record| full_name(&zone.name, &record.label))
        })
        .filter(|name| service.rewriter.lookup(name).is_some())
        .collect();
    let unfiltered = zones
        .iter()
        .flat_map(|zone| {
            zone.records
                .iter()
                .filter(|record| record.kind == RecordKind::Cname)
                .filter(|record| {
                    service.rewriter.lookup(&record.target).is_none()
                        && (!zones.iter().any(|z| {
                            record.target == z.name
                                || record.target.ends_with(&format!(".{}", z.name))
                        }) || matches!(
                            service.live.lookup(&record.target),
                            Some(Lookup::Entry(hit)) if hit.answer == Answer::Forward
                        ))
                })
                .map(|record| full_name(&zone.name, &record.label))
        })
        .collect();
    let mut aliases = service.rewriter.alias_names();
    aliases.sort();
    ZoneView {
        enabled: state.config.get().modules.just_zone.enabled,
        max_zones: MAX_ZONES,
        max_records: MAX_RECORDS,
        max_ttl: MAX_TTL,
        default_ttl: DEFAULT_TTL,
        zones,
        aliases,
        shadowed,
        unfiltered,
    }
}

pub(crate) async fn get_zones(State(state): State<AppState>) -> Json<ZoneView> {
    Json(view(&state))
}

#[derive(Deserialize)]
pub(crate) struct TestQuery {
    name: String,
}

/// `GET /api/justzone/test?name=`: who answers a name.
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TestView {
    name: String,
    /// `rewrite`, `zone`, `nodata`, `nxdomain`, `forward` or `off`.
    verdict: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    zone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entry: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<RecordKind>,
    /// Addresses, or the CNAME target.
    answer: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ttl: Option<u32>,
}

pub(crate) async fn test_name(
    State(state): State<AppState>,
    Query(query): Query<TestQuery>,
) -> Response {
    let name = normalise(&query.name);
    if !justdns_rewrite::valid_host(&name) {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid name");
    }
    let service = &state.zones;
    let mut out = TestView {
        name: name.clone(),
        ..TestView::default()
    };
    if let Some(ips) = service.rewriter.lookup(&name) {
        out.verdict = "rewrite";
        out.answer = ips.iter().map(ToString::to_string).collect();
        return Json(out).into_response();
    }
    if !state.config.get().modules.just_zone.enabled {
        out.verdict = "off";
        return Json(out).into_response();
    }
    match service.live.lookup(&name) {
        None => out.verdict = "forward",
        Some(Lookup::NoData(zone)) => {
            out.verdict = "nodata";
            out.zone = Some(zone.to_string());
        }
        Some(Lookup::NxDomain(zone)) => {
            out.verdict = "nxdomain";
            out.zone = Some(zone.to_string());
        }
        Some(Lookup::Entry(hit)) => {
            out.verdict = "zone";
            out.zone = Some(hit.zone.to_string());
            out.entry = Some(hit.owner.to_string());
            out.ttl = Some(hit.ttl);
            match &hit.answer {
                Answer::Address { ips, aliases } => {
                    out.kind = Some(RecordKind::Address);
                    let mut all: Vec<String> = ips.iter().map(ToString::to_string).collect();
                    for alias in aliases {
                        for ip in service.rewriter.alias_ips(alias).unwrap_or_default() {
                            let ip = ip.to_string();
                            if !all.contains(&ip) {
                                all.push(ip);
                            }
                        }
                    }
                    out.answer = all;
                }
                Answer::Cname(target) => {
                    out.kind = Some(RecordKind::Cname);
                    out.answer = vec![target.clone()];
                }
                Answer::Forward => {
                    out.verdict = "pass";
                    out.kind = Some(RecordKind::Forward);
                    out.ttl = None;
                }
            }
        }
    }
    Json(out).into_response()
}

fn summary(zone: &Zone) -> String {
    format!(
        "{} entries, TTL {}, unknown {:?}{}",
        zone.records.len(),
        zone.default_ttl,
        zone.unknown,
        if zone.enabled { "" } else { ", off" }
    )
}

/// New certificate links must exist; an entry's own stored link may dangle.
fn check_links(state: &AppState, old: Option<&str>, zone: &Zone) -> Result<(), ZoneApiError> {
    let stored: Vec<(String, justdns_zone::CertLink)> = old
        .map(normalise)
        .and_then(|old| state.zones.snapshot().into_iter().find(|z| z.name == old))
        .map(|z| z.records.into_iter().map(|r| (r.label, r.cert)).collect())
        .unwrap_or_default();
    for entry in &zone.records {
        let label = normalise(&entry.label);
        let kept: Vec<justdns_zone::CertLink> = stored
            .iter()
            .filter(|(l, _)| *l == label)
            .map(|(_, c)| c.clone())
            .collect();
        super::check_cert_link(state, &entry.cert, &kept)?;
    }
    Ok(())
}
/// `POST /api/justzone/zones`
pub(crate) async fn create_zone(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<Zone>,
) -> Response {
    match check_links(&state, None, &body).and_then(|()| state.zones.save(None, body)) {
        Ok(zone) => {
            record(
                &state,
                AuditEntry::success(&identity.username, "justzone.create")
                    .target(&zone.name)
                    .detail(summary(&zone)),
            );
            info!(zone = %zone.name, "JustZone zone created");
            (StatusCode::CREATED, Json(zone)).into_response()
        }
        Err((status, message)) => {
            record(
                &state,
                AuditEntry::failure(&identity.username, "justzone.create")
                    .detail(format!("HTTP {}: {message}", status.as_u16())),
            );
            error(status, message)
        }
    }
}

/// `PUT /api/justzone/zones/{name}`
pub(crate) async fn update_zone(
    State(state): State<AppState>,
    identity: Identity,
    Path(name): Path<String>,
    Json(body): Json<Zone>,
) -> Response {
    let checked = check_links(&state, Some(&name), &body);
    match checked.and_then(|()| state.zones.save(Some(&name), body)) {
        Ok(zone) => {
            record(
                &state,
                AuditEntry::success(&identity.username, "justzone.update")
                    .target(&zone.name)
                    .detail(summary(&zone)),
            );
            Json(zone).into_response()
        }
        Err((status, message)) => {
            record(
                &state,
                AuditEntry::failure(&identity.username, "justzone.update")
                    .target(&name)
                    .detail(format!("HTTP {}: {message}", status.as_u16())),
            );
            error(status, message)
        }
    }
}

/// `DELETE /api/justzone/zones/{name}`
pub(crate) async fn delete_zone(
    State(state): State<AppState>,
    identity: Identity,
    Path(name): Path<String>,
) -> Response {
    match state.zones.remove(&name) {
        Ok(Some(zone)) => {
            record(
                &state,
                AuditEntry::success(&identity.username, "justzone.delete")
                    .target(&zone.name)
                    .detail(summary(&zone)),
            );
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(None) => {
            record(
                &state,
                AuditEntry::failure(&identity.username, "justzone.delete")
                    .target(&name)
                    .detail("HTTP 404: unknown zone"),
            );
            error(StatusCode::NOT_FOUND, "unknown zone")
        }
        Err((status, message)) => {
            record(
                &state,
                AuditEntry::failure(&identity.username, "justzone.delete")
                    .target(&name)
                    .detail(format!("HTTP {}: {message}", status.as_u16())),
            );
            error(status, message)
        }
    }
}
