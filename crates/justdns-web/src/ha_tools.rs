// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! HA-Werkzeuge: Einblick, Ausfallschutz, Verbindungstest, Ausfallprobe,
//! Diagnose-Paket.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use justdns_clients::ClientResolver;
use serde::{Deserialize, Serialize};

use crate::ha_diag::{self, Drill, SKEW_WARN_MS, SLOT_MS};
use crate::{AppState, AuditEntry, Identity, cluster_role, ha, now_ms, record};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Vor der Probe: wer fragte den Node.
const DRILL_LOOKBACK_MS: u64 = 30 * 60 * 1000;
const DRILL_MIN_SECS: u64 = 15;
const DRILL_MAX_SECS: u64 = 300;
const COVERAGE_MAX_DEVICES: usize = 300;
const DIAG_LOG_LINES: usize = 300;
const TEST_TCP_TIMEOUT: Duration = Duration::from_secs(3);
const TEST_HTTP_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const NO_OTHER_NODE: &str = "no other node is reachable";
pub(crate) const DRILL_RUNNING: &str = "a drill is already running";
pub(crate) const PEER_TOO_OLD: &str = "node runs an older version without this feature";

/// Peer sendet Meta-Daten, kennt also Probe und Diagnose.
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
        updater: ha::HelloUpdater {
            present: state.update.updater_present(),
            rc: state.update.updater_supports_rc(),
        },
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

// Verbindungstest

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TestRequest {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    node_id: Option<String>,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TestStep {
    id: &'static str,
    /// ok, warn, fail, skip
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

impl TestStep {
    fn new(id: &'static str, state: &'static str) -> Self {
        Self {
            id,
            state,
            ms: None,
            code: None,
            detail: None,
        }
    }

    fn ms(mut self, ms: u64) -> Self {
        self.ms = Some(ms);
        self
    }

    fn code(mut self, code: &str) -> Self {
        self.code = Some(code.to_owned());
        self
    }

    fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TestResult {
    url: String,
    steps: Vec<TestStep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    clock_skew_ms: Option<i64>,
}

/// Host und Port aus einer Basis-URL.
fn parse_target(url: &str) -> Option<(String, u16)> {
    let trimmed = url.trim();
    let (scheme, rest) = trimmed.split_once("://")?;
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if authority.is_empty() {
        return None;
    }
    if let Some(inner) = authority.strip_prefix('[') {
        let (host, after) = inner.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(port) => port.parse().ok()?,
            None if after.is_empty() => default_port,
            None => return None,
        };
        return (!host.is_empty()).then(|| (host.to_owned(), port));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, default_port),
    };
    (!host.is_empty()).then(|| (host.to_owned(), port))
}

fn tcp_code(error: &std::io::Error) -> &'static str {
    match error.kind() {
        std::io::ErrorKind::ConnectionRefused => "refused",
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => "timeout",
        std::io::ErrorKind::HostUnreachable | std::io::ErrorKind::NetworkUnreachable => {
            "unreachable"
        }
        _ => "failed",
    }
}

