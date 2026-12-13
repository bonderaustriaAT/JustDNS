// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Read-only dashboard aggregates over the durable query log: the 24 h clock,
//! a free time range and the per-node cluster view.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Json;
use justdns_auth::Role;
use justdns_clients::ClientResolver;
use justdns_store::{ClientTally, OriginScope, SlotCount, Store, WindowTotals};
use serde::{Deserialize, Serialize};

use crate::{AppState, Identity};

const MINUTE_MS: i64 = 60_000;
const QUARTER_MS: i64 = 15 * MINUTE_MS;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;
const CLOCK_SLOTS: usize = 96;
const RESULT_TTL: Duration = Duration::from_secs(30);
/// Longer than a typical poll interval, so polling hits the cache.
const DAY_SUMMARY_TTL: Duration = Duration::from_secs(60);
/// Per-origin first/last row times, refreshed at most this often.
const EDGES_TTL: Duration = Duration::from_secs(600);
/// Max entries per result cache, oldest evicted first.
const RESULT_CACHE_MAX: usize = 32;
/// Longest accepted node id.
const NODE_ID_MAX: usize = 128;
const TOP_N: usize = 5;

/// Small TTL map, bounded, evicts expired then oldest entries.
struct TtlCache<K, V> {
    ttl: Duration,
    max: usize,
    inner: Mutex<TtlInner<K, V>>,
}

struct TtlInner<K, V> {
    seq: u64,
    map: HashMap<K, (Instant, u64, V)>,
}

impl<K: Clone + Eq + Hash, V: Clone> TtlCache<K, V> {
    fn new(ttl: Duration, max: usize) -> Self {
        Self {
            ttl,
            max: max.max(1),
            inner: Mutex::new(TtlInner {
                seq: 0,
                map: HashMap::new(),
            }),
        }
    }

    fn get(&self, key: &K) -> Option<V> {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner
            .map
            .get(key)
            .filter(|(at, _, _)| at.elapsed() < self.ttl)
            .map(|(_, _, value)| value.clone())
    }

    fn put(&self, key: K, value: V) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let ttl = self.ttl;
        inner.map.retain(|_, (at, _, _)| at.elapsed() < ttl);
        while inner.map.len() >= self.max && !inner.map.contains_key(&key) {
            let Some(oldest) = inner
                .map
                .iter()
                .min_by_key(|(_, (_, seq, _))| *seq)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            inner.map.remove(&oldest);
        }
        inner.seq += 1;
        let seq = inner.seq;
        inner.map.insert(key, (Instant::now(), seq, value));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .map
            .len()
    }
}

/// Oldest and newest row per origin (`''` = this node).
#[derive(Default)]
struct Edges(HashMap<String, (i64, i64)>);

impl Edges {
    fn first(&self, scope: &OriginScope) -> Option<i64> {
        match scope {
            OriginScope::All => self.0.values().map(|(first, _)| *first).min(),
            OriginScope::Local => self.0.get("").map(|(first, _)| *first),
            OriginScope::Node(id) => self.0.get(id).map(|(first, _)| *first),
        }
    }

    fn last(&self, origin: &str) -> Option<i64> {
        self.0.get(origin).map(|(_, last)| *last)
    }

    fn knows(&self, origin: &str) -> bool {
        self.0.contains_key(origin)
    }
}

type RangeKey = (OriginScope, i64, i64);

/// Short-lived caches for the dashboard aggregates.
#[derive(Clone)]
pub(crate) struct ClockCache(Arc<Caches>);

struct Caches {
    clock: TtlCache<RangeKey, ClockResponse>,
    range: TtlCache<RangeKey, RangeResponse>,
    figures: TtlCache<RangeKey, WindowFiguresResponse>,
    cluster: TtlCache<(i64, i64), ClusterResponse>,
    edges: TtlCache<(), Arc<Edges>>,
    /// Window plus raw tallies.
    tallies: TtlCache<(), Arc<(i64, i64, Vec<ClientTally>)>>,
    list_hits: TtlCache<(), Arc<ListHitsResponse>>,
    /// `/api/integration` figures, polled every 30 s or so.
    day: TtlCache<(), DaySummary>,
    /// One 24 h scan at a time on a cache miss.
    scan: tokio::sync::Mutex<()>,
}

