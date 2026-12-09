// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! HA-Werkzeuge: Einblick, Ausfallschutz, Ausfallprobe, HA-Teil fürs
//! Support-Bundle.

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use justdns_clients::ClientResolver;
use serde::{Deserialize, Serialize};

use crate::ha_diag::{self, Drill, SLOT_MS};
use crate::{AppState, AuditEntry, Identity, cluster_role, ha, now_ms, record};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Vor der Probe: wer fragte den Node.
const DRILL_LOOKBACK_MS: u64 = 30 * 60 * 1000;
const DRILL_MIN_SECS: u64 = 15;
const DRILL_MAX_SECS: u64 = 300;
const COVERAGE_MAX_DEVICES: usize = 300;
const DIAG_LOG_LINES: usize = 300;
pub(crate) const NO_OTHER_NODE: &str = "no other node is reachable";
pub(crate) const DRILL_RUNNING: &str = "a drill is already running";
pub(crate) const PEER_TOO_OLD: &str = "node runs an older version without this feature";

/// Peer sendet Meta-Daten, kennt also die Probe.
fn peer_supports_tools(state: &AppState, node_id: &str) -> bool {
    state
        .ha
        .diag()
        .live()
        .get(node_id)
        .is_some_and(|live| live.started_ms.is_some())
}

type ApiError = (StatusCode, String);

fn err(status: StatusCode, message: &str) -> ApiError {
    (status, message.to_owned())
}