fn skip_rest(steps: &mut Vec<TestStep>, ids: &[&'static str]) {
    for id in ids {
        steps.push(TestStep::new(id, "skip"));
    }
}

fn run_test(state: &AppState, url: &str) -> TestResult {
    let mut steps = Vec::new();
    let mut result = TestResult {
        url: url.to_owned(),
        steps: Vec::new(),
        version: None,
        node_id: None,
        clock_skew_ms: None,
    };
    const ALL: [&str; 6] = ["address", "dns", "tcp", "http", "auth", "clock"];

    let Some((host, port)) = parse_target(url) else {
        steps.push(TestStep::new("address", "fail").code("badUrl"));
        skip_rest(&mut steps, &ALL[1..]);
        result.steps = steps;
        return result;
    };
    steps.push(TestStep::new("address", "ok").detail(format!("{host}:{port}")));

    let started = Instant::now();
    let addrs: Vec<SocketAddr> = match (host.as_str(), port).to_socket_addrs() {
        Ok(addrs) => addrs.collect(),
        Err(error) => {
            steps.push(
                TestStep::new("dns", "fail")
                    .ms(started.elapsed().as_millis() as u64)
                    .code("dnsFailed")
                    .detail(error.to_string()),
            );
            skip_rest(&mut steps, &ALL[2..]);
            result.steps = steps;
            return result;
        }
    };
    let Some(addr) = addrs.first().copied() else {
        steps.push(TestStep::new("dns", "fail").code("dnsFailed"));
        skip_rest(&mut steps, &ALL[2..]);
        result.steps = steps;
        return result;
    };
    steps.push(
        TestStep::new("dns", "ok")
            .ms(started.elapsed().as_millis() as u64)
            .detail(addr.ip().to_string()),
    );

    let started = Instant::now();
    match TcpStream::connect_timeout(&addr, TEST_TCP_TIMEOUT) {
        Ok(_) => steps.push(TestStep::new("tcp", "ok").ms(started.elapsed().as_millis() as u64)),
        Err(error) => {
            steps.push(
                TestStep::new("tcp", "fail")
                    .ms(started.elapsed().as_millis() as u64)
                    .code(tcp_code(&error)),
            );
            skip_rest(&mut steps, &ALL[3..]);
            result.steps = steps;
            return result;
        }
    }

    let base = url.trim().trim_end_matches('/');
    let started = Instant::now();
    let health = ureq::get(&format!("{base}/api/health"))
        .config()
        .timeout_global(Some(TEST_HTTP_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .call();
    let http_ms = started.elapsed().as_millis() as u64;
    match health {
        Ok(mut response) => {
            let status = response.status().as_u16();
            let body = response
                .body_mut()
                .with_config()
                .limit(4096)
                .read_to_string()
                .unwrap_or_default();
            let is_justdns = body.contains("\"uptimeSecs\"");
            match (status, is_justdns) {
                (200, true) => steps.push(TestStep::new("http", "ok").ms(http_ms)),
                (503, true) => {
                    steps.push(TestStep::new("http", "warn").ms(http_ms).code("degraded"))
                }
                _ => {
                    steps.push(
                        TestStep::new("http", "fail")
                            .ms(http_ms)
                            .code("notJustdns")
                            .detail(status.to_string()),
                    );
                    skip_rest(&mut steps, &ALL[4..]);
                    result.steps = steps;
                    return result;
                }
            }
        }
        Err(error) => {
            let text = error.to_string();
            let code = if text.to_ascii_lowercase().contains("tls")
                || text.to_ascii_lowercase().contains("certificate")
            {
                "tls"
            } else {
                "httpFailed"
            };
            steps.push(
                TestStep::new("http", "fail")
                    .ms(http_ms)
                    .code(code)
                    .detail(text),
            );
            skip_rest(&mut steps, &ALL[4..]);
            result.steps = steps;
            return result;
        }
    }

    match state.ha.probe_hello(base) {
        Ok(probe) => {
            let own = probe.hello.node_id == state.ha.node_id();
            let step = TestStep::new("auth", if own { "warn" } else { "ok" })
                .ms(probe.rtt_ms)
                .detail(probe.hello.version.clone());
            steps.push(if own { step.code("self") } else { step });
            result.version = Some(probe.hello.version.clone());
            result.node_id = Some(probe.hello.node_id.clone());
            result.clock_skew_ms = probe.clock_skew_ms;
            match probe.clock_skew_ms {
                Some(skew) if skew.abs() < SKEW_WARN_MS => {
                    steps.push(TestStep::new("clock", "ok").detail(skew.to_string()))
                }
                Some(skew) if skew.abs() < 60_000 => steps.push(
                    TestStep::new("clock", "warn")
                        .code("skew")
                        .detail(skew.to_string()),
                ),
                Some(skew) => steps.push(
                    TestStep::new("clock", "fail")
                        .code("skew")
                        .detail(skew.to_string()),
                ),
                None => steps.push(TestStep::new("clock", "skip").code("unknown")),
            }
        }
        Err(error) => {
            let (state_label, code) = match &error {
                ha::ProbeError::NoKey => ("fail", "noKey".to_owned()),
                ha::ProbeError::Status(404) => ("fail", "haOff".to_owned()),
                ha::ProbeError::Status(401) => ("fail", "keyMismatch".to_owned()),
                ha::ProbeError::Status(412) => ("fail", "clockSkew".to_owned()),
                ha::ProbeError::Status(429) => ("fail", "locked".to_owned()),
                ha::ProbeError::Status(status) => ("fail", format!("status{status}")),
                ha::ProbeError::Sealed => ("fail", "keyMismatch".to_owned()),
                ha::ProbeError::Transport(_) => ("fail", "httpFailed".to_owned()),
            };
            let mut step = TestStep::new("auth", state_label).code(&code);
            if let ha::ProbeError::Transport(text) = error {
                step = step.detail(text);
            }
            steps.push(step);
            if code == "clockSkew" {
                steps.push(TestStep::new("clock", "fail").code("skew"));
            } else {
                skip_rest(&mut steps, &ALL[5..]);
            }
        }
    }
    result.steps = steps;
    result
}

/// `POST /api/ha/test`
pub(crate) async fn test_connection(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<TestRequest>,
) -> Result<Json<TestResult>, ApiError> {
    let url = match (request.url, request.node_id) {
        (Some(url), _) if !url.trim().is_empty() => url.trim().to_owned(),
        (_, Some(node_id)) => crate::ha_peer_url(&state, node_id.trim())
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?,
        _ => return Err(err(StatusCode::BAD_REQUEST, "url or nodeId required")),
    };
    record(
        &state,
        AuditEntry::success(&identity.username, "ha.test").target(&url),
    );
    let for_task = state.clone();
    let result = tokio::task::spawn_blocking(move || run_test(&for_task, &url))
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    Ok(Json(result))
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
    let caller = match crate::ha_peer_authorize(&state, &headers) {
        Ok(caller) => caller,
        Err(deny) => return deny.into_response(),
    };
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

// Diagnose-Paket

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

/// Peer-Seite: `GET /api/ha/peer-diag`, versiegelt.
pub(crate) async fn peer_diag(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(deny) = crate::ha_peer_authorize(&state, &headers) {
        return deny.into_response();
    }
    crate::ha_sealed(&state, &diag_part(&state))
}

/// `GET /api/ha/diagnostics`: Paket über alle Nodes.
pub(crate) async fn diagnostics(State(state): State<AppState>, identity: Identity) -> Response {
    let own = diag_part(&state);
    let for_task = state.clone();
    let peers = tokio::task::spawn_blocking(move || {
        for_task
            .ha
            .peers()
            .into_iter()
            .map(|peer| {
                let supported = peer
                    .peer_node_id
                    .as_deref()
                    .is_some_and(|id| peer_supports_tools(&for_task, id));
                let fetched = if supported {
                    for_task.ha.get_sealed_json(&peer.url, "api/ha/peer-diag")
                } else {
                    Err(PEER_TOO_OLD.to_owned())
                };
                match fetched {
                    Ok(part) => serde_json::json!({
                        "nodeId": peer.peer_node_id,
                        "url": peer.url,
                        "ok": true,
                        "data": part,
                    }),
                    Err(error) => serde_json::json!({
                        "nodeId": peer.peer_node_id,
                        "url": peer.url,
                        "ok": false,
                        "error": error,
                    }),
                }
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    record(
        &state,
        AuditEntry::success(&identity.username, "ha.diagnostics"),
    );
    let now = now_ms();
    let bundle = serde_json::json!({
        "kind": "justdns-ha-diagnostics",
        "generatedMs": now,
        "node": own,
        "peers": peers,
    });
    let id: String = state.ha.node_id().chars().take(8).collect();
    let filename = format!("justdns-ha-diagnose-{id}-{}.json", now / 1000);
    (
        [
            (header::CONTENT_TYPE, "application/json".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
        ],
        serde_json::to_vec_pretty(&bundle).unwrap_or_default(),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_target_handles_ports_and_ipv6() {
        assert_eq!(
            parse_target("http://192.168.1.5:8080"),
            Some(("192.168.1.5".into(), 8080))
        );
        assert_eq!(
            parse_target("https://dns.example/"),
            Some(("dns.example".into(), 443))
        );
        assert_eq!(
            parse_target("http://[fd00::1]:81/x"),
            Some(("fd00::1".into(), 81))
        );
        assert_eq!(
            parse_target("http://[fd00::1]"),
            Some(("fd00::1".into(), 80))
        );
        assert_eq!(parse_target("ftp://x"), None);
        assert_eq!(parse_target("192.168.1.5"), None);
        assert_eq!(parse_target("http://:80"), None);
        assert_eq!(parse_target("http://host:notaport"), None);
    }

    #[test]
    fn tcp_codes() {
        let refused = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        assert_eq!(tcp_code(&refused), "refused");
        let timeout = std::io::Error::from(std::io::ErrorKind::TimedOut);
        assert_eq!(tcp_code(&timeout), "timeout");
    }
}