impl Default for ClockCache {
    fn default() -> Self {
        Self(Arc::new(Caches {
            clock: TtlCache::new(RESULT_TTL, RESULT_CACHE_MAX),
            range: TtlCache::new(RESULT_TTL, RESULT_CACHE_MAX),
            figures: TtlCache::new(RESULT_TTL, RESULT_CACHE_MAX),
            cluster: TtlCache::new(RESULT_TTL, RESULT_CACHE_MAX),
            edges: TtlCache::new(EDGES_TTL, 1),
            tallies: TtlCache::new(RESULT_TTL, 1),
            list_hits: TtlCache::new(LIST_HITS_TTL, 1),
            day: TtlCache::new(DAY_SUMMARY_TTL, 1),
            scan: tokio::sync::Mutex::new(()),
        }))
    }
}

#[derive(Deserialize)]
pub(crate) struct RangeParams {
    from: Option<i64>,
    to: Option<i64>,
    node: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClockResponse {
    node_scope: String,
    /// Start of the oldest slot.
    from_ms: i64,
    /// End of the newest slot (exclusive).
    to_ms: i64,
    slot_minutes: i64,
    /// Oldest row in the log for this scope, `null` when empty.
    first_data_ms: Option<i64>,
    generated_ms: i64,
    slots: Vec<SlotCount>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TopClient {
    client: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    count: u64,
    blocked: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TopName {
    name: String,
    count: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RangeResponse {
    node_scope: String,
    /// Effective window after clamping, `[fromMs, toMs)`.
    from_ms: i64,
    to_ms: i64,
    total: u64,
    blocked: u64,
    cached: u64,
    upstream: u64,
    median_ms: Option<f64>,
    active_clients: u64,
    top_clients: Vec<TopClient>,
    top_blocked: Vec<TopName>,
}

/// Zwei Kennzahlen ueber das ganze Fenster, beide genaehert.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WindowFiguresResponse {
    node_scope: String,
    /// Effective window after clamping, `[fromMs, toMs)`.
    from_ms: i64,
    to_ms: i64,
    active_clients: u64,
    median_ms: Option<f64>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NodeHour {
    hour_ms: i64,
    total: u64,
    blocked: u64,
    cached: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClusterNode {
    node_id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    /// `primary` or `follower`; absent when no primary is designated.
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    is_self: bool,
    /// Last successful sync with this peer (peers only).
    #[serde(skip_serializing_if = "Option::is_none")]
    last_sync_ms: Option<u64>,
    total: u64,
    blocked: u64,
    cached: u64,
    upstream: u64,
    median_ms: Option<f64>,
    active_clients: u64,
    share: f64,
    last_row_ms: Option<i64>,
    hourly: Vec<NodeHour>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClusterResponse {
    ha_enabled: bool,
    from_ms: i64,
    to_ms: i64,
    generated_ms: i64,
    total: u64,
    nodes: Vec<ClusterNode>,
}

fn wall_ms() -> i64 {
    i64::try_from(crate::now_ms()).unwrap_or(i64::MAX)
}

/// `all` (default), `local`, or a node id; this node's own id means `local`.
fn parse_scope(raw: Option<&str>, own_id: &str) -> OriginScope {
    match raw.map(str::trim).unwrap_or("") {
        "" | "all" => OriginScope::All,
        "local" => OriginScope::Local,
        id if id == own_id => OriginScope::Local,
        id => OriginScope::Node(id.to_owned()),
    }
}

/// Parsed scope; a node id must be a known peer or a logged origin, else 400.
async fn resolve_scope(state: &AppState, raw: Option<&str>) -> Result<OriginScope, StatusCode> {
    let scope = parse_scope(raw, &state.ha.node_id());
    let OriginScope::Node(id) = &scope else {
        return Ok(scope);
    };
    if id.len() > NODE_ID_MAX {
        return Err(StatusCode::BAD_REQUEST);
    }
    let is_peer = state
        .ha
        .status()
        .peers
        .iter()
        .any(|peer| peer.peer_node_id.as_deref() == Some(id.as_str()));
    if is_peer || edges(state).await?.knows(id) {
        Ok(scope)
    } else {
        Err(StatusCode::BAD_REQUEST)
    }
}

/// Per-origin first/last rows, cached for [`EDGES_TTL`] (empty log not cached).
async fn edges(state: &AppState) -> Result<Arc<Edges>, StatusCode> {
    let cache = &state.clock_cache.0.edges;
    if let Some(edges) = cache.get(&()) {
        return Ok(edges);
    }
    let rows = blocking(&state.store, |store| store.origin_edges()).await?;
    let edges = Arc::new(Edges(
        rows.into_iter()
            .map(|row| (row.origin, (row.first_ms, row.last_ms)))
            .collect(),
    ));
    if !edges.0.is_empty() {
        cache.put((), edges.clone());
    }
    Ok(edges)
}

fn scope_label(scope: &OriginScope) -> String {
    match scope {
        OriginScope::All => "all".to_owned(),
        OriginScope::Local => "local".to_owned(),
        OriginScope::Node(id) => id.clone(),
    }
}

/// Window `[from, to)` of at most 24 h; defaults to the last 24 h.
/// `to` in `[0, now + 24 h]`, `from` in `[max(0, to - 24 h), to]`.
fn clamp_window(from: Option<i64>, to: Option<i64>, now: i64) -> (i64, i64) {
    let ceiling = now.saturating_add(DAY_MS).max(0);
    let to = to.unwrap_or(now).clamp(0, ceiling);
    let floor = to.saturating_sub(DAY_MS).max(0);
    let from = from.unwrap_or(floor).clamp(floor, to);
    (from, to)
}

fn floor_to(ms: i64, unit: i64) -> i64 {
    ms - ms.rem_euclid(unit)
}

/// Hour grid covering all of `[from, to)`: start and slot count (24, or 25
/// when a full day is not hour aligned).
fn hour_grid(from: i64, to: i64) -> (i64, usize) {
    let to = to.max(from);
    let round_up = if to.rem_euclid(HOUR_MS) == 0 {
        0
    } else {
        HOUR_MS
    };
    let end = floor_to(to, HOUR_MS).saturating_add(round_up);
    let start = floor_to(from, HOUR_MS).min(end.saturating_sub(24 * HOUR_MS));
    let slots = usize::try_from(end.saturating_sub(start) / HOUR_MS).unwrap_or(24);
    (start, slots)
}

/// Cache key for a window: scope plus both ends rounded down to the minute.
fn window_key(from: i64, to: i64) -> (i64, i64) {
    (floor_to(from, MINUTE_MS), floor_to(to, MINUTE_MS))
}

fn internal<E: std::fmt::Display>(error: E) -> StatusCode {
    tracing::warn!(%error, "dashboard aggregate failed");
    justdns_journal::transition(
        justdns_journal::Area::Querylog,
        "aggregate",
        false,
        "aggregate",
        format!("dashboard aggregate failed: {error}"),
    );
    StatusCode::INTERNAL_SERVER_ERROR
}

/// Blocking store read off the async executor.
async fn blocking<T, F>(store: &Store, read: F) -> Result<T, StatusCode>
where
    T: Send + 'static,
    F: FnOnce(&Store) -> Result<T, justdns_store::StoreError> + Send + 'static,
{
    let store = store.clone();
    let value = tokio::task::spawn_blocking(move || read(&store))
        .await
        .map_err(internal)?
        .map_err(internal)?;
    justdns_journal::transition(
        justdns_journal::Area::Querylog,
        "aggregate",
        true,
        "aggregate",
        "dashboard aggregates work again",
    );
    Ok(value)
}

/// Pick a slot size that keeps roughly 96-168 slots for the given window.
fn slot_ms_for_window(span_ms: i64) -> i64 {
    if span_ms <= DAY_MS {
        QUARTER_MS
    } else if span_ms <= 7 * DAY_MS {
        HOUR_MS
    } else if span_ms <= 14 * DAY_MS {
        2 * HOUR_MS
    } else {
        6 * HOUR_MS
    }
}

const MAX_CLOCK_WINDOW: i64 = 31 * DAY_MS;

/// `GET /api/stats/clock`: slot grid for a time window (default last 24 h).
/// Optional `from`/`to` as Unix ms; without them: last 24 h with 15 min slots.
/// `node=all` includes synced peer rows; unknown node ids answer 400.
pub(crate) async fn stats_clock(
    State(state): State<AppState>,
    Query(params): Query<RangeParams>,
) -> Result<Json<ClockResponse>, StatusCode> {
    let scope = resolve_scope(&state, params.node.as_deref()).await?;
    let now = wall_ms();
    let custom = params.from.is_some() || params.to.is_some();
    let (from, to, slot) = if custom {
        let ceiling = now.saturating_add(MAX_CLOCK_WINDOW).max(0);
        let t = params.to.unwrap_or(now).clamp(0, ceiling);
        let floor = t.saturating_sub(MAX_CLOCK_WINDOW).max(0);
        let f = params.from.unwrap_or(t.saturating_sub(DAY_MS)).clamp(floor, t);
        let slot = slot_ms_for_window(t - f);
        let t = floor_to(t, slot) + slot;
        let f = floor_to(f, slot);
        (f, t, slot)
    } else {
        let t = floor_to(now, QUARTER_MS) + QUARTER_MS;
        let f = t - QUARTER_MS * CLOCK_SLOTS as i64;
        (f, t, QUARTER_MS)
    };
    let (key_from, key_to) = window_key(from, to);
    let key = (scope.clone(), key_from, key_to);
    if let Some(cached) = state.clock_cache.0.clock.get(&key) {
        return Ok(Json(cached));
    }
    let read_scope = scope.clone();
    let slots = blocking(&state.store, move |store| {
        store.slot_counts(from, to, slot, &read_scope)
    })
    .await?;
    let first_data_ms = edges(&state).await?.first(&scope);
    let response = ClockResponse {
        node_scope: scope_label(&scope),
        from_ms: from,
        to_ms: to,
        slot_minutes: slot / MINUTE_MS,
        first_data_ms,
        generated_ms: now,
        slots,
    };
    state.clock_cache.0.clock.put(key, response.clone());
    Ok(Json(response))
}

/// `GET /api/stats/range`: totals and top lists over `[from, to)`, at most 24 h.
/// `node=all` includes synced peer rows; `upstream` excludes local and rewrite
/// answers. Cached 30 s per scope and minute.
pub(crate) async fn stats_range(
    State(state): State<AppState>,
    Query(params): Query<RangeParams>,
) -> Result<Json<RangeResponse>, StatusCode> {
    let scope = resolve_scope(&state, params.node.as_deref()).await?;
    let (from, to) = clamp_window(params.from, params.to, wall_ms());
    let (key_from, key_to) = window_key(from, to);
    let key = (scope.clone(), key_from, key_to);
    if let Some(cached) = state.clock_cache.0.range.get(&key) {
        return Ok(Json(cached));
    }
    let read_scope = scope.clone();
    let summary = blocking(&state.store, move |store| {
        store.window_summary(from, to, &read_scope, TOP_N)
    })
    .await?;
    let resolver = ClientResolver::new(state.clients.view());
    let top_clients = summary
        .top_clients
        .into_iter()
        .map(|tally| TopClient {
            name: tally.client.parse().ok().and_then(|ip| {
                resolver
                    .name_for(ip)
                    .map(str::to_owned)
                    .or_else(|| state.forwarder.ptr_name(ip))
            }),
            client: tally.client,
            count: tally.count,
            blocked: tally.blocked,
        })
        .collect();
    let totals = summary.totals;
    let response = RangeResponse {
        node_scope: scope_label(&scope),
        from_ms: from,
        to_ms: to,
        total: totals.total,
        blocked: totals.blocked,
        cached: totals.cached,
        upstream: totals.upstream,
        median_ms: totals.median_ms,
        active_clients: totals.active_clients,
        top_clients,
        top_blocked: summary
            .top_blocked
            .into_iter()
            .map(|(name, count)| TopName { name, count })
            .collect(),
    };
    state.clock_cache.0.range.put(key, response.clone());
    Ok(Json(response))
}

/// Window `[from, to)` of at most [`MAX_CLOCK_WINDOW`]; defaults to the last 24 h.
fn clamp_long_window(from: Option<i64>, to: Option<i64>, now: i64) -> (i64, i64) {
    let ceiling = now.saturating_add(MAX_CLOCK_WINDOW).max(0);
    let to = to.unwrap_or(now).clamp(0, ceiling);
    let floor = to.saturating_sub(MAX_CLOCK_WINDOW).max(0);
    let from = from
        .unwrap_or_else(|| to.saturating_sub(DAY_MS))
        .clamp(floor, to);
    (from, to)
}

/// `GET /api/stats/window-figures`: active clients and median handling time over
/// all of `[from, to)`, at most 31 days. `node=all` includes synced peer rows;
/// unknown node ids answer 400. Cached 30 s per scope and minute.
/// Both figures are approximated (constant-state aggregates).
pub(crate) async fn stats_window_figures(
    State(state): State<AppState>,
    Query(params): Query<RangeParams>,
) -> Result<Json<WindowFiguresResponse>, StatusCode> {
    let scope = resolve_scope(&state, params.node.as_deref()).await?;
    let (from, to) = clamp_long_window(params.from, params.to, wall_ms());
    let (key_from, key_to) = window_key(from, to);
    let key = (scope.clone(), key_from, key_to);
    if let Some(cached) = state.clock_cache.0.figures.get(&key) {
        return Ok(Json(cached));
    }
    let read_scope = scope.clone();
    let (active_clients, median_ms) = blocking(&state.store, move |store| {
        store.window_figures(from, to, &read_scope)
    })
    .await?;
    let response = WindowFiguresResponse {
        node_scope: scope_label(&scope),
        from_ms: from,
        to_ms: to,
        active_clients,
        median_ms,
    };
    state.clock_cache.0.figures.put(key, response.clone());
    Ok(Json(response))
}

#[derive(Clone, Serialize)]
pub(crate) struct TypeCountEntry {
    #[serde(rename = "type")]
    record_type: u16,
    count: u64,
}

/// `GET /api/stats/query-types`: query-type breakdown over `[from, to)`.
pub(crate) async fn stats_query_types(
    State(state): State<AppState>,
    Query(params): Query<RangeParams>,
) -> Result<Json<Vec<TypeCountEntry>>, StatusCode> {
    let scope = resolve_scope(&state, params.node.as_deref()).await?;
    let (from, to) = clamp_window(params.from, params.to, wall_ms());
    let read_scope = scope;
    let rows = blocking(&state.store, move |store| {
        store.query_type_counts(from, to, &read_scope)
    })
    .await?;
    let entries = rows
        .into_iter()
        .map(|(record_type, count)| TypeCountEntry { record_type, count })
        .collect();
    Ok(Json(entries))
}

#[derive(Clone, Serialize)]
pub(crate) struct ReasonCountEntry {
    reason: String,
    count: u64,
}

/// `GET /api/stats/block-reasons`: block-reason breakdown over `[from, to)`.
pub(crate) async fn stats_block_reasons(
    State(state): State<AppState>,
    Query(params): Query<RangeParams>,
) -> Result<Json<Vec<ReasonCountEntry>>, StatusCode> {
    let scope = resolve_scope(&state, params.node.as_deref()).await?;
    let (from, to) = clamp_window(params.from, params.to, wall_ms());
    let read_scope = scope;
    let rows = blocking(&state.store, move |store| {
        store.block_reason_counts(from, to, &read_scope)
    })
    .await?;
    let entries = rows
        .into_iter()
        .map(|(reason, count)| ReasonCountEntry { reason, count })
        .collect();
    Ok(Json(entries))
}

/// Last 24 h of the whole cluster, as the overview shows it (same cache as `stats_range`).
pub(crate) async fn cluster_day(state: &AppState) -> Result<DaySummary, StatusCode> {
    let caches = &state.clock_cache.0;
    if let Some(day) = caches.day.get(&()) {
        return Ok(day);
    }
    let _scan = caches.scan.lock().await;
    if let Some(day) = caches.day.get(&()) {
        return Ok(day);
    }
    let params = RangeParams {
        from: None,
        to: None,
        node: Some("all".to_owned()),
    };
    let Json(range) = stats_range(State(state.clone()), Query(params)).await?;
    let day = DaySummary {
        total: range.total,
        blocked: range.blocked,
        cached: range.cached,
        median_ms: range.median_ms,
        active_clients: range.active_clients,
        top_blocked: range.top_blocked.into_iter().next().map(|top| top.name),
    };
    caches.day.put((), day.clone());
    Ok(day)
}

/// Figures of [`cluster_day`].
#[derive(Clone)]
pub(crate) struct DaySummary {
    pub(crate) total: u64,
    pub(crate) blocked: u64,
    pub(crate) cached: u64,
    pub(crate) median_ms: Option<f64>,
    pub(crate) active_clients: u64,
    pub(crate) top_blocked: Option<String>,
}

/// Most clients the per-device share reads.
const SHARE_CLIENTS_MAX: usize = 5_000;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeviceShare {
    /// Named device target, or the bare address of an unnamed client.
    target: String,
    total: u64,
    blocked: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeviceShareResponse {
    from_ms: i64,
    to_ms: i64,
    devices: Vec<DeviceShare>,
}

/// `GET /api/clients/share`: total and blocked lookups per device over the last
/// 24 h, all nodes. Raw tallies cached 30 s; devices resolved per request.
pub(crate) async fn clients_share(
    State(state): State<AppState>,
) -> Result<Json<DeviceShareResponse>, StatusCode> {
    let cache = &state.clock_cache.0;
    let cached = match cache.tallies.get(&()) {
        Some(cached) => cached,
        None => {
            let _scan = cache.scan.lock().await;
            match cache.tallies.get(&()) {
                Some(cached) => cached,
                None => {
                    let to = wall_ms();
                    let from = to - DAY_MS;
                    let rows = blocking(&state.store, move |store| {
                        store.client_tallies(from, to, SHARE_CLIENTS_MAX)
                    })
                    .await?;
                    let entry = Arc::new((from, to, rows));
                    cache.tallies.put((), entry.clone());
                    entry
                }
            }
        }
    };
    let (from, to, ref tallies) = *cached;
    let resolver = ClientResolver::new(state.clients.view());
    let mut by_target: HashMap<String, (u64, u64)> = HashMap::new();
    for tally in tallies.iter() {
        let target = tally
            .client
            .parse()
            .ok()
            .and_then(|ip| resolver.resolve(ip).map(|device| device.target.clone()))
            .unwrap_or_else(|| tally.client.clone());
        let entry = by_target.entry(target).or_default();
        entry.0 += tally.count;
        entry.1 += tally.blocked;
    }
    let mut devices: Vec<DeviceShare> = by_target
        .into_iter()
        .map(|(target, (total, blocked))| DeviceShare {
            target,
            total,
            blocked,
        })
        .collect();
    devices.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.target.cmp(&b.target)));
    Ok(Json(DeviceShareResponse {
        from_ms: from,
        to_ms: to,
        devices,
    }))
}

/// Per-list hits are refreshed at most this often.
const LIST_HITS_TTL: Duration = Duration::from_secs(60);
/// Most list keys the per-list hits read.
const LIST_HITS_MAX: usize = 1_000;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListHit {
    /// List key: subscription id, `own` or `svc:<id>`. Alte Eintraege: `ads`, `malware`.
    list: String,
    count: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListHitsResponse {
    from_ms: i64,
    to_ms: i64,
    lists: Vec<ListHit>,
}

/// `GET /api/lists/hits`: blocked lookups per list, all nodes.
/// Optional `from`/`to` as Unix ms; without them: last 24 h (cached 60 s).
pub(crate) async fn lists_hits(
    State(state): State<AppState>,
    Query(params): Query<RangeParams>,
) -> Result<Json<ListHitsResponse>, StatusCode> {
    let now = wall_ms();
    let custom = params.from.is_some() || params.to.is_some();
    if !custom {
        if let Some(cached) = state.clock_cache.0.list_hits.get(&()) {
            return Ok(Json(cached.as_ref().clone()));
        }
        let _scan = state.clock_cache.0.scan.lock().await;
        if let Some(cached) = state.clock_cache.0.list_hits.get(&()) {
            return Ok(Json(cached.as_ref().clone()));
        }
    }
    let (from, to) = if custom {
        let ceiling = now.saturating_add(MAX_CLOCK_WINDOW).max(0);
        let t = params.to.unwrap_or(now).clamp(0, ceiling);
        let floor = t.saturating_sub(MAX_CLOCK_WINDOW).max(0);
        let f = params.from.unwrap_or(t.saturating_sub(DAY_MS)).clamp(floor, t);
        (f, t)
    } else {
        (now - DAY_MS, now)
    };
    let rows = blocking(&state.store, move |store| {
        store.list_hits(from, to, LIST_HITS_MAX)
    })
    .await?;
    let response = ListHitsResponse {
        from_ms: from,
        to_ms: to,
        lists: rows
            .into_iter()
            .map(|(list, count)| ListHit { list, count })
            .collect(),
    };
    if !custom {
        state
            .clock_cache
            .0
            .list_hits
            .put((), Arc::new(response.clone()));
    }
    Ok(Json(response))
}

/// Short display label for a peer url: host and port without scheme.
fn url_label(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.trim_end_matches('/').to_owned()
}

/// A node entry before the log figures are filled in.
struct NodeMeta {
    node_id: String,
    origin: String,
    name: String,
    url: Option<String>,
    version: Option<String>,
    is_self: bool,
    last_sync_ms: Option<u64>,
}

/// Below Admin: no peer url, version or sync time.
fn redact_for(mut response: ClusterResponse, role: Role) -> ClusterResponse {
    if !role.at_least(Role::Admin) {
        for node in response.nodes.iter_mut().filter(|node| !node.is_self) {
            node.url = None;
            node.version = None;
            node.last_sync_ms = None;
        }
    }
    response
}

/// `GET /api/cluster/stats`: per-node figures over `[from, to)`, at most 24 h,
/// with hourly buckets covering the whole window. `upstream` excludes local and
/// rewrite answers. Cached 30 s per minute; peer details for admins only.
pub(crate) async fn cluster_stats(
    State(state): State<AppState>,
    identity: Identity,
    Query(params): Query<RangeParams>,
) -> Result<Json<ClusterResponse>, StatusCode> {
    let now = wall_ms();
    let (from, to) = clamp_window(params.from, params.to, now);
    let key = window_key(from, to);
    if let Some(cached) = state.clock_cache.0.cluster.get(&key) {
        return Ok(Json(redact_for(cached, identity.role)));
    }
    let status = state.ha.status();
    let ha_enabled = status.enabled;
    let own_id = status.node_id.clone();

    let mut metas = vec![NodeMeta {
        node_id: own_id.clone(),
        origin: String::new(),
        name: state.config.get().instance_name,
        url: status.self_url.clone(),
        version: Some(status.version.clone()),
        is_self: true,
        last_sync_ms: None,
    }];
    if ha_enabled {
        for peer in &status.peers {
            let Some(id) = peer.peer_node_id.clone() else {
                continue;
            };
            if id == own_id || metas.iter().any(|m| m.node_id == id) {
                continue;
            }
            metas.push(NodeMeta {
                origin: id.clone(),
                node_id: id,
                name: url_label(&peer.url),
                url: Some(peer.url.clone()),
                version: peer.peer_version.clone(),
                is_self: false,
                last_sync_ms: peer.last_sync_ms,
            });
        }
    }

    let (grid_start, grid_slots) = hour_grid(from, to);
    let (summaries, mut hourly) = blocking(&state.store, move |store| {
        let summaries = store.origin_summaries(from, to)?;
        let hourly = store.slot_counts_by_origin(grid_start, HOUR_MS, grid_slots, from, to)?;
        Ok((summaries, hourly))
    })
    .await?;

    // Origins seen in the window that are no longer in the peer list.
    if ha_enabled {
        for summary in &summaries {
            if summary.origin.is_empty() || metas.iter().any(|m| m.origin == summary.origin) {
                continue;
            }
            metas.push(NodeMeta {
                node_id: summary.origin.clone(),
                origin: summary.origin.clone(),
                name: summary.origin.clone(),
                url: None,
                version: None,
                is_self: false,
                last_sync_ms: None,
            });
        }
    }

    let by_origin: HashMap<&str, &justdns_store::OriginSummary> =
        summaries.iter().map(|s| (s.origin.as_str(), s)).collect();
    // Newest row for nodes silent in the window, from the cached edges.
    let any_silent = metas
        .iter()
        .any(|m| !by_origin.contains_key(m.origin.as_str()));
    let silent_edges = if any_silent {
        Some(edges(&state).await?)
    } else {
        None
    };

    let primary_id = state.config.primary_node_id().trim().to_owned();
    let empty_hours: Vec<SlotCount> = (0..grid_slots)
        .map(|i| SlotCount {
            slot_ms: grid_start + i as i64 * HOUR_MS,
            ..SlotCount::default()
        })
        .collect();

    let mut nodes: Vec<ClusterNode> = metas
        .into_iter()
        .map(|meta| {
            let summary = by_origin.get(meta.origin.as_str());
            let totals = summary.map(|s| s.totals.clone()).unwrap_or_default();
            let last_row_ms = summary.and_then(|s| s.last_row_ms).or_else(|| {
                silent_edges
                    .as_ref()
                    .and_then(|edges| edges.last(&meta.origin))
            });
            let role = (ha_enabled && !primary_id.is_empty()).then(|| {
                if meta.node_id == primary_id {
                    "primary"
                } else {
                    "follower"
                }
            });
            let hours = hourly
                .remove(&meta.origin)
                .unwrap_or_else(|| empty_hours.clone());
            node_entry(meta, totals, role, last_row_ms, hours)
        })
        .collect();

    let total: u64 = nodes.iter().map(|n| n.total).sum();
    if total > 0 {
        for node in &mut nodes {
            node.share = node.total as f64 / total as f64;
        }
    }
    let response = ClusterResponse {
        ha_enabled,
        from_ms: from,
        to_ms: to,
        generated_ms: now,
        total,
        nodes,
    };
    state.clock_cache.0.cluster.put(key, response.clone());
    Ok(Json(redact_for(response, identity.role)))
}

fn node_entry(
    meta: NodeMeta,
    totals: WindowTotals,
    role: Option<&'static str>,
    last_row_ms: Option<i64>,
    hours: Vec<SlotCount>,
) -> ClusterNode {
    ClusterNode {
        node_id: meta.node_id,
        name: meta.name,
        url: meta.url,
        version: meta.version,
        role,
        is_self: meta.is_self,
        last_sync_ms: meta.last_sync_ms,
        total: totals.total,
        blocked: totals.blocked,
        cached: totals.cached,
        upstream: totals.upstream,
        median_ms: totals.median_ms,
        active_clients: totals.active_clients,
        share: 0.0,
        last_row_ms,
        hourly: hours
            .into_iter()
            .map(|slot| NodeHour {
                hour_ms: slot.slot_ms,
                total: slot.total,
                blocked: slot.blocked,
                cached: slot.cached,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_and_window_parsing() {
        assert_eq!(parse_scope(None, "me"), OriginScope::All);
        assert_eq!(parse_scope(Some("all"), "me"), OriginScope::All);
        assert_eq!(parse_scope(Some("local"), "me"), OriginScope::Local);
        assert_eq!(parse_scope(Some("me"), "me"), OriginScope::Local);
        assert_eq!(
            parse_scope(Some(" peer "), "me"),
            OriginScope::Node("peer".into())
        );

        let now = 10 * DAY_MS;
        assert_eq!(clamp_window(None, None, now), (9 * DAY_MS, now));
        assert_eq!(clamp_window(Some(0), Some(now), now), (9 * DAY_MS, now));
        assert_eq!(clamp_window(Some(100), Some(200), now), (100, 200));
        // Inverted window collapses to empty at `to`.
        assert_eq!(clamp_window(Some(500), Some(200), now), (200, 200));
        assert!(matches!(
            parse_scope(Some(&"x".repeat(200)), "me"),
            OriginScope::Node(_)
        ));
        assert_eq!(url_label("http://192.168.20.6:8080/"), "192.168.20.6:8080");
    }

    #[test]
    fn clamp_window_survives_extreme_params() {
        let now = 10 * DAY_MS;
        for from in [None, Some(i64::MIN), Some(-1), Some(0), Some(i64::MAX)] {
            for to in [None, Some(i64::MIN), Some(-1), Some(0), Some(i64::MAX)] {
                for now in [0, now, i64::MAX] {
                    let (f, t) = clamp_window(from, to, now);
                    assert!(0 <= f && f <= t, "{from:?} {to:?} {now}");
                    assert!(t - f <= DAY_MS);
                    assert!(t <= now.saturating_add(DAY_MS));
                    let (start, slots) = hour_grid(f, t);
                    assert!(slots == 24 || slots == 25);
                    assert!(start <= f);
                    let _ = window_key(f, t);
                }
            }
        }
        assert_eq!(
            clamp_window(Some(i64::MIN), Some(i64::MAX), now),
            (now, now + DAY_MS)
        );
        assert_eq!(clamp_window(Some(i64::MAX), Some(i64::MIN), now), (0, 0));
    }

    #[test]
    fn hour_grid_covers_the_whole_window() {
        let base = 1_000 * HOUR_MS;
        assert_eq!(hour_grid(base, base + DAY_MS), (base, 24));
        assert_eq!(hour_grid(base + 5, base + 5 + DAY_MS), (base, 25));
        assert_eq!(hour_grid(base + 5, base + 10), (base - 23 * HOUR_MS, 24));
    }

    #[test]
    fn ttl_cache_evicts_oldest_not_all() {
        let cache: TtlCache<u32, u32> = TtlCache::new(Duration::from_secs(60), 3);
        for i in 0..10 {
            cache.put(i, i);
        }
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(&9), Some(9));
        assert_eq!(cache.get(&8), Some(8));
        assert_eq!(cache.get(&0), None);
        cache.put(9, 90);
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(&9), Some(90));
    }
}