// Einblick

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OwnInfo {
    node_id: String,
    version: String,
    started_ms: u64,
    updater: ha::HelloUpdater,
    checksums: BTreeMap<String, ha_diag::Checksum>,
    #[serde(skip_serializing_if = "Option::is_none")]
    draining_until_ms: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeviceRef {
    client: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DrillResult {
    /// Geräte, die den Node vor der Probe fragten.
    before: usize,
    moved: Vec<DeviceRef>,
    silent: Vec<DeviceRef>,
    /// Abfragedaten der anderen Nodes sind schon da.
    complete: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DrillView {
    #[serde(flatten)]
    drill: Drill,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<DrillResult>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Insights {
    now_ms: u64,
    slot_ms: u64,
    interval_secs: u64,
    own: OwnInfo,
    peers: BTreeMap<String, ha_diag::PeerLive>,
    slots: BTreeMap<String, Vec<ha_diag::Slot>>,
    events: Vec<ha_diag::Event>,
    #[serde(skip_serializing_if = "Option::is_none")]
    drill: Option<DrillView>,
}

fn own_info(state: &AppState) -> OwnInfo {
    let now = now_ms();
    OwnInfo {
        node_id: state.ha.node_id(),
        version: state.status.version().to_owned(),
        started_ms: now.saturating_sub(state.status.uptime_secs() * 1000),
        updater: crate::own_updater(state),
        checksums: state.ha.local_checksums(),
        draining_until_ms: state.config.drain_until_ms(),
    }
}

/// Abgelaufene Probe einmal als beendet loggen.
fn settle_drill(state: &AppState, now: u64) -> Option<Drill> {
    let (drill, ended) = state.ha.diag().update_drill(|slot| {
        let drill = slot.as_mut()?;
        let ended = !drill.active(now) && !drill.end_logged;
        if ended {
            drill.end_logged = true;
        }
        Some((drill.clone(), ended))
    })?;
    if ended {
        state.ha.diag().event_at(
            drill.end_ms(),
            &drill.node_id,
            "drillEnded",
            String::new(),
            None,
        );
    }
    Some(drill)
}

/// Aus dem Abgleich-Takt: Probenende loggen, auch ohne offene Seite.
pub(crate) fn settle_drills(state: &AppState) {
    let now = now_ms();
    settle_drill(state, now);
    state.ha.diag().settle_drained(
        &state.ha.node_id(),
        state.config.drain_until_ms().is_some(),
        now,
    );
}

fn device_ref(resolver: &ClientResolver, client: &str) -> DeviceRef {
    let name = client
        .parse()
        .ok()
        .and_then(|ip| resolver.resolve(ip))
        .map(|device| device.name.clone())
        .filter(|name| !name.is_empty());
    DeviceRef {
        client: client.to_owned(),
        name,
    }
}

async fn drill_result(state: &AppState, drill: &Drill, now: u64) -> Option<DrillResult> {
    let own = state.ha.node_id();
    let target = if drill.node_id == own {
        String::new()
    } else {
        drill.node_id.clone()
    };
    let start = drill.started_ms;
    let end = drill.end_ms().max(start + 1);
    let store = state.store.clone();
    let rows = tokio::task::spawn_blocking(move || {
        let before = store
            .client_origin_counts(start.saturating_sub(DRILL_LOOKBACK_MS) as i64, start as i64)?;
        let during = store.client_origin_counts(start as i64, (end + 60_000) as i64)?;
        Ok::<_, justdns_store::StoreError>((before, during))
    })
    .await
    .ok()?
    .ok()?;
    let (before, during) = rows;
    let asked: Vec<String> = before
        .into_iter()
        .filter(|row| row.origin == target)
        .map(|row| row.client)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let elsewhere: HashSet<String> = during
        .into_iter()
        .filter(|row| row.origin != target)
        .map(|row| row.client)
        .collect();
    let resolver = ClientResolver::new(state.clients.view());
    let mut moved = Vec::new();
    let mut silent = Vec::new();
    for client in &asked {
        let entry = device_ref(&resolver, client);
        if elsewhere.contains(client) {
            moved.push(entry);
        } else {
            silent.push(entry);
        }
    }
    moved.sort_by(|a, b| a.client.cmp(&b.client));
    silent.sort_by(|a, b| a.client.cmp(&b.client));
    let grace = state.ha.interval().as_millis() as u64 * 2 + 60_000;
    Some(DrillResult {
        before: asked.len(),
        moved,
        silent,
        complete: now > end + grace,
    })
}

/// `GET /api/ha/insights`
pub(crate) async fn insights(State(state): State<AppState>) -> Json<Insights> {
    let now = now_ms();
    let drill = match settle_drill(&state, now) {
        Some(drill) => {
            let active = drill.active(now);
            let result = drill_result(&state, &drill, now).await;
            Some(DrillView {
                drill,
                active,
                result,
            })
        }
        None => None,
    };
    let from = now.saturating_sub(DAY_MS);
    Json(Insights {
        now_ms: now,
        slot_ms: SLOT_MS,
        interval_secs: state.ha.interval().as_secs(),
        own: own_info(&state),
        peers: state.ha.diag().live(),
        slots: state.ha.diag().slots_since(from),
        events: state.ha.diag().events(100),
        drill,
    })
}

// Ausfallschutz

#[derive(Deserialize)]
pub(crate) struct CoverageParams {
    hours: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CoverageDevice {
    client: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    total: u64,
    nodes: BTreeMap<String, u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Coverage {
    from_ms: u64,
    to_ms: u64,
    total: usize,
    protected: usize,
    devices: Vec<CoverageDevice>,
}

/// `GET /api/ha/coverage`: welche Geräte welche Nodes fragen.
pub(crate) async fn coverage(
    State(state): State<AppState>,
    Query(params): Query<CoverageParams>,
) -> Result<Json<Coverage>, ApiError> {
    let hours = params.hours.unwrap_or(24).clamp(1, 168);
    let to = now_ms();
    let from = to.saturating_sub(hours * 60 * 60 * 1000);
    let store = state.store.clone();
    let rows =
        tokio::task::spawn_blocking(move || store.client_origin_counts(from as i64, to as i64))
            .await
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    let own = state.ha.node_id();
    let mut by_client: HashMap<String, BTreeMap<String, u64>> = HashMap::new();
    for row in rows {
        let node = if row.origin.is_empty() {
            own.clone()
        } else {
            row.origin
        };
        *by_client
            .entry(row.client)
            .or_default()
            .entry(node)
            .or_default() += row.queries;
    }
    let resolver = ClientResolver::new(state.clients.view());
    let mut devices: Vec<CoverageDevice> = by_client
        .into_iter()
        .map(|(client, nodes)| {
            let reference = device_ref(&resolver, &client);
            CoverageDevice {
                client,
                name: reference.name,
                total: nodes.values().sum(),
                nodes,
            }
        })
        .collect();
    let total = devices.len();
    let protected = devices.iter().filter(|d| d.nodes.len() > 1).count();
    devices.sort_by(|a, b| {
        (a.nodes.len() > 1)
            .cmp(&(b.nodes.len() > 1))
            .then(b.total.cmp(&a.total))
            .then_with(|| a.client.cmp(&b.client))
    });
    devices.truncate(COVERAGE_MAX_DEVICES);
    Ok(Json(Coverage {
        from_ms: from,
        to_ms: to,
        total,
        protected,
        devices,
    }))
}

// Ausfallprobe

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DrillRequest {
    node_id: String,
    #[serde(default)]
    seconds: Option<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DrainRequest {
    seconds: u64,
    /// Gegen Wiederholung.
    ts_ms: u64,
}

const DRAIN_REQUEST_MAX_AGE_MS: u64 = 60_000;

fn drain_body(seconds: u64) -> serde_json::Value {
    serde_json::json!({ "seconds": seconds, "tsMs": now_ms() })
}

/// Peer meldet laufende Probe.
fn peer_draining(state: &AppState, node_id: &str, now: u64) -> bool {
    state
        .ha
        .diag()
        .live()
        .get(node_id)
        .and_then(|live| live.draining_until_ms)
        .is_some_and(|until| until > now)
}

/// Irgendwo im Cluster läuft eine Probe (bekannter Stand).
fn cluster_draining(state: &AppState, now: u64) -> bool {
    state.config.drain_until_ms().is_some()
        || state
            .ha
            .peers()
            .iter()
            .filter_map(|peer| peer.peer_node_id.as_deref())
            .any(|id| peer_draining(state, id, now))
}

/// Peers mit frischem, fehlerfreiem Abgleich, ohne `except`.
fn healthy_peers(state: &AppState, except: &str) -> usize {
    let now = now_ms();
    let window = state.ha.interval().as_millis() as u64 * 3;
    state
        .ha
        .peers()
        .into_iter()
        .filter(|peer| peer.peer_node_id.as_deref() != Some(except))
        .filter(|peer| {
            !peer
                .peer_node_id
                .as_deref()
                .is_some_and(|id| peer_draining(state, id, now))
        })
        .filter(|peer| peer.last_error.is_none())
        .filter(|peer| {
            peer.last_sync_ms
                .is_some_and(|at| now.saturating_sub(at) <= window)
        })
        .count()
}

/// `POST /api/ha/drill`
pub(crate) async fn drill_start(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<DrillRequest>,
) -> Result<StatusCode, ApiError> {
    if !state.ha.enabled() || state.ha.peers().is_empty() {
        return Err(err(StatusCode::CONFLICT, "HA is not enabled and meshed"));
    }
    let seconds = request.seconds.unwrap_or(60);
    if !(DRILL_MIN_SECS..=DRILL_MAX_SECS).contains(&seconds) {
        return Err(err(StatusCode::BAD_REQUEST, "seconds must be 15 to 300"));
    }
    let now = now_ms();
    if cluster_draining(&state, now) {
        return Err(err(StatusCode::CONFLICT, DRILL_RUNNING));
    }
    let own = state.ha.node_id();
    let target = request.node_id.trim().to_owned();
    let others = if target == own {
        healthy_peers(&state, &own)
    } else {
        1 + healthy_peers(&state, &target)
    };
    if others == 0 {
        return Err(err(StatusCode::CONFLICT, NO_OTHER_NODE));
    }
    let url = if target == own {
        None
    } else {
        let url = crate::ha_peer_url(&state, &target)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
        if !peer_supports_tools(&state, &target) {
            return Err(err(StatusCode::CONFLICT, PEER_TOO_OLD));
        }
        Some(url)
    };
    // Reservieren, dann auslösen
    let fresh = Drill {
        node_id: target.clone(),
        started_ms: now,
        until_ms: now + seconds * 1000,
        stopped_ms: None,
        end_logged: false,
    };
    let previous = state.ha.diag().update_drill(|slot| {
        if slot.as_ref().is_some_and(|drill| drill.active(now)) {
            return Err(err(StatusCode::CONFLICT, DRILL_RUNNING));
        }
        Ok(slot.replace(fresh))
    })?;
    let triggered = match url {
        None => {
            state.config.drain_for(seconds);
            Ok(())
        }
        Some(url) => {
            let for_task = state.clone();
            tokio::task::spawn_blocking(move || {
                for_task
                    .ha
                    .post_sealed_json(&url, "api/ha/drain", &drain_body(seconds))
            })
            .await
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))
            .and_then(|sent| sent.map_err(|error| (StatusCode::BAD_GATEWAY, error)))
        }
    };
    if let Err(error) = triggered {
        state.ha.diag().set_drill(previous);
        return Err(error);
    }
    state.ha.diag().event(
        &target,
        "drillStarted",
        String::new(),
        Some((seconds * 1000) as i64),
    );
    record(
        &state,
        AuditEntry::success(&identity.username, "ha.drill.start").target(&target),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /api/ha/drill`
pub(crate) async fn drill_stop(
    State(state): State<AppState>,
    identity: Identity,
) -> Result<StatusCode, ApiError> {
    let now = now_ms();
    let Some(mut drill) = state.ha.diag().drill().filter(|drill| drill.active(now)) else {
        // Von einem Peer ausgelöst: hier beenden
        if state.config.drain_until_ms().is_some() {
            let own = state.ha.node_id();
            state.config.drain_for(0);
            state.ha.diag().mark_drained(None);
            state
                .ha
                .diag()
                .event(&own, "drillEnded", String::new(), None);
            record(
                &state,
                AuditEntry::success(&identity.username, "ha.drill.stop").target(&own),
            );
        }
        return Ok(StatusCode::NO_CONTENT);
    };
    if drill.node_id == state.ha.node_id() {
        state.config.drain_for(0);
    } else if let Some(url) = crate::ha_peer_url(&state, &drill.node_id) {
        let for_task = state.clone();
        tokio::task::spawn_blocking(move || {
            for_task
                .ha
                .post_sealed_json(&url, "api/ha/drain", &drain_body(0))
        })
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?
        .map_err(|error| (StatusCode::BAD_GATEWAY, error))?;
    }
    drill.stopped_ms = Some(now);
    drill.end_logged = true;
    let target = drill.node_id.clone();
    state.ha.diag().set_drill(Some(drill));
    state
        .ha
        .diag()
        .event(&target, "drillEnded", String::new(), None);
    record(
        &state,
        AuditEntry::success(&identity.username, "ha.drill.stop").target(&target),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Peer-Seite: `POST /api/ha/drain`, versiegelt.
pub(crate) async fn peer_drain(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let caller = match crate::ha_peer_authorize(&state, &headers, "POST", "/api/ha/drain") {
        Ok(caller) => caller,
        Err(deny) => return deny.into_response(),
    };
    if let Err((code, msg)) = crate::require_caller_is_primary(&state, &caller) {
        return (code, msg).into_response();
    }
    let Some(plaintext) = state.ha.open_from_peer(&body) else {
        return (StatusCode::BAD_REQUEST, "payload did not authenticate").into_response();
    };
    let Ok(request) = serde_json::from_slice::<DrainRequest>(&plaintext) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let now = now_ms();
    if now.abs_diff(request.ts_ms) > DRAIN_REQUEST_MAX_AGE_MS {
        return (StatusCode::BAD_REQUEST, "stale drain request").into_response();
    }
    let own = state.ha.node_id();
    let audit_actor = format!("peer:{}", caller.node_id);
    if request.seconds == 0 {
        if state.config.drain_until_ms().is_some() {
            state.config.drain_for(0);
            state.ha.diag().mark_drained(None);
            state
                .ha
                .diag()
                .event(&own, "drillEnded", String::new(), None);
            record(
                &state,
                AuditEntry::success(&audit_actor, "ha.drain.stop").target(&own),
            );
        }
        return StatusCode::NO_CONTENT.into_response();
    }
    if !(DRILL_MIN_SECS..=DRILL_MAX_SECS).contains(&request.seconds) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let others_draining = state
        .ha
        .peers()
        .iter()
        .filter_map(|peer| peer.peer_node_id.as_deref())
        .any(|id| peer_draining(&state, id, now));
    if state.config.drain_until_ms().is_some() || others_draining {
        return (StatusCode::CONFLICT, DRILL_RUNNING).into_response();
    }
    if healthy_peers(&state, &own) == 0 {
        return (StatusCode::CONFLICT, NO_OTHER_NODE).into_response();
    }
    state.config.drain_for(request.seconds);
    state
        .ha
        .diag()
        .mark_drained(Some(now + request.seconds * 1000));
    state.ha.diag().event(
        &own,
        "drillStarted",
        caller.node_id.clone(),
        Some((request.seconds * 1000) as i64),
    );
    record(
        &state,
        AuditEntry::success(&audit_actor, "ha.drain.start").target(&own),
    );
    StatusCode::NO_CONTENT.into_response()
}

// HA-Teil fürs Support-Bundle

pub(crate) fn diag_part(state: &AppState) -> serde_json::Value {
    let mut status = state.ha.status();
    let role = cluster_role(state);
    status.primary_node_id = role.primary_node_id;
    status.is_primary = role.is_primary;
    status.primary_url = role.primary_url;
    let now = now_ms();
    serde_json::json!({
        "nodeId": state.ha.node_id(),
        "name": state.config.get().instance_name,
        "version": state.status.version(),
        "nowMs": now,
        "uptimeSecs": state.status.uptime_secs(),
        "own": own_info(state),
        "ha": status,
        "live": state.ha.diag().live(),
        "slots": state.ha.diag().slots_since(0),
        "events": state.ha.diag().events(300),
        "logs": state.logs.snapshot(None, DIAG_LOG_LINES),
    })
}
