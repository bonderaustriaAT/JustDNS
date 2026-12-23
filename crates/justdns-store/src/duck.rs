// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The durable query log, backed by DuckDB. Events are written in batches
//! through the appender and read back for history and to rehydrate the hot
//! in-memory view after a restart.
//!
//! Record and response codes are stored as plain `INTEGER`s: they are narrow
//! wire values, and keeping the schema to a handful of column types avoids
//! surprises when the appender matches Rust types to DuckDB's.

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use duckdb::{Connection, OptionalExt, ToSql, params, params_from_iter};

use std::collections::HashMap;

use crate::event::{
    DnssecStatus, PhishingFlag, QueryEvent, QuerySource, QueryTrace, QueryTransport,
    ReasonCategory,
};
use crate::recorder::{HourBucket, LATENCY_BOUNDS_MS, Stats};

/// One hour in milliseconds, used to bucket activity in SQL.
const HOUR_MS: i64 = 3_600_000;
/// Width of one retention-prune slice.
const PRUNE_SLICE_MS: i64 = 6 * HOUR_MS;
/// History probe windows tried before an unbounded scan (see [`DuckReader::query`]).
const HISTORY_PROBE_SPANS_MS: [i64; 2] = [24 * HOUR_MS, 7 * 24 * HOUR_MS];
/// Fallback client address for a log row with an unparseable address.
const UNKNOWN_CLIENT: IpAddr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS queries (
    at_ms         BIGINT  NOT NULL,
    client        VARCHAR NOT NULL,
    name          VARCHAR NOT NULL,
    record_type   INTEGER NOT NULL,
    response_code INTEGER NOT NULL,
    source        VARCHAR NOT NULL,
    duration_ms   BIGINT  NOT NULL,
    answers       INTEGER NOT NULL,
    addresses     VARCHAR DEFAULT '',
    resolver      VARCHAR DEFAULT '',
    dnssec        VARCHAR DEFAULT '',
    origin        VARCHAR DEFAULT '',
    phishing      VARCHAR DEFAULT '',
    block_reason  VARCHAR DEFAULT '',
    reason        VARCHAR DEFAULT '',
    trace         VARCHAR DEFAULT '',
    block_list    VARCHAR DEFAULT '',
    transport     VARCHAR DEFAULT ''
);";

/// Schema upgrades for a log written by an older build, applied in order. Each
/// column added after the first release gains an empty default on an existing
/// file, so its old rows read back as having no value. `addresses` holds the IPs
/// a query resolved to; `resolver` holds the upstream that answered (empty for a
/// cache, block or local answer). Both are nullable because DuckDB will not add
/// a NOT NULL column with `IF NOT EXISTS`; every write still sets them.
/// `origin` holds the node a row came from: empty for a locally answered query
/// (the only kind before high-availability query-log sync), or a peer's node id
/// for a row pulled from that peer over the mesh. It lets the history show each
/// row's node and keeps the node-local views (rehydrated from `origin = ''`)
/// apart from the unioned explorer. `phishing` holds the phishing detector's
/// verdict for a row — empty when it did not fire — so the history can show the
/// warn/block marker the live view does.
const MIGRATIONS: &str = "\
    ALTER TABLE queries ADD COLUMN IF NOT EXISTS addresses VARCHAR DEFAULT '';
    ALTER TABLE queries ADD COLUMN IF NOT EXISTS resolver VARCHAR DEFAULT '';
    ALTER TABLE queries ADD COLUMN IF NOT EXISTS dnssec VARCHAR DEFAULT '';
    ALTER TABLE queries ADD COLUMN IF NOT EXISTS origin VARCHAR DEFAULT '';
    ALTER TABLE queries ADD COLUMN IF NOT EXISTS phishing VARCHAR DEFAULT '';
    ALTER TABLE queries ADD COLUMN IF NOT EXISTS block_reason VARCHAR DEFAULT '';
    ALTER TABLE queries ADD COLUMN IF NOT EXISTS reason VARCHAR DEFAULT '';
    ALTER TABLE queries ADD COLUMN IF NOT EXISTS trace VARCHAR DEFAULT '';";

/// Optional column: list key behind a block.
const BLOCK_LIST_MIGRATION: &str =
    "ALTER TABLE queries ADD COLUMN IF NOT EXISTS block_list VARCHAR DEFAULT '';";

/// Optional column: transport the query came in on (`plain`, `dot`, `doh`).
const TRANSPORT_MIGRATION: &str =
    "ALTER TABLE queries ADD COLUMN IF NOT EXISTS transport VARCHAR DEFAULT '';";

/// The columns every write fills, by name. Named, not positional, so a log that
/// a newer build extended with more columns still takes writes from this one
/// (the extra columns get their defaults), which keeps a rollback working.
const INSERT_COLUMNS: [&str; 16] = [
    "at_ms",
    "client",
    "name",
    "record_type",
    "response_code",
    "source",
    "duration_ms",
    "answers",
    "addresses",
    "resolver",
    "dnssec",
    "origin",
    "phishing",
    "block_reason",
    "reason",
    "trace",
];

/// The columns read for the list and the hot-view rehydration. `reason` (the
/// one-glance tag category) is here; `trace` is deliberately not, so a list read
/// never pulls the heavy per-query trace into memory. The trace is read on its
/// own, for one entry, by [`DuckStore::trace_for`].
const SELECT_COLUMNS: &str = "at_ms, client, name, record_type, response_code, source, \
    duration_ms, answers, addresses, resolver, dnssec, phishing, block_reason, reason";

/// Cap DuckDB's memory and thread use, and point its temp spill at `temp_dir`, so
/// a heavy aggregate (a report over a day or week) cannot take the process down.
///
/// DuckDB otherwise sizes its memory budget from the **host's** total RAM and
/// ignores a container's cgroup limit, so in a memory-capped node a report query
/// grows past the cgroup limit and is OOM-killed before DuckDB ever spills — the
/// node drops for the few seconds Docker needs to restart it. With an explicit
/// `memory_limit` and a `temp_directory` on the data volume, an aggregate that
/// exceeds the budget spills to disk (or fails cleanly) instead of being killed.
///
/// All settings are best-effort: a PRAGMA an older DuckDB rejects is skipped, so
/// configuring the limits never stops the log from opening.
fn apply_runtime_limits(conn: &Connection, temp_dir: Option<&Path>) -> u64 {
    if let Some(dir) = temp_dir {
        let escaped = dir.to_string_lossy().replace('\'', "''");
        if let Err(error) = conn.execute_batch(&format!("PRAGMA temp_directory='{escaped}';")) {
            tracing::warn!(%error, "query log: temp_directory not set");
        }
    }
    let limit_mb = duckdb_memory_limit_mb();
    let _ = conn.execute_batch(&format!("PRAGMA memory_limit='{limit_mb}MB';"));
    let threads = duckdb_threads();
    let _ = conn.execute_batch(&format!("PRAGMA threads={threads};"));
    limit_mb
}

/// Kurzzeit-Limit beim Leeren des Puffer-Caches.
const RELEASE_LIMIT_MB: u64 = 16;

/// DuckDB-Budget in MB: `JUSTDNS_DUCKDB_MEMORY_MB`, sonst 1/4 von cgroup-Limit
/// bzw. Host-RAM, 128..1024 MB, ohne lesbaren Wert 256. Nur Spitze bei Reports,
/// im Leerlauf leert `release_memory` den Cache.
fn duckdb_memory_limit_mb() -> u64 {
    if let Ok(raw) = std::env::var("JUSTDNS_DUCKDB_MEMORY_MB") {
        if let Ok(mb) = raw.trim().parse::<u64>() {
            return mb.max(MIN_BUDGET_MB);
        }
    }
    let total_mb = cgroup_memory_limit_bytes()
        .map(|bytes| bytes / (1024 * 1024))
        .or_else(|| host_mem_total_kb().map(|kb| kb / 1024));
    budget_mb(total_mb)
}

const MIN_BUDGET_MB: u64 = 128;
const MAX_BUDGET_MB: u64 = 1024;
/// Ohne lesbares RAM-Limit.
const DEFAULT_BUDGET_MB: u64 = 256;

/// Budget aus dem verfuegbaren RAM in MB.
fn budget_mb(total_mb: Option<u64>) -> u64 {
    match total_mb {
        Some(mb) if mb > 0 => (mb / 4).clamp(MIN_BUDGET_MB, MAX_BUDGET_MB),
        _ => DEFAULT_BUDGET_MB,
    }
}

/// `MemTotal` from /proc/meminfo in kB, `None` off Linux or when unreadable.
fn host_mem_total_kb() -> Option<u64> {
    let raw = std::fs::read_to_string("/proc/meminfo").ok()?;
    raw.lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
}

/// How many threads DuckDB may use: the available parallelism, capped so a report
/// cannot fan out into a large per-thread memory spike. Falls back to a small
/// default when the parallelism cannot be read.
fn duckdb_threads() -> u64 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u64)
        .unwrap_or(2)
        .clamp(1, 2)
}

/// The container's memory limit in bytes, from the cgroup (v2 then v1), or `None`
/// when there is no limit or it cannot be read (e.g. on a non-Linux host). A v1
/// "unlimited" is a near-`u64::MAX` sentinel, so an implausibly large value is
/// treated as no limit.
fn cgroup_memory_limit_bytes() -> Option<u64> {
    if let Ok(raw) = std::fs::read_to_string("/sys/fs/cgroup/memory.max") {
        let trimmed = raw.trim();
        if trimmed == "max" {
            return None;
        }
        if let Ok(value) = trimmed.parse::<u64>() {
            if value > 0 {
                return Some(value);
            }
        }
    }
    if let Ok(raw) = std::fs::read_to_string("/sys/fs/cgroup/memory/memory.limit_in_bytes") {
        if let Ok(value) = raw.trim().parse::<u64>() {
            if value > 0 && value < (1u64 << 62) {
                return Some(value);
            }
        }
    }
    None
}

/// Errors from the DuckDB query log.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// An error returned by DuckDB.
    #[error("duckdb: {0}")]
    Duck(#[from] duckdb::Error),
    /// A local I/O or thread error around the log.
    #[error("{0}")]
    Io(String),
}

/// The persistent query log.
pub struct DuckStore {
    conn: Connection,
    /// Whether the log has the `block_list` column.
    has_block_list: bool,
    /// Whether the log has the `transport` column.
    has_transport: bool,
    /// Gesetztes `memory_limit`, Ziel nach [`DuckStore::release_memory`].
    memory_limit_mb: u64,
}

impl DuckStore {
    /// Open (creating if needed) the query log at `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        let conn = Connection::open(path)?;
        // Spill heavy aggregates to disk next to the database. Point DuckDB's temp
        // directory at the data volume so a report that exceeds the memory budget
        // spills instead of being killed.
        let temp_dir = path.parent().map(|parent| parent.join("duck-tmp"));
        if let Some(dir) = temp_dir.as_deref() {
            // Best-effort: if the directory cannot be created DuckDB falls back to
            // its own default, so a failure here must not stop the log from opening.
            if let Err(error) = std::fs::create_dir_all(dir) {
                tracing::warn!(%error, dir = %dir.display(), "query log: no spill directory, large queries may fail");
            }
        }
        let memory_limit_mb = apply_runtime_limits(&conn, temp_dir.as_deref());
        Self::from_connection(conn, memory_limit_mb)
    }

    /// Open an in-memory query log, used for tests.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        let memory_limit_mb = apply_runtime_limits(&conn, None);
        Self::from_connection(conn, memory_limit_mb)
    }

    fn from_connection(conn: Connection, memory_limit_mb: u64) -> Result<Self, StoreError> {
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(MIGRATIONS)?;
        if let Err(error) = conn.execute_batch(BLOCK_LIST_MIGRATION) {
            tracing::warn!(%error, "query log: column block_list not added, per-list hits off");
        }
        if let Err(error) = conn.execute_batch(TRANSPORT_MIGRATION) {
            tracing::warn!(%error, "query log: column transport not added, transport filter off");
        }
        let has_block_list = has_column(&conn, "block_list");
        let has_transport = has_column(&conn, "transport");
        Ok(Self {
            conn,
            has_block_list,
            has_transport,
            memory_limit_mb,
        })
    }

    /// Append a batch of locally answered events to the log (empty `origin`).
    pub fn insert_batch(&self, events: &[QueryEvent]) -> Result<(), StoreError> {
        self.insert_rows(events.iter().map(|event| (event, "")))
    }

    /// Append a batch of events pulled from a peer, all tagged with that peer's
    /// `origin` node id so they read back as that node's rows in the explorer and
    /// stay out of the node-local, `origin = ''` views.
    pub fn insert_remote(&self, origin: &str, events: &[QueryEvent]) -> Result<(), StoreError> {
        self.insert_rows(events.iter().map(|event| (event, origin)))
    }

    /// Append a batch of rows that may mix origins (the writer interleaves locally
    /// answered queries and peer-ingested rows on one queue).
    pub fn insert_mixed(&self, rows: &[(QueryEvent, String)]) -> Result<(), StoreError> {
        self.insert_rows(rows.iter().map(|(event, origin)| (event, origin.as_str())))
    }

    /// Append rows, each with its own `origin`, through an appender bound to
    /// [`INSERT_COLUMNS`] by name.
    fn insert_rows<'a, I>(&self, rows: I) -> Result<(), StoreError>
    where
        I: IntoIterator<Item = (&'a QueryEvent, &'a str)>,
    {
        let mut appender = self.conn.appender("queries")?;
        for column in INSERT_COLUMNS {
            appender.add_column(column)?;
        }
        if self.has_block_list {
            appender.add_column("block_list")?;
        }
        if self.has_transport {
            appender.add_column("transport")?;
        }
        let mut any = false;
        for (event, origin) in rows {
            any = true;
            let client = event.client.to_string();
            let addresses = join_addresses(&event.addresses);
            let resolver = event.resolver.as_deref().unwrap_or("");
            let dnssec = event.dnssec.map(DnssecStatus::label).unwrap_or("");
            let phishing = event
                .phishing
                .as_ref()
                .map(PhishingFlag::label)
                .unwrap_or_default();
            let block_reason = event.block_reason.as_deref().unwrap_or("");
            let reason = event.reason.map(ReasonCategory::label).unwrap_or("");
            // The full trace is serialized to its own column as JSON. It is never
            // read back on the list path, only for one entry on demand, so it does
            // not weigh on the common reads.
            let trace = event
                .trace
                .as_ref()
                .and_then(|trace| serde_json::to_string(trace).ok())
                .unwrap_or_default();
            let record_type = i32::from(event.record_type);
            let response_code = i32::from(event.response_code);
            let source = event.source.label();
            let duration_ms = i64::from(event.duration_ms);
            let answers = i32::from(event.answers);
            let block_list = event.block_list.as_deref().unwrap_or("");
            let transport = event.transport.map(QueryTransport::label).unwrap_or("");
            let mut row: Vec<&dyn ToSql> = vec![
                &event.at_ms,
                &client,
                &event.name,
                &record_type,
                &response_code,
                &source,
                &duration_ms,
                &answers,
                &addresses,
                &resolver,
                &dnssec,
                &origin,
                &phishing,
                &block_reason,
                &reason,
                &trace,
            ];
            if self.has_block_list {
                row.push(&block_list);
            }
            if self.has_transport {
                row.push(&transport);
            }
            appender.append_row(row.as_slice())?;
        }
        if any {
            appender.flush()?;
        }
        Ok(())
    }

    /// Delete every row older than `cutoff_ms` (all origins), enforcing the
    /// configured query-log retention window. Returns how many rows were removed.
    pub fn prune_before(&self, cutoff_ms: i64) -> Result<usize, StoreError> {
        let (removed, _) = self.prune_before_chunked(cutoff_ms, None)?;
        Ok(removed)
    }

    /// Like [`Self::prune_before`], but in [`PRUNE_SLICE_MS`] slices, oldest first,
    /// stopping once `budget` has elapsed. Returns the rows removed and whether
    /// the prune reached `cutoff_ms`; a partial prune is resumed by calling again.
    pub fn prune_before_chunked(
        &self,
        cutoff_ms: i64,
        budget: Option<std::time::Duration>,
    ) -> Result<(usize, bool), StoreError> {
        let started = std::time::Instant::now();
        let mut removed = 0usize;
        loop {
            let oldest: Option<i64> = self.conn.query_row(
                "SELECT MIN(at_ms) FROM queries WHERE at_ms < ?",
                params![cutoff_ms],
                |row| row.get(0),
            )?;
            let Some(oldest) = oldest else {
                return Ok((removed, true));
            };
            let upto = oldest.saturating_add(PRUNE_SLICE_MS).min(cutoff_ms);
            removed += self
                .conn
                .execute("DELETE FROM queries WHERE at_ms < ?", params![upto])?;
            if upto >= cutoff_ms {
                return Ok((removed, true));
            }
            if budget.is_some_and(|budget| started.elapsed() >= budget) {
                return Ok((removed, false));
            }
        }
    }

    /// Belegung des DuckDB-Puffer-Pools in Bytes.
    pub fn memory_usage_bytes(&self) -> Result<u64, StoreError> {
        let used: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(memory_usage_bytes), 0)::BIGINT FROM duckdb_memory()",
            [],
            |row| row.get(0),
        )?;
        Ok(u64::try_from(used).unwrap_or(0))
    }

    /// Puffer-Cache leeren: Limit kurz auf [`RELEASE_LIMIT_MB`], dann zurueck.
    /// Nur ohne laufende Abfrage aufrufen, sonst kann diese am Kurzzeit-Limit
    /// scheitern. Limit wird immer zurueckgesetzt, Fehler nur dabei. Liefert die
    /// Belegung danach.
    pub fn release_memory(&self) -> Result<u64, StoreError> {
        let lowered = self
            .conn
            .execute_batch(&format!("PRAGMA memory_limit='{RELEASE_LIMIT_MB}MB';"));
        self.conn.execute_batch(&format!(
            "PRAGMA memory_limit='{}MB';",
            self.memory_limit_mb
        ))?;
        if let Err(error) = lowered {
            // Nicht genug raeumbar: kein Fehler, naechster Takt.
            tracing::debug!(%error, "query log: cache only partly released");
        }
        self.memory_usage_bytes()
    }

    /// Clone a read-only handle onto the same in-process database. The clone
    /// shares the live DuckDB instance the writer owns, so it sees every row the
    /// writer has already flushed (a new row shows up within one flush interval).
    /// Opening a second [`Connection`] on the file path instead would deadlock on
    /// the file lock, so the clone is the only way to read while the writer runs.
    pub fn reader(&self) -> Result<DuckReader, StoreError> {
        Ok(DuckReader {
            conn: self.conn.try_clone()?,
            has_block_list: self.has_block_list,
            has_transport: self.has_transport,
        })
    }

    /// The most recent events, newest first, up to `limit`.
    pub fn recent(&self, limit: usize) -> Result<Vec<QueryEvent>, StoreError> {
        let transport = transport_column(self.has_transport);
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SELECT_COLUMNS}, {transport} FROM queries WHERE origin = '' \
             ORDER BY at_ms DESC LIMIT ?"
        ))?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let events = stmt
            .query_map([limit], |row| {
                let mut event = row_to_event(row)?;
                event.transport = row
                    .get::<_, Option<String>>(14)?
                    .as_deref()
                    .and_then(QueryTransport::from_label);
                Ok(event)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(events)
    }

    /// Running totals over the whole log.
    pub fn stats(&self) -> Result<Stats, StoreError> {
        let stats = self.conn.query_row(
            "SELECT
                COUNT(*),
                COUNT(*) FILTER (WHERE source = 'cache'),
                COUNT(*) FILTER (WHERE source = 'upstream'),
                COUNT(*) FILTER (WHERE source IN ('local', 'rewrite')),
                COUNT(*) FILTER (WHERE source = 'blocked'),
                COUNT(*) FILTER (WHERE response_code = 3),
                COUNT(*) FILTER (WHERE response_code = 2),
                COUNT(*) FILTER (WHERE dnssec = 'secure'),
                COUNT(*) FILTER (WHERE dnssec = 'insecure'),
                COUNT(*) FILTER (WHERE dnssec = 'bogus'),
                COUNT(*) FILTER (WHERE dnssec = 'indeterminate'),
                COUNT(*) FILTER (WHERE record_type = 1),
                COUNT(*) FILTER (WHERE record_type = 28),
                COUNT(*) FILTER (WHERE record_type = 65),
                COUNT(*) FILTER (WHERE record_type = 12),
                COUNT(*) FILTER (WHERE record_type NOT IN (1, 28, 65, 12)),
                COUNT(*) FILTER (WHERE reason = 'blocklist'),
                COUNT(*) FILTER (WHERE reason = 'phishing'),
                COUNT(*) FILTER (WHERE reason = 'threat_ip'),
                COUNT(*) FILTER (WHERE reason = 'justgeo'),
                COUNT(*) FILTER (WHERE phishing LIKE '%nrd%')
             FROM queries WHERE origin = ''",
            [],
            |row| {
                Ok(Stats {
                    total: count(row, 0)?,
                    cache_hits: count(row, 1)?,
                    upstream: count(row, 2)?,
                    local: count(row, 3)?,
                    blocked: count(row, 4)?,
                    nxdomain: count(row, 5)?,
                    servfail: count(row, 6)?,
                    dnssec_secure: count(row, 7)?,
                    dnssec_insecure: count(row, 8)?,
                    dnssec_bogus: count(row, 9)?,
                    dnssec_indeterminate: count(row, 10)?,
                    by_type_a: count(row, 11)?,
                    by_type_aaaa: count(row, 12)?,
                    by_type_https: count(row, 13)?,
                    by_type_ptr: count(row, 14)?,
                    by_type_other: count(row, 15)?,
                    blocked_by_blocklist: count(row, 16)?,
                    blocked_by_phishing: count(row, 17)?,
                    blocked_by_threat_ip: count(row, 18)?,
                    blocked_by_geo: count(row, 19)?,
                    nrd_hits: count(row, 20)?,
                })
            },
        )?;
        Ok(stats)
    }

    /// The most recent 24 hours of activity, oldest hour first, with the extra
    /// per-hour tallies the statistics view needs: blocked count, summed handling
    /// time and per-client counts. Used to rehydrate the hot view on startup so a
    /// restart continues the day's figures instead of counting from zero.
    /// `since_ms` drops older hours (wall-clock day window); `None` keeps the
    /// newest 24 hours that saw traffic.
    pub(crate) fn day_buckets(&self, since_ms: Option<i64>) -> Result<Vec<HourBucket>, StoreError> {
        // Per-hour totals for the most recent 24 hours that saw traffic. The
        // handling-time sum covers every query, cache hits included, matching the
        // hot view. SUM is cast back to BIGINT so it reads as an i64 (DuckDB
        // widens a BIGINT sum to HUGEINT otherwise); per-hour handling time never
        // approaches i64.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT at_ms - (at_ms % {HOUR_MS}) AS hour,
                    COUNT(*),
                    COUNT(*) FILTER (WHERE source = 'blocked'),
                    CAST(COALESCE(SUM(duration_ms), 0) AS BIGINT)
             FROM queries WHERE origin = '' AND at_ms >= ?
             GROUP BY hour ORDER BY hour DESC LIMIT 24"
        ))?;
        let mut buckets = stmt
            .query_map([since_ms.unwrap_or(i64::MIN)], |row| {
                let mut bucket = HourBucket::new(row.get::<_, i64>(0)?);
                bucket.count = count(row, 1)?;
                bucket.blocked = count(row, 2)?;
                bucket.duration_sum_ms = count(row, 3)?;
                Ok(bucket)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        buckets.reverse(); // oldest hour first, matching the hot view

        // Seed per-client counts for exactly those hours. The oldest kept hour is
        // the cutoff; ordering by count puts the busiest clients first so they win
        // the per-hour cap when an hour has more distinct clients than it keeps.
        if let Some(cutoff) = buckets.first().map(|bucket| bucket.hour_ms) {
            let index: HashMap<i64, usize> = buckets
                .iter()
                .enumerate()
                .map(|(i, bucket)| (bucket.hour_ms, i))
                .collect();
            let mut stmt = self.conn.prepare(&format!(
                "SELECT at_ms - (at_ms % {HOUR_MS}) AS hour, client, COUNT(*)
                 FROM queries WHERE origin = '' AND at_ms >= ?
                 GROUP BY hour, client ORDER BY hour, COUNT(*) DESC"
            ))?;
            let rows = stmt.query_map([cutoff], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    count(row, 2)?,
                ))
            })?;
            for row in rows {
                let (hour, client, count) = row?;
                if let Some(&i) = index.get(&hour) {
                    let client = client.parse().unwrap_or(UNKNOWN_CLIENT);
                    buckets[i].add_client(client, count);
                }
            }

            // Seed per-client, per-domain counts for the per-client top-domains
            // view. Ordering by count puts the busiest domains first so they win
            // the per-client cap when a client visited more distinct names in an
            // hour than are kept. Global nach Anzahl: haeufigste Eintraege
            // gewinnen auch den Stunden-Deckel.
            let mut stmt = self.conn.prepare(&format!(
                "SELECT at_ms - (at_ms % {HOUR_MS}) AS hour, client, name, COUNT(*)
                 FROM queries WHERE origin = '' AND at_ms >= ?
                 GROUP BY hour, client, name ORDER BY hour, COUNT(*) DESC"
            ))?;
            let rows = stmt.query_map([cutoff], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    count(row, 3)?,
                ))
            })?;
            for row in rows {
                let (hour, client, name, count) = row?;
                if let Some(&i) = index.get(&hour) {
                    let client = client.parse().unwrap_or(UNKNOWN_CLIENT);
                    buckets[i].add_domain(client, &name, count);
                }
            }

            // Seed the per-hour latency histogram from every query, binned
            // exactly as the hot view bins a live answer (see `latency_bin`), so
            // the day's median and p95 survive a restart.
            let bin_case = latency_bin_case("duration_ms");
            let mut stmt = self.conn.prepare(&format!(
                "SELECT at_ms - (at_ms % {HOUR_MS}) AS hour, {bin_case} AS bin, COUNT(*)
                 FROM queries WHERE origin = '' AND at_ms >= ?
                 GROUP BY hour, bin"
            ))?;
            let rows = stmt.query_map([cutoff], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, count(row, 2)?))
            })?;
            for row in rows {
                let (hour, bin, count) = row?;
                if let (Some(&i), Ok(bin)) = (index.get(&hour), usize::try_from(bin)) {
                    if let Some(slot) = buckets[i].latency_hist.get_mut(bin) {
                        *slot += count;
                    }
                }
            }

            // Seed per-resolver answer counts and summed handling time for the
            // per-resolver response-time view. Only upstream answers carry a
            // resolver, so rows without one are skipped; ordering by count puts
            // the busiest resolvers first so they win the per-hour cap.
            let mut stmt = self.conn.prepare(&format!(
                "SELECT at_ms - (at_ms % {HOUR_MS}) AS hour, resolver, COUNT(*),
                        CAST(COALESCE(SUM(duration_ms), 0) AS BIGINT)
                 FROM queries WHERE origin = '' AND at_ms >= ? AND resolver <> ''
                 GROUP BY hour, resolver ORDER BY hour, COUNT(*) DESC"
            ))?;
            let rows = stmt.query_map([cutoff], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    count(row, 2)?,
                    count(row, 3)?,
                ))
            })?;
            for row in rows {
                let (hour, resolver, count, duration_sum) = row?;
                if let Some(&i) = index.get(&hour) {
                    buckets[i].seed_resolver(&resolver, count, duration_sum);
                }
            }

            // Seed each resolver's latency histogram, binned exactly as the hot
            // view bins a live answer, so the per-resolver median and p95 survive
            // a restart. Reuses the same `bin_case` as the overall histogram.
            let mut stmt = self.conn.prepare(&format!(
                "SELECT at_ms - (at_ms % {HOUR_MS}) AS hour, resolver, {bin_case} AS bin, COUNT(*)
                 FROM queries WHERE origin = '' AND at_ms >= ? AND resolver <> ''
                 GROUP BY hour, resolver, bin"
            ))?;
            let rows = stmt.query_map([cutoff], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    count(row, 3)?,
                ))
            })?;
            for row in rows {
                let (hour, resolver, bin, count) = row?;
                if let (Some(&i), Ok(bin)) = (index.get(&hour), usize::try_from(bin)) {
                    buckets[i].seed_resolver_bin(&resolver, bin, count);
                }
            }
        }

        Ok(buckets)
    }
}

/// A keyset-pagination cursor into the history: the `(at_ms, rowid)` of the
/// last row of the page just read. The next page asks for rows strictly older
/// than it, which is stable even when many rows share an `at_ms`.
pub type Cursor = (i64, i64);

/// Which phishing hits a history query keeps. The detector stores its verdict as
/// `"<mode>:<kind>[:<brand>]"` (for example `warn:nrd` or `block:lookalike:PayPal`)
/// and an empty string when it did not fire, so each variant is a plain prefix
/// test on the `phishing` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhishingFilter {
    /// Any phishing hit, warned or blocked.
    Any,
    /// Only warn-mode hits (the answer was left unchanged).
    Warn,
    /// Only block-mode hits (the query was refused).
    Block,
}

/// A server-side filter over the durable query log. Every field is optional; a
/// default filter (with a `limit`) matches the whole log, newest first.

#[derive(Debug, Default, Clone)]
pub struct QueryFilter {
    /// Keyset cursor: return only rows strictly older than this `(at_ms, rowid)`.
    pub before: Option<Cursor>,
    /// Lower bound on `at_ms`, inclusive.
    pub start_ms: Option<i64>,
    /// Upper bound on `at_ms`, inclusive.
    pub end_ms: Option<i64>,
    /// Match any of these sources (OR); empty matches any source.
    pub sources: Vec<QuerySource>,
    /// Match any of these transports (OR); empty matches any transport. Rows
    /// without a transport (written before the column) match none, and so does
    /// every row when the log has no transport column at all.
    pub transports: Vec<QueryTransport>,
    /// Match this record type, by its numeric wire value.
    pub record_type: Option<u16>,
    /// Match this response code, by its numeric wire value.
    pub response_code: Option<u16>,
    /// Match this resolver label exactly.
    pub resolver: Option<String>,
    /// Match this origin exactly: `Some("")` is this node's own rows, `Some(id)` a
    /// specific peer's, `None` every node. Lets the explorer filter by node.
    pub origin: Option<String>,
    /// Restrict to these client addresses (the log's `client` text). `None` means
    /// no restriction; `Some(list)` matches `client IN (list)`, and an **empty**
    /// list matches nothing — the explorer uses it when a device- or group-filter
    /// resolves to no observed client, so the result is honestly empty rather than
    /// unfiltered. The web layer fills this from the device/group catalogue.
    pub clients: Option<Vec<String>>,
    /// Match rows whose name or client address contains this, case-insensitively.
    pub needle: Option<String>,
    /// Keep only phishing hits, optionally narrowed to one mode. `None` applies no
    /// phishing constraint.
    pub phishing: Option<PhishingFilter>,
    /// Keep only rows blocked by this list key (subscription id, preset key or
    /// `"own"`). `None` applies no constraint.
    pub block_list: Option<String>,
    /// Domains to hide from results (suffix match, case-insensitive).
    pub exclude_domains: Vec<String>,
    /// Maximum rows to return.
    pub limit: usize,
}

/// A read-only handle onto the query log, holding its own DuckDB connection
/// cloned from the writer's (see [`DuckStore::reader`]). Reads here serve the
/// history view without touching the writer's connection.
pub struct DuckReader {
    conn: Connection,
    has_block_list: bool,
    has_transport: bool,
}

impl DuckReader {
    /// Run a filtered, keyset-paginated history query, newest first. Returns at
    /// most `filter.limit` rows, each paired with its `rowid` so the caller can
    /// form the next page's [`Cursor`]. WHERE clauses are appended only for the
    /// filters that are set, so an otherwise-empty filter reads like `recent`.
    ///
    /// Without an explicit `start_ms` the newest page is first looked for in a
    /// short window below the cursor (or `end_ms`, or now) and only widened when
    /// that window holds less than a page, so a typical page read skips the full
    /// scan while the result stays exactly the same.
    pub fn query(&self, filter: &QueryFilter) -> Result<Vec<HistoryRow>, StoreError> {
        if filter.start_ms.is_some() || filter.limit == 0 {
            return self.query_window(filter, None);
        }
        let anchor = filter
            .before
            .map(|(at_ms, _)| at_ms)
            .or(filter.end_ms)
            .unwrap_or_else(wall_now_ms);
        for span in HISTORY_PROBE_SPANS_MS {
            let rows = self.query_window(filter, Some(anchor.saturating_sub(span)))?;
            if rows.len() >= filter.limit {
                return Ok(rows);
            }
        }
        self.query_window(filter, None)
    }

    /// One history read; `floor_ms` adds an extra inclusive lower bound on `at_ms`.
    fn query_window(
        &self,
        filter: &QueryFilter,
        floor_ms: Option<i64>,
    ) -> Result<Vec<HistoryRow>, StoreError> {
        let mut wheres: Vec<String> = Vec::new();
        let mut binds: Vec<Box<dyn ToSql>> = Vec::new();

        if let Some(floor) = floor_ms {
            wheres.push("at_ms >= ?".to_owned());
            binds.push(Box::new(floor));
        }

        if let Some((at_ms, rowid)) = filter.before {
            // Expanded tuple comparison `(at_ms, rowid) < (?, ?)`, written out so
            // it does not lean on row-value comparison support.
            wheres.push("(at_ms < ? OR (at_ms = ? AND rowid < ?))".to_owned());
            binds.push(Box::new(at_ms));
            binds.push(Box::new(at_ms));
            binds.push(Box::new(rowid));
        }
        if let Some(start) = filter.start_ms {
            wheres.push("at_ms >= ?".to_owned());
            binds.push(Box::new(start));
        }
        if let Some(end) = filter.end_ms {
            wheres.push("at_ms <= ?".to_owned());
            binds.push(Box::new(end));
        }
        if !filter.transports.is_empty() {
            if self.has_transport {
                let placeholders = vec!["?"; filter.transports.len()].join(", ");
                wheres.push(format!("transport IN ({placeholders})"));
                for transport in &filter.transports {
                    binds.push(Box::new(transport.label().to_owned()));
                }
            } else {
                // Ohne Spalte traegt keine Zeile einen Weg: leere Liste statt
                // stillschweigend ungefiltert.
                wheres.push("FALSE".to_owned());
            }
        }
        if !filter.sources.is_empty() {
            let placeholders = vec!["?"; filter.sources.len()].join(", ");
            wheres.push(format!("source IN ({placeholders})"));
            for source in &filter.sources {
                binds.push(Box::new(source.label().to_owned()));
            }
        }
        if let Some(record_type) = filter.record_type {
            wheres.push("record_type = ?".to_owned());
            binds.push(Box::new(i32::from(record_type)));
        }
        if let Some(response_code) = filter.response_code {
            wheres.push("response_code = ?".to_owned());
            binds.push(Box::new(i32::from(response_code)));
        }
        if let Some(resolver) = &filter.resolver {
            wheres.push("resolver = ?".to_owned());
            binds.push(Box::new(resolver.clone()));
        }
        if let Some(origin) = &filter.origin {
            wheres.push("origin = ?".to_owned());
            binds.push(Box::new(origin.clone()));
        }
        if let Some(clients) = &filter.clients {
            if clients.is_empty() {
                // A device/group filter that matched no observed client: return
                // nothing rather than silently dropping the constraint.
                wheres.push("1 = 0".to_owned());
            } else {
                let placeholders = vec!["?"; clients.len()].join(", ");
                wheres.push(format!("client IN ({placeholders})"));
                for client in clients {
                    binds.push(Box::new(client.clone()));
                }
            }
        }
        if let Some(needle) = &filter.needle {
            // Substring match on name or client, case-insensitive. The needle is
            // escaped so a literal `%`/`_`/`\` in it is not read as a wildcard.
            wheres.push("(name ILIKE ? ESCAPE '\\' OR client ILIKE ? ESCAPE '\\')".to_owned());
            let pattern = format!("%{}%", escape_like(needle));
            binds.push(Box::new(pattern.clone()));
            binds.push(Box::new(pattern));
        }
        if let Some(phishing) = filter.phishing {
            // Constant SQL fragments: the `phishing` column holds `"<mode>:<kind>…"`
            // or an empty string, so a prefix test is all each option needs.
            wheres.push(
                match phishing {
                    PhishingFilter::Any => "phishing <> ''",
                    PhishingFilter::Warn => "phishing LIKE 'warn:%'",
                    PhishingFilter::Block => "phishing LIKE 'block:%'",
                }
                .to_owned(),
            );
        }
        if let Some(ref key) = filter.block_list {
            if self.has_block_list {
                wheres.push("block_list = ?".to_owned());
                binds.push(Box::new(key.clone()));
            }
        }
        for domain in &filter.exclude_domains {
            let clean = domain.strip_suffix('.').unwrap_or(domain);
            wheres.push("name NOT ILIKE ? ESCAPE '\\'".to_owned());
            binds.push(Box::new(format!("%{}.", escape_like(clean))));
        }

        let where_sql = if wheres.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", wheres.join(" AND "))
        };
        let limit = i64::try_from(filter.limit).unwrap_or(i64::MAX);
        binds.push(Box::new(limit));

        // Listen-Schluessel fuer Download und Detail, Index 16.
        let block_list = if self.has_block_list {
            "block_list"
        } else {
            "''"
        };
        let transport = transport_column(self.has_transport);
        let sql = format!(
            "SELECT {SELECT_COLUMNS}, origin, rowid, {block_list}, {transport} \
             FROM queries{where_sql} ORDER BY at_ms DESC, rowid DESC LIMIT ?"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(binds.iter()), |row| {
                let mut event = row_to_event(row)?;
                // `origin` and `rowid` follow the SELECT_COLUMNS set (14 columns,
                // indices 0..=13), so they sit at 14 and 15.
                let origin: String = row.get::<_, Option<String>>(14)?.unwrap_or_default();
                let rowid: i64 = row.get(15)?;
                event.block_list = row
                    .get::<_, Option<String>>(16)?
                    .filter(|key| !key.is_empty());
                event.transport = row
                    .get::<_, Option<String>>(17)?
                    .as_deref()
                    .and_then(QueryTransport::from_label);
                Ok(HistoryRow {
                    event,
                    origin,
                    rowid,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The decision trace for one log entry, matched by its time, client, name and
    /// record type. Read on its own, off the list path, so the heavy trace never
    /// weighs on a list read. Returns `None` when the row has no stored trace (an
    /// older row, or a peer row whose trace did not sync), or when no row matches.
    pub fn trace_for(
        &self,
        at_ms: i64,
        client: &str,
        name: &str,
        record_type: u16,
    ) -> Result<Option<QueryTrace>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT trace FROM queries \
             WHERE at_ms = ? AND client = ? AND name = ? AND record_type = ? \
             ORDER BY rowid DESC LIMIT 1",
        )?;
        let trace: Option<String> = stmt
            .query_row(
                params![at_ms, client, name, i32::from(record_type)],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        Ok(trace
            .filter(|json| !json.is_empty())
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    /// This node's own (`origin = ''`) events with `at_ms >= since_ms`, **oldest
    /// first**, up to `limit`. This is what a node serves to a peer over the mesh:
    /// only its own rows, so a four-node full mesh never re-forwards another node's
    /// events and cannot loop. Oldest-first lets the puller advance its watermark.
    pub fn since_local(&self, since_ms: i64, limit: usize) -> Result<Vec<QueryEvent>, StoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        // Peers get the list key too; index 14 follows SELECT_COLUMNS.
        let block_list = if self.has_block_list {
            "block_list"
        } else {
            "''"
        };
        let transport = transport_column(self.has_transport);
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SELECT_COLUMNS}, {block_list}, {transport} FROM queries \
             WHERE origin = '' AND at_ms >= ? ORDER BY at_ms ASC, rowid ASC LIMIT ?"
        ))?;
        let events = stmt
            .query_map(params![since_ms, limit], |row| {
                let mut event = row_to_event(row)?;
                event.block_list = row
                    .get::<_, Option<String>>(14)?
                    .filter(|key| !key.is_empty());
                event.transport = row
                    .get::<_, Option<String>>(15)?
                    .as_deref()
                    .and_then(QueryTransport::from_label);
                Ok(event)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(events)
    }

    /// Blocked lookups per list key over `[start_ms, end_ms)`, all origins,
    /// busiest first, up to `limit` keys. One grouped scan; empty without the
    /// `block_list` column.
    pub fn list_hits(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
    ) -> Result<Vec<(String, u64)>, StoreError> {
        if !self.has_block_list || end_ms <= start_ms {
            return Ok(Vec::new());
        }
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(
            "SELECT block_list, COUNT(*) c FROM queries \
             WHERE at_ms >= ? AND at_ms < ? AND block_list <> '' \
             GROUP BY block_list ORDER BY c DESC, block_list LIMIT ?",
        )?;
        let rows = stmt
            .query_map(params![start_ms, end_ms, limit], |row| {
                Ok((row.get::<_, String>(0)?, count(row, 1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Every distinct client address in the log (the raw `client` text), up to
    /// `limit`. The explorer uses this to turn a device- or group-filter — which
    /// may name a CIDR range — into the concrete set of observed addresses to match
    /// in SQL, so the filter respects the same most-specific-device resolution the
    /// log's name column uses.
    pub fn distinct_clients(&self, limit: usize) -> Result<Vec<String>, StoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT client FROM queries LIMIT ?")?;
        let clients = stmt
            .query_map(params![limit], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(clients)
    }

    /// Stream every distinct client address in the log to `visit`, without a cap.
    pub fn distinct_clients_each<F>(&self, mut visit: F) -> Result<(), StoreError>
    where
        F: FnMut(String),
    {
        let mut stmt = self.conn.prepare("SELECT DISTINCT client FROM queries")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        for row in rows {
            visit(row?);
        }
        Ok(())
    }

    /// Lookups per `(client, answer addresses)` over `[start_ms, end_ms]`, all
    /// origins, busiest first, up to `limit` groups. Rows without answer addresses
    /// are skipped. Feeds the network attribution view.
    pub fn address_counts(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
    ) -> Result<Vec<AddressCountRow>, StoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(
            "SELECT client, addresses, COUNT(*) c FROM queries \
             WHERE at_ms >= ? AND at_ms <= ? AND addresses <> '' \
             GROUP BY client, addresses ORDER BY c DESC, client LIMIT ?",
        )?;
        let rows = stmt
            .query_map(params![start_ms, end_ms, limit], |row| {
                Ok(AddressCountRow {
                    client: row.get::<_, String>(0)?.parse().unwrap_or(UNKNOWN_CLIENT),
                    addresses: parse_addresses(&row.get::<_, String>(1)?),
                    count: count(row, 2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The natural keys already present for `origin` at `at_ms >= since_ms`, so an
    /// ingest can skip rows it already holds (the puller re-pulls from its watermark
    /// inclusively, so the boundary millisecond can repeat). The key matches
    /// [`natural_key`] on a [`QueryEvent`]. Bounded above by `until_ms` (the
    /// newest event of the batch) so the set never grows past the batch's span.
    pub fn existing_keys(
        &self,
        origin: &str,
        since_ms: i64,
        until_ms: i64,
    ) -> Result<std::collections::HashSet<String>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT at_ms, client, name, record_type, response_code, source, \
             duration_ms, answers FROM queries \
             WHERE origin = ? AND at_ms >= ? AND at_ms <= ?",
        )?;
        let keys = stmt
            .query_map(params![origin, since_ms, until_ms], |row| {
                Ok(format!(
                    "{}|{}|{}|{}|{}|{}|{}|{}",
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i32>(3)?,
                    row.get::<_, i32>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, i32>(7)?,
                ))
            })?
            .collect::<Result<std::collections::HashSet<_>, _>>()?;
        Ok(keys)
    }

    /// Aggregate the log over the half-open window `[start_ms, end_ms)` for a
    /// scheduled report: totals, the source breakdown, DNSSEC verdicts, summed
    /// handling time, and the top `top_n` queried domains, blocked domains and
    /// clients. Counted over **every origin** (the whole cluster, matching the
    /// explorer's unioned view), not just this node's own rows. The top-client
    /// entries carry the raw client address; the web layer resolves device names.
    pub fn period_report(
        &self,
        start_ms: i64,
        end_ms: i64,
        top_n: usize,
    ) -> Result<PeriodReport, StoreError> {
        let mut report = self.conn.query_row(
            "SELECT
                COUNT(*),
                COUNT(*) FILTER (WHERE source = 'cache'),
                COUNT(*) FILTER (WHERE source = 'upstream'),
                COUNT(*) FILTER (WHERE source = 'local'),
                COUNT(*) FILTER (WHERE source = 'rewrite'),
                COUNT(*) FILTER (WHERE source = 'blocked'),
                CAST(COALESCE(SUM(duration_ms), 0) AS BIGINT),
                COUNT(*) FILTER (WHERE dnssec = 'secure'),
                COUNT(*) FILTER (WHERE dnssec = 'insecure'),
                COUNT(*) FILTER (WHERE dnssec = 'bogus'),
                COUNT(*) FILTER (WHERE dnssec = 'indeterminate')
             FROM queries WHERE at_ms >= ? AND at_ms < ?",
            params![start_ms, end_ms],
            |row| {
                Ok(PeriodReport {
                    total: count(row, 0)?,
                    cache: count(row, 1)?,
                    upstream: count(row, 2)?,
                    local: count(row, 3)?,
                    rewrite: count(row, 4)?,
                    blocked: count(row, 5)?,
                    duration_sum_ms: count(row, 6)?,
                    dnssec_secure: count(row, 7)?,
                    dnssec_insecure: count(row, 8)?,
                    dnssec_bogus: count(row, 9)?,
                    dnssec_indeterminate: count(row, 10)?,
                    top_domains: Vec::new(),
                    top_blocked: Vec::new(),
                    top_clients: Vec::new(),
                })
            },
        )?;

        let top_n = i64::try_from(top_n).unwrap_or(i64::MAX);
        report.top_domains = self.top_in_window(
            "SELECT name, COUNT(*) c FROM queries \
             WHERE at_ms >= ? AND at_ms < ? GROUP BY name ORDER BY c DESC, name LIMIT ?",
            start_ms,
            end_ms,
            top_n,
        )?;
        report.top_blocked = self.top_in_window(
            "SELECT name, COUNT(*) c FROM queries \
             WHERE at_ms >= ? AND at_ms < ? AND source = 'blocked' \
             GROUP BY name ORDER BY c DESC, name LIMIT ?",
            start_ms,
            end_ms,
            top_n,
        )?;
        report.top_clients = self.top_in_window(
            "SELECT client, COUNT(*) c FROM queries \
             WHERE at_ms >= ? AND at_ms < ? GROUP BY client ORDER BY c DESC, client LIMIT ?",
            start_ms,
            end_ms,
            top_n,
        )?;
        Ok(report)
    }

    /// How many **blocked** lookups each client made over `[start_ms, end_ms)`,
    /// busiest first, limited to `limit` clients. Node-local only (`origin = ''`),
    /// so it reflects what this node itself answered — the spike alert watches a
    /// node's own clients, not peers'. The client is the raw address; the web
    /// layer resolves device names.
    pub fn blocked_counts_by_client(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
    ) -> Result<Vec<(String, u64)>, StoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        self.top_in_window(
            "SELECT client, COUNT(*) c FROM queries \
             WHERE at_ms >= ? AND at_ms < ? AND source = 'blocked' AND origin = '' \
             GROUP BY client ORDER BY c DESC, client LIMIT ?",
            start_ms,
            end_ms,
            limit,
        )
    }

    /// A per-client, per-name count over `[start_ms, end_ms)`, split by whether
    /// the lookup was blocked, busiest first and capped at `limit` rows. Node-local
    /// only (`origin = ''`). This is the raw material for the privacy dashboard:
    /// the web layer maps each name to the company behind it and sums per device.
    /// The cap keeps the scan bounded; because it is ordered by count, the
    /// high-frequency tracker names (the ones that matter) are kept.
    pub fn tracker_scan(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
    ) -> Result<Vec<TrackerScanRow>, StoreError> {
        let mut rows = Vec::new();
        self.tracker_scan_each(start_ms, end_ms, limit, |row| rows.push(row))?;
        Ok(rows)
    }

    /// Stream the same per-client, per-name scan as [`Self::tracker_scan`], handing
    /// each row to `visit` as it is read instead of collecting them all first. The
    /// privacy views fold the rows down to a few hundred companies, so visiting one
    /// at a time keeps a busy node from holding the whole (up to `limit`) result set
    /// in Rust memory alongside the aggregation — the peak that drove the module OOM.
    pub fn tracker_scan_each<F>(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
        mut visit: F,
    ) -> Result<(), StoreError>
    where
        F: FnMut(TrackerScanRow),
    {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(
            "SELECT client, name, source = 'blocked' AS blocked, COUNT(*) c \
             FROM queries \
             WHERE at_ms >= ? AND at_ms < ? AND origin = '' \
             GROUP BY client, name, blocked \
             ORDER BY c DESC, name LIMIT ?",
        )?;
        let rows = stmt.query_map(params![start_ms, end_ms, limit], |row| {
            Ok(TrackerScanRow {
                client: row.get::<_, String>(0)?,
                name: row.get::<_, String>(1)?,
                blocked: row.get::<_, bool>(2)?,
                count: count(row, 3)?,
            })
        })?;
        for row in rows {
            visit(row?);
        }
        Ok(())
    }

    /// Helper for [`Self::period_report`]: run a `(label, COUNT(*))` top-list query
    /// bound to a window, returning `(label, count)` pairs in the query's order.
    fn top_in_window(
        &self,
        sql: &str,
        start_ms: i64,
        end_ms: i64,
        limit: i64,
    ) -> Result<Vec<(String, u64)>, StoreError> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt
            .query_map(params![start_ms, end_ms, limit], |row| {
                Ok((row.get::<_, String>(0)?, count(row, 1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Gapless slot grid over `[start_ms, end_ms)`, oldest first. Slot `i` starts
    /// at `start_ms + i * slot_ms`; empty slots read as zero.
    pub fn slot_counts(
        &self,
        start_ms: i64,
        end_ms: i64,
        slot_ms: i64,
        scope: &OriginScope,
    ) -> Result<Vec<SlotCount>, StoreError> {
        let slots = slot_total(start_ms, end_ms, slot_ms);
        let mut by_key =
            self.slot_tallies(start_ms, slot_ms, slots, start_ms, end_ms, scope, false, true)?;
        Ok(by_key
            .remove("")
            .unwrap_or_else(|| empty_grid(start_ms, slot_ms, slots)))
    }

    /// Like [`Self::slot_counts`], split per origin (all origins). The grid
    /// starts at `grid_start_ms` with `slots` slots; only rows in
    /// `[from_ms, to_ms)` are counted. Origins without rows are absent.
    /// `clients` and `median_ms` stay empty here (0 and `None`).
    pub fn slot_counts_by_origin(
        &self,
        grid_start_ms: i64,
        slot_ms: i64,
        slots: usize,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<HashMap<String, Vec<SlotCount>>, StoreError> {
        self.slot_tallies(
            grid_start_ms,
            slot_ms,
            slots.min(MAX_SLOTS),
            from_ms,
            to_ms,
            &OriginScope::All,
            true,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn slot_tallies(
        &self,
        grid_start_ms: i64,
        slot_ms: i64,
        slots: usize,
        from_ms: i64,
        to_ms: i64,
        scope: &OriginScope,
        per_origin: bool,
        with_detail: bool,
    ) -> Result<HashMap<String, Vec<SlotCount>>, StoreError> {
        let mut out: HashMap<String, Vec<SlotCount>> = HashMap::new();
        if slots == 0 || slot_ms <= 0 {
            return Ok(out);
        }
        let grid_end = grid_start_ms.saturating_add(slot_ms.saturating_mul(slots as i64));
        let lo = from_ms.max(grid_start_ms);
        let hi = to_ms.min(grid_end);
        if !per_origin {
            out.insert(String::new(), empty_grid(grid_start_ms, slot_ms, slots));
        }
        if hi <= lo {
            return Ok(out);
        }
        let key = if per_origin { "origin" } else { "''" };
        // Teure Spalten nur auf Anforderung; approx_quantile hat konstanten Zustand je Gruppe,
        // Median im Raster also genaehert.
        let detail = if with_detail {
            "COUNT(DISTINCT client), CAST(approx_quantile(duration_ms, 0.5) AS DOUBLE)"
        } else {
            "CAST(0 AS BIGINT), CAST(NULL AS DOUBLE)"
        };
        // Offset relative to the grid start; at_ms >= grid start, so % is never negative.
        let sql = format!(
            "SELECT {key} AS k, \
                    (at_ms - {grid_start_ms}) - ((at_ms - {grid_start_ms}) % {slot_ms}) AS off, \
                    COUNT(*), \
                    COUNT(*) FILTER (WHERE source = 'blocked'), \
                    COUNT(*) FILTER (WHERE source = 'cache'), \
                    COUNT(*) FILTER (WHERE source = 'upstream'), \
                    {detail} \
             FROM queries WHERE at_ms >= ? AND at_ms < ?{} \
             GROUP BY k, off",
            scope.clause()
        );
        let binds = window_binds(lo, hi, scope);
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(binds.iter()), |row| {
            Ok((
                row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                row.get::<_, i64>(1)?,
                SlotCount {
                    slot_ms: 0,
                    total: count(row, 2)?,
                    blocked: count(row, 3)?,
                    cached: count(row, 4)?,
                    upstream: count(row, 5)?,
                    clients: count(row, 6)?,
                    median_ms: row.get::<_, Option<f64>>(7)?,
                },
            ))
        })?;
        for row in rows {
            let (k, off, tally) = row?;
            let Ok(index) = usize::try_from(off / slot_ms) else {
                continue;
            };
            let grid = out
                .entry(k)
                .or_insert_with(|| empty_grid(grid_start_ms, slot_ms, slots));
            if let Some(slot) = grid.get_mut(index) {
                merge_tally(slot, tally);
            }
        }
        Ok(out)
    }

    /// Totals, median handling time, distinct clients and the top `top_n`
    /// clients and blocked names over `[start_ms, end_ms)` for `scope`.
    pub fn window_summary(
        &self,
        start_ms: i64,
        end_ms: i64,
        scope: &OriginScope,
        top_n: usize,
    ) -> Result<WindowSummary, StoreError> {
        let mut summary = WindowSummary::default();
        if end_ms <= start_ms {
            return Ok(summary);
        }
        let origin = scope.clause();
        let binds = window_binds(start_ms, end_ms, scope);
        summary.totals = self.conn.query_row(
            &format!(
                "SELECT {WINDOW_TOTALS_SELECT} FROM queries \
                 WHERE at_ms >= ? AND at_ms < ?{origin}"
            ),
            params_from_iter(binds.iter()),
            |row| window_totals(row, 0),
        )?;
        if summary.totals.total == 0 {
            return Ok(summary);
        }

        let limit = i64::try_from(top_n).unwrap_or(i64::MAX);
        let mut binds = window_binds(start_ms, end_ms, scope);
        binds.push(Box::new(limit));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT client, COUNT(*) c, COUNT(*) FILTER (WHERE source = 'blocked') \
             FROM queries WHERE at_ms >= ? AND at_ms < ?{origin} \
             GROUP BY client ORDER BY c DESC, client LIMIT ?"
        ))?;
        summary.top_clients = stmt
            .query_map(params_from_iter(binds.iter()), |row| {
                Ok(ClientTally {
                    client: row.get(0)?,
                    count: count(row, 1)?,
                    blocked: count(row, 2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut stmt = self.conn.prepare(&format!(
            "SELECT name, COUNT(*) c FROM queries \
             WHERE at_ms >= ? AND at_ms < ?{origin} AND source = 'blocked' \
             GROUP BY name ORDER BY c DESC, name LIMIT ?"
        ))?;
        summary.top_blocked = stmt
            .query_map(params_from_iter(binds.iter()), |row| {
                Ok((row.get::<_, String>(0)?, count(row, 1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(summary)
    }

    /// Distinct clients and median handling time over `[start_ms, end_ms)` for
    /// `scope`, in einem Scan. Beide Werte genaehert: Aggregate mit konstantem
    /// Zustand, kein Sortierpuffer ueber das ganze Fenster.
    pub fn window_figures(
        &self,
        start_ms: i64,
        end_ms: i64,
        scope: &OriginScope,
    ) -> Result<(u64, Option<f64>), StoreError> {
        if end_ms <= start_ms {
            return Ok((0, None));
        }
        let binds = window_binds(start_ms, end_ms, scope);
        let figures = self.conn.query_row(
            &format!(
                "SELECT CAST(approx_count_distinct(client) AS BIGINT), \
                        CAST(approx_quantile(duration_ms, 0.5) AS DOUBLE) \
                 FROM queries WHERE at_ms >= ? AND at_ms < ?{}",
                scope.clause()
            ),
            params_from_iter(binds.iter()),
            |row| Ok((count(row, 0)?, row.get::<_, Option<f64>>(1)?)),
        )?;
        Ok(figures)
    }

    /// Total and blocked lookups per client over `[start_ms, end_ms)`, all
    /// origins, busiest first, up to `limit` clients. One grouped scan.
    pub fn client_tallies(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
    ) -> Result<Vec<ClientTally>, StoreError> {
        if end_ms <= start_ms {
            return Ok(Vec::new());
        }
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(
            "SELECT client, COUNT(*) c, COUNT(*) FILTER (WHERE source = 'blocked') \
             FROM queries WHERE at_ms >= ? AND at_ms < ? \
             GROUP BY client ORDER BY c DESC, client LIMIT ?",
        )?;
        let rows = stmt
            .query_map(params![start_ms, end_ms, limit], |row| {
                Ok(ClientTally {
                    client: row.get(0)?,
                    count: count(row, 1)?,
                    blocked: count(row, 2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Query-type breakdown over `[start_ms, end_ms)`, scoped by origin.
    pub fn query_type_counts(
        &self,
        start_ms: i64,
        end_ms: i64,
        scope: &OriginScope,
    ) -> Result<Vec<(u16, u64)>, StoreError> {
        if end_ms <= start_ms {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT record_type, COUNT(*) c FROM queries \
             WHERE at_ms >= ? AND at_ms < ?{} \
             GROUP BY record_type ORDER BY c DESC",
            scope.clause()
        );
        let binds = window_binds(start_ms, end_ms, scope);
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(binds.iter()), |row| {
                Ok((row.get::<_, u16>(0)?, count(row, 1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Block-reason breakdown over `[start_ms, end_ms)`, scoped by origin.
    pub fn block_reason_counts(
        &self,
        start_ms: i64,
        end_ms: i64,
        scope: &OriginScope,
    ) -> Result<Vec<(String, u64)>, StoreError> {
        if end_ms <= start_ms {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT reason, COUNT(*) c FROM queries \
             WHERE at_ms >= ? AND at_ms < ?{} AND reason != '' \
             GROUP BY reason ORDER BY c DESC",
            scope.clause()
        );
        let binds = window_binds(start_ms, end_ms, scope);
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(binds.iter()), |row| {
                Ok((row.get::<_, String>(0)?, count(row, 1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Per-origin totals over `[start_ms, end_ms)`, ordered by origin (`''` =
    /// this node first). Origins without rows in the window are absent.
    pub fn origin_summaries(
        &self,
        start_ms: i64,
        end_ms: i64,
    ) -> Result<Vec<OriginSummary>, StoreError> {
        if end_ms <= start_ms {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {WINDOW_TOTALS_SELECT}, origin, MAX(at_ms) FROM queries \
             WHERE at_ms >= ? AND at_ms < ? GROUP BY origin ORDER BY origin"
        ))?;
        let rows = stmt
            .query_map(params![start_ms, end_ms], |row| {
                Ok(OriginSummary {
                    totals: window_totals(row, 0)?,
                    origin: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                    last_row_ms: row.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Anfragen je Gerät und Node in `[start_ms, end_ms)`.
    pub fn client_origin_counts(
        &self,
        start_ms: i64,
        end_ms: i64,
    ) -> Result<Vec<ClientOrigin>, StoreError> {
        if end_ms <= start_ms {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT client, origin, COUNT(*) FROM queries              WHERE at_ms >= ? AND at_ms < ? GROUP BY client, origin ORDER BY client, origin",
        )?;
        let rows = stmt
            .query_map(params![start_ms, end_ms], |row| {
                Ok(ClientOrigin {
                    client: row.get(0)?,
                    origin: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    queries: row.get::<_, i64>(2)?.max(0) as u64,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Oldest and newest `at_ms` per origin over the whole log, ordered by
    /// origin (`''` = this node first). One grouped scan.
    pub fn origin_edges(&self) -> Result<Vec<OriginEdge>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT origin, MIN(at_ms), MAX(at_ms) FROM queries              GROUP BY origin ORDER BY origin",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(OriginEdge {
                    origin: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    first_ms: row.get(1)?,
                    last_ms: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Oldest `at_ms` in the log for `scope`, `None` when it has no rows.
    pub fn first_row_ms(&self, scope: &OriginScope) -> Result<Option<i64>, StoreError> {
        self.edge_row_ms("MIN", scope)
    }

    /// Newest `at_ms` in the log for `scope`, `None` when it has no rows.
    pub fn last_row_ms(&self, scope: &OriginScope) -> Result<Option<i64>, StoreError> {
        self.edge_row_ms("MAX", scope)
    }

    fn edge_row_ms(&self, func: &str, scope: &OriginScope) -> Result<Option<i64>, StoreError> {
        let binds: Vec<Box<dyn ToSql>> = scope
            .bind()
            .map(|id| Box::new(id) as Box<dyn ToSql>)
            .into_iter()
            .collect();
        let value = self.conn.query_row(
            &format!(
                "SELECT {func}(at_ms) FROM queries WHERE TRUE{}",
                scope.clause()
            ),
            params_from_iter(binds.iter()),
            |row| row.get::<_, Option<i64>>(0),
        )?;
        Ok(value)
    }
}

/// Upper bound on slots per grid, so a bad request cannot allocate without limit.
const MAX_SLOTS: usize = 10_000;

/// Shared totals columns, read by [`window_totals`] (6 columns).
const WINDOW_TOTALS_SELECT: &str = "COUNT(*), \
    COUNT(*) FILTER (WHERE source = 'blocked'), \
    COUNT(*) FILTER (WHERE source = 'cache'), \
    COUNT(*) FILTER (WHERE source = 'upstream'), \
    CAST(quantile_cont(duration_ms, 0.5) AS DOUBLE), \
    COUNT(DISTINCT client)";

fn window_totals(row: &duckdb::Row<'_>, at: usize) -> duckdb::Result<WindowTotals> {
    Ok(WindowTotals {
        total: count(row, at)?,
        blocked: count(row, at + 1)?,
        cached: count(row, at + 2)?,
        upstream: count(row, at + 3)?,
        median_ms: row.get::<_, Option<f64>>(at + 4)?,
        active_clients: count(row, at + 5)?,
    })
}

/// Binds for `at_ms >= ? AND at_ms < ?` plus the scope's origin, in that order.
fn window_binds(start_ms: i64, end_ms: i64, scope: &OriginScope) -> Vec<Box<dyn ToSql>> {
    let mut binds: Vec<Box<dyn ToSql>> = vec![Box::new(start_ms), Box::new(end_ms)];
    if let Some(id) = scope.bind() {
        binds.push(Box::new(id));
    }
    binds
}

/// Slots needed to cover `[start_ms, end_ms)`, capped at [`MAX_SLOTS`].
fn slot_total(start_ms: i64, end_ms: i64, slot_ms: i64) -> usize {
    if slot_ms <= 0 || end_ms <= start_ms {
        return 0;
    }
    let span = end_ms.saturating_sub(start_ms);
    let slots = span / slot_ms + i64::from(span % slot_ms != 0);
    usize::try_from(slots).unwrap_or(MAX_SLOTS).min(MAX_SLOTS)
}

/// Tally in einen Slot falten: Summen addieren, `clients` Maximum,
/// `median_ms` gewichtetes Mittel.
fn merge_tally(slot: &mut SlotCount, add: SlotCount) {
    slot.median_ms = weighted_median(slot.median_ms, slot.total, add.median_ms, add.total);
    slot.total += add.total;
    slot.blocked += add.blocked;
    slot.cached += add.cached;
    slot.upstream += add.upstream;
    slot.clients = slot.clients.max(add.clients);
}

fn weighted_median(a: Option<f64>, a_rows: u64, b: Option<f64>, b_rows: u64) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => {
            let (aw, bw) = (a_rows as f64, b_rows as f64);
            if aw + bw > 0.0 {
                Some((a * aw + b * bw) / (aw + bw))
            } else {
                Some((a + b) / 2.0)
            }
        }
        (Some(a), None) => Some(a),
        (None, b) => b,
    }
}

fn empty_grid(start_ms: i64, slot_ms: i64, slots: usize) -> Vec<SlotCount> {
    (0..slots)
        .map(|i| SlotCount {
            slot_ms: start_ms + slot_ms * i as i64,
            ..SlotCount::default()
        })
        .collect()
}

/// Which nodes' rows an aggregate counts.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum OriginScope {
    /// Every origin (whole cluster).
    All,
    /// Only this node's own rows (`origin = ''`).
    Local,
    /// Only the rows synced from this peer node id.
    Node(String),
}

impl OriginScope {
    /// SQL fragment appended to a `WHERE`; binds via [`Self::bind`].
    fn clause(&self) -> &'static str {
        match self {
            Self::All => "",
            Self::Local => " AND origin = ''",
            Self::Node(_) => " AND origin = ?",
        }
    }

    fn bind(&self) -> Option<String> {
        match self {
            Self::Node(id) => Some(id.clone()),
            _ => None,
        }
    }
}

/// One slot of a time grid: its start and the counts inside it.
/// `upstream` matches [`WindowTotals::upstream`] exactly (`source = 'upstream'`,
/// so cache, blocked, local and rewrite answers are out). `median_ms` is `None`
/// for a slot without rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotCount {
    pub slot_ms: i64,
    pub total: u64,
    pub blocked: u64,
    pub cached: u64,
    pub upstream: u64,
    pub clients: u64,
    pub median_ms: Option<f64>,
}

/// Headline counts over a window. `median_ms` is `None` without rows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WindowTotals {
    pub total: u64,
    pub blocked: u64,
    pub cached: u64,
    pub upstream: u64,
    pub median_ms: Option<f64>,
    pub active_clients: u64,
}

/// One busiest-client entry: raw address, lookups and how many were blocked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientTally {
    pub client: String,
    pub count: u64,
    pub blocked: u64,
}

/// Result of [`DuckReader::window_summary`].
#[derive(Debug, Clone, Default)]
pub struct WindowSummary {
    pub totals: WindowTotals,
    pub top_clients: Vec<ClientTally>,
    /// Most-blocked names: `(name, count)`.
    pub top_blocked: Vec<(String, u64)>,
}

/// One node's totals from [`DuckReader::origin_summaries`].
#[derive(Debug, Clone)]
pub struct OriginSummary {
    /// `''` for this node, else the peer node id.
    pub origin: String,
    pub totals: WindowTotals,
    /// Newest row of this origin inside the window.
    pub last_row_ms: Option<i64>,
}

/// Anfragen eines Geräts an einen Node, aus [`DuckReader::client_origin_counts`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientOrigin {
    pub client: String,
    /// `''` für diesen Node, sonst die Peer-Node-ID.
    pub origin: String,
    pub queries: u64,
}

/// One origin's oldest and newest row, from [`DuckReader::origin_edges`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginEdge {
    /// `''` for this node, else the peer node id.
    pub origin: String,
    pub first_ms: i64,
    pub last_ms: i64,
}

/// A scheduled report's aggregate over one time window: the counts that make up
/// the summary plus the top-N lists. Produced by [`DuckReader::period_report`];
/// the web layer turns it into the stored, device-name-resolved report.
#[derive(Debug, Clone, Default)]
pub struct PeriodReport {
    pub total: u64,
    pub cache: u64,
    pub upstream: u64,
    pub local: u64,
    pub rewrite: u64,
    pub blocked: u64,
    pub duration_sum_ms: u64,
    pub dnssec_secure: u64,
    pub dnssec_insecure: u64,
    pub dnssec_bogus: u64,
    pub dnssec_indeterminate: u64,
    /// Most-queried names, busiest first: `(name, count)`.
    pub top_domains: Vec<(String, u64)>,
    /// Most-blocked names, busiest first: `(name, count)`.
    pub top_blocked: Vec<(String, u64)>,
    /// Busiest clients, busiest first: `(client address, count)`.
    pub top_clients: Vec<(String, u64)>,
}

/// One row of [`DuckReader::tracker_scan`]: a client, a queried name, whether the
/// lookup was blocked, and how many times it happened in the window.
#[derive(Debug, Clone)]
pub struct TrackerScanRow {
    pub client: String,
    pub name: String,
    pub blocked: bool,
    pub count: u64,
}

/// One row of [`DuckReader::address_counts`]: a client, the answer addresses one
/// of its lookups resolved to, and how often that combination occurred.
#[derive(Debug, Clone)]
pub struct AddressCountRow {
    pub client: IpAddr,
    pub addresses: Vec<IpAddr>,
    pub count: u64,
}

/// Wall-clock milliseconds since the Unix epoch.
pub(crate) fn wall_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// One row of filtered history: the event, the node it came from (empty for this
/// node), and its `rowid` for keyset pagination.
#[derive(Debug, Clone)]
pub struct HistoryRow {
    pub event: QueryEvent,
    pub origin: String,
    pub rowid: i64,
}

/// The dedup key for a query-log row: the fields that together identify one
/// recorded answer within a node. Matches [`DuckReader::existing_keys`].
pub fn natural_key(event: &QueryEvent) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}",
        event.at_ms,
        event.client,
        event.name,
        i32::from(event.record_type),
        i32::from(event.response_code),
        event.source.label(),
        i64::from(event.duration_ms),
        i32::from(event.answers),
    )
}

/// Escape the LIKE/ILIKE metacharacters in a user-supplied needle so it matches
/// literally under an `ESCAPE '\'` clause. `\` must be escaped first.
fn escape_like(needle: &str) -> String {
    needle
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Build the SQL `CASE` that maps `column` (a duration in ms) to a latency
/// histogram bucket index, from the very bounds the hot view's `latency_bin`
/// uses — so a rehydrated row lands in the same bucket a live one would. The
/// final `ELSE` is the overflow bucket past the last bound.
fn latency_bin_case(column: &str) -> String {
    let mut sql = String::from("CASE");
    for (bin, bound) in LATENCY_BOUNDS_MS.iter().enumerate() {
        sql.push_str(&format!(" WHEN {column} <= {bound} THEN {bin}"));
    }
    sql.push_str(&format!(" ELSE {} END", LATENCY_BOUNDS_MS.len()));
    sql
}

/// Read a non-negative `COUNT(*)` column as a `u64`.
fn count(row: &duckdb::Row<'_>, index: usize) -> duckdb::Result<u64> {
    Ok(u64::try_from(row.get::<_, i64>(index)?).unwrap_or_default())
}

/// Map a log row back into a [`QueryEvent`], tolerating values that no longer
/// parse rather than failing the whole read.
fn row_to_event(row: &duckdb::Row<'_>) -> duckdb::Result<QueryEvent> {
    Ok(QueryEvent {
        at_ms: row.get(0)?,
        client: row.get::<_, String>(1)?.parse().unwrap_or(UNKNOWN_CLIENT),
        name: row.get(2)?,
        record_type: u16::try_from(row.get::<_, i32>(3)?).unwrap_or_default(),
        response_code: u16::try_from(row.get::<_, i32>(4)?).unwrap_or_default(),
        source: QuerySource::from_label(&row.get::<_, String>(5)?).unwrap_or(QuerySource::Upstream),
        duration_ms: u32::try_from(row.get::<_, i64>(6)?).unwrap_or_default(),
        answers: u16::try_from(row.get::<_, i32>(7)?).unwrap_or_default(),
        addresses: parse_addresses(&row.get::<_, Option<String>>(8)?.unwrap_or_default()),
        resolver: row
            .get::<_, Option<String>>(9)?
            .filter(|label| !label.is_empty()),
        dnssec: row
            .get::<_, Option<String>>(10)?
            .as_deref()
            .and_then(DnssecStatus::from_label),
        phishing: row
            .get::<_, Option<String>>(11)?
            .as_deref()
            .and_then(PhishingFlag::from_label),
        block_reason: row
            .get::<_, Option<String>>(12)?
            .filter(|label| !label.is_empty()),
        // Not in SELECT_COLUMNS; `since_local` reads it for peers.
        block_list: None,
        // Not in SELECT_COLUMNS; each read appends the column and fills it.
        transport: None,
        reason: row
            .get::<_, Option<String>>(13)?
            .as_deref()
            .and_then(ReasonCategory::from_label),
        // The list and hot-view reads never carry the full trace; it is read on
        // its own by `trace_for`.
        trace: None,
    })
}

/// `transport` when the log has the column, an empty literal otherwise, so a log
/// from a build without it still reads.
fn transport_column(present: bool) -> &'static str {
    if present { "transport" } else { "''" }
}

/// Whether the `queries` table has `column`. False when the check fails.
fn has_column(conn: &Connection, column: &str) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM information_schema.columns \
         WHERE table_name = 'queries' AND column_name = ?",
        params![column],
        |row| row.get::<_, i64>(0),
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}

/// Join a query's resolved addresses into the comma-separated form stored in the
/// log. No addresses becomes the empty string.
fn join_addresses(addresses: &[IpAddr]) -> String {
    addresses
        .iter()
        .map(IpAddr::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// Parse the stored comma-separated addresses back into a list, dropping any
/// fragment that no longer parses rather than failing the whole read.
fn parse_addresses(stored: &str) -> Vec<IpAddr> {
    stored
        .split(',')
        .filter_map(|part| part.trim().parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::Ipv4Addr;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn budget_follows_ram_and_keeps_the_bounds() {
        // Raspberry Pi 3: 1 GB.
        assert_eq!(budget_mb(Some(1_024)), 256);
        assert_eq!(budget_mb(Some(2_048)), 512);
        assert_eq!(budget_mb(Some(16 * 1024)), 1024);
        assert_eq!(budget_mb(Some(256)), 128);
        assert_eq!(budget_mb(None), 256);
        assert_eq!(budget_mb(Some(0)), 256);
    }

    fn event(at_ms: i64, source: QuerySource, response_code: u16) -> QueryEvent {
        QueryEvent {
            transport: None,
            at_ms,
            client: IpAddr::V4(Ipv4Addr::new(192, 168, 20, 10)),
            name: "example.com.".to_owned(),
            record_type: 1,
            response_code,
            source,
            duration_ms: 4,
            answers: 2,
            addresses: vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))],
            resolver: None,
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: None,
            reason: None,
            trace: None,
        }
    }

    #[test]
    fn release_memory_empties_the_cache_and_restores_the_limit() {
        let db = TempDb::new();
        {
            let store = DuckStore::open(&db.path).unwrap();
            store
                .conn
                .execute_batch(
                    "CREATE TABLE ballast AS SELECT range AS id, md5(range::VARCHAR) AS h                      FROM range(2000000); CHECKPOINT;",
                )
                .unwrap();
        }
        // Frisch geoeffnet: Scan laedt die Bloecke in den Cache.
        let store = DuckStore::open(&db.path).unwrap();
        let _: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM ballast WHERE h LIKE 'a%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let limit_bytes = RELEASE_LIMIT_MB * 1024 * 1024;
        let before = store.memory_usage_bytes().unwrap();
        assert!(before > limit_bytes, "cache only {before} bytes");

        let after = store.release_memory().unwrap();
        assert!(after <= limit_bytes, "still {after} bytes");
        let shown: String = store
            .conn
            .query_row("SELECT current_setting('memory_limit')", [], |row| {
                row.get(0)
            })
            .unwrap();
        let value: f64 = shown
            .trim_end_matches(|c: char| !c.is_ascii_digit())
            .parse()
            .unwrap();
        let shown_mb = if shown.contains("GiB") {
            value * 1024.0
        } else {
            value
        };
        let expected = store.memory_limit_mb as f64;
        assert!(
            (shown_mb - expected).abs() / expected < 0.1,
            "limit {shown}, expected {expected} MB"
        );
    }

    /// A temp DuckDB file that removes itself (and its WAL) when dropped.
    struct TempDb {
        path: std::path::PathBuf,
    }

    impl TempDb {
        fn new() -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let unique = format!(
                "justdns-store-{}-{}.duckdb",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            Self {
                path: std::env::temp_dir().join(unique),
            }
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
            let _ = std::fs::remove_file(self.path.with_extension("duckdb.wal"));
        }
    }

    /// The first release's column set, before any migration.
    const OLD_SCHEMA: &str = "CREATE TABLE queries (
        at_ms         BIGINT  NOT NULL,
        client        VARCHAR NOT NULL,
        name          VARCHAR NOT NULL,
        record_type   INTEGER NOT NULL,
        response_code INTEGER NOT NULL,
        source        VARCHAR NOT NULL,
        duration_ms   BIGINT  NOT NULL,
        answers       INTEGER NOT NULL
    );";

    fn columns(store: &DuckStore) -> Vec<String> {
        let mut stmt = store
            .conn
            .prepare("SELECT column_name FROM information_schema.columns WHERE table_name = 'queries' ORDER BY ordinal_position")
            .unwrap();
        stmt.query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    #[test]
    fn old_column_set_is_migrated_and_still_reads_and_writes() {
        let db = TempDb::new();
        {
            let conn = Connection::open(&db.path).unwrap();
            conn.execute_batch(OLD_SCHEMA).unwrap();
            conn.execute(
                "INSERT INTO queries VALUES (1000, '192.168.20.10', 'old.test.', 1, 0, 'upstream', 7, 1)",
                [],
            )
            .unwrap();
        }

        let store = DuckStore::open(&db.path).unwrap();
        let cols = columns(&store);
        for column in INSERT_COLUMNS {
            assert!(
                cols.iter().any(|c| c == column),
                "missing {column}: {cols:?}"
            );
        }

        let mut fresh = event(2000, QuerySource::Cache, 0);
        fresh.name = "new.test.".to_owned();
        fresh.resolver = Some("9.9.9.9".to_owned());
        store.insert_batch(&[fresh]).unwrap();

        let rows = store.recent(10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "new.test.");
        assert_eq!(rows[0].resolver.as_deref(), Some("9.9.9.9"));
        assert_eq!(rows[1].name, "old.test.");
        assert_eq!(rows[1].duration_ms, 7);
        assert!(rows[1].addresses.is_empty());
        assert_eq!(rows[1].resolver, None);
    }

    /// The 0.56.0-rc1 column set: everything but `block_list`.
    const RC1_SCHEMA: &str = "CREATE TABLE queries (
        at_ms BIGINT NOT NULL, client VARCHAR NOT NULL, name VARCHAR NOT NULL,
        record_type INTEGER NOT NULL, response_code INTEGER NOT NULL,
        source VARCHAR NOT NULL, duration_ms BIGINT NOT NULL, answers INTEGER NOT NULL,
        addresses VARCHAR DEFAULT '', resolver VARCHAR DEFAULT '', dnssec VARCHAR DEFAULT '',
        origin VARCHAR DEFAULT '', phishing VARCHAR DEFAULT '', block_reason VARCHAR DEFAULT '',
        reason VARCHAR DEFAULT '', trace VARCHAR DEFAULT ''
    );";

    #[test]
    fn transport_filter_matches_any_selected() {
        let mk = |at_ms, transport| QueryEvent {
            transport,
            ..event(at_ms, QuerySource::Upstream, 0)
        };
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                mk(1, Some(QueryTransport::Plain)),
                mk(2, Some(QueryTransport::Dot)),
                mk(3, Some(QueryTransport::Doh)),
                mk(4, None),
            ])
            .unwrap();
        let reader = store.reader().unwrap();

        // The stored transport reads back on the row.
        let all_rows = reader.query(&all(10)).unwrap();
        let seen: Vec<Option<QueryTransport>> =
            all_rows.iter().map(|r| r.event.transport).collect();
        assert_eq!(
            seen,
            vec![
                None,
                Some(QueryTransport::Doh),
                Some(QueryTransport::Dot),
                Some(QueryTransport::Plain)
            ],
            "newest first; the row without one reads back as None"
        );

        // Two selected transports match either, and nothing else.
        let rows = reader
            .query(&QueryFilter {
                transports: vec![QueryTransport::Dot, QueryTransport::Doh],
                ..all(10)
            })
            .unwrap();
        let times: Vec<i64> = rows.iter().map(|r| r.event.at_ms).collect();
        assert_eq!(times, vec![3, 2], "only the encrypted rows");

        // One selected transport matches only that one.
        let rows = reader
            .query(&QueryFilter {
                transports: vec![QueryTransport::Plain],
                ..all(10)
            })
            .unwrap();
        let times: Vec<i64> = rows.iter().map(|r| r.event.at_ms).collect();
        assert_eq!(times, vec![1]);
    }

    fn blocked_by(at_ms: i64, list: &str) -> QueryEvent {
        let mut event = event(at_ms, QuerySource::Blocked, 0);
        event.block_list = Some(list.to_owned());
        event
    }

    #[test]
    fn rc1_log_gains_block_list_idempotently_and_keeps_old_rows() {
        let db = TempDb::new();
        {
            let conn = Connection::open(&db.path).unwrap();
            conn.execute_batch(RC1_SCHEMA).unwrap();
            conn.execute(
                "INSERT INTO queries (at_ms, client, name, record_type, response_code, source, \
                 duration_ms, answers, reason) \
                 VALUES (1000, '192.168.20.10', 'old.test.', 1, 0, 'blocked', 1, 0, 'blocklist')",
                [],
            )
            .unwrap();
        }
        // Opened twice: the migration runs again without harm.
        for _ in 0..2 {
            let store = DuckStore::open(&db.path).unwrap();
            assert!(store.has_block_list);
        assert!(store.has_transport, "old log gains the transport column");
            assert!(columns(&store).iter().any(|c| c == "block_list"));
        }
        let store = DuckStore::open(&db.path).unwrap();
        store.insert_batch(&[blocked_by(2000, "sub-1")]).unwrap();
        let rows = store.recent(10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].name, "old.test.");
        let old: String = store
            .conn
            .query_row(
                "SELECT block_list FROM queries WHERE name = 'old.test.'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(old, "", "old rows read back empty");
        let reader = store.reader().unwrap();
        let synced = reader.since_local(0, 10).unwrap();
        assert_eq!(synced[0].block_list, None);
        assert_eq!(synced[1].block_list.as_deref(), Some("sub-1"));
        assert_eq!(
            reader.list_hits(0, 10_000, 10).unwrap(),
            vec![("sub-1".to_owned(), 1)]
        );
    }

    #[test]
    fn log_without_block_list_column_still_reads_and_writes() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(RC1_SCHEMA).unwrap();
        let store = DuckStore {
            conn,
            has_block_list: false,
            has_transport: false,
            memory_limit_mb: DEFAULT_BUDGET_MB,
        };
        store.insert_batch(&[blocked_by(10, "sub-1")]).unwrap();
        store
            .insert_remote("peer", &[blocked_by(20, "sub-2")])
            .unwrap();
        assert_eq!(store.recent(10).unwrap().len(), 1);
        let reader = store.reader().unwrap();
        let synced = reader.since_local(0, 10).unwrap();
        assert_eq!(synced.len(), 1);
        assert_eq!(synced[0].block_list, None);
        assert!(reader.list_hits(0, 100, 10).unwrap().is_empty());
        // Ohne Spalte traegt keine Zeile einen Weg: Filter liefert leer, nicht alles.
        let filtered = reader
            .query(&QueryFilter {
                transports: vec![QueryTransport::Dot],
                ..all(10)
            })
            .unwrap();
        assert!(filtered.is_empty(), "transport filter matches nothing");
    }

    #[test]
    fn list_hits_group_all_origins_in_the_window() {
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                blocked_by(100, "sub-1"),
                blocked_by(200, "sub-1"),
                blocked_by(300, "ads"),
                event(400, QuerySource::Blocked, 0),
                blocked_by(5_000, "sub-1"),
            ])
            .unwrap();
        store
            .insert_remote("peer", &[blocked_by(250, "ads"), blocked_by(260, "ads")])
            .unwrap();
        let reader = store.reader().unwrap();
        assert_eq!(
            reader.list_hits(0, 1_000, 10).unwrap(),
            vec![("ads".to_owned(), 3), ("sub-1".to_owned(), 2)]
        );
        assert_eq!(reader.list_hits(0, 1_000, 1).unwrap().len(), 1);
        assert!(reader.list_hits(1_000, 0, 10).unwrap().is_empty());
    }

    #[test]
    fn peer_rows_round_trip_with_and_without_block_list() {
        // A row from an older peer has no block_list field.
        let old = r#"{"at_ms":1,"client":"10.0.0.1","name":"a.example.","record_type":1,
            "response_code":0,"source":"blocked","duration_ms":0,"answers":0}"#;
        let event: QueryEvent = serde_json::from_str(old).unwrap();
        assert_eq!(event.block_list, None);
        // A newer peer may send fields this build does not know.
        let newer = r#"{"at_ms":2,"client":"10.0.0.1","name":"b.example.","record_type":1,
            "response_code":0,"source":"blocked","duration_ms":0,"answers":0,
            "block_list":"sub-9","future_field":"x"}"#;
        let fresh: QueryEvent = serde_json::from_str(newer).unwrap();
        assert_eq!(fresh.block_list.as_deref(), Some("sub-9"));
        // An unset key is not sent, so the wire shape matches older builds.
        let wire = serde_json::to_string(&event).unwrap();
        assert!(!wire.contains("block_list"), "{wire}");

        let store = DuckStore::open_in_memory().unwrap();
        store.insert_remote("peer", &[event, fresh]).unwrap();
        let reader = store.reader().unwrap();
        assert_eq!(
            reader.list_hits(0, 10, 10).unwrap(),
            vec![("sub-9".to_owned(), 1)]
        );
    }

    #[test]
    fn writes_survive_a_column_added_by_a_newer_build() {
        let store = DuckStore::open_in_memory().unwrap();
        store
            .conn
            .execute_batch("ALTER TABLE queries ADD COLUMN future_col VARCHAR DEFAULT 'x';")
            .unwrap();
        store
            .insert_batch(&[event(1, QuerySource::Upstream, 0)])
            .unwrap();
        assert_eq!(store.recent(5).unwrap().len(), 1);
        let future: String = store
            .conn
            .query_row("SELECT future_col FROM queries", [], |row| row.get(0))
            .unwrap();
        assert_eq!(future, "x");
    }

    #[test]
    fn insert_batch_round_trips_newest_first() {
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                event(1, QuerySource::Upstream, 0),
                event(2, QuerySource::Cache, 0),
                event(3, QuerySource::Upstream, 3),
            ])
            .unwrap();

        let recent = store.recent(10).unwrap();
        let times: Vec<i64> = recent.iter().map(|event| event.at_ms).collect();
        assert_eq!(times, vec![3, 2, 1]);
        assert_eq!(recent[0].response_code, 3);
        assert_eq!(recent[1].source, QuerySource::Cache);
        assert_eq!(
            recent[0].addresses,
            vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))],
            "resolved addresses round-trip through the log"
        );
    }

    #[test]
    fn rewrite_source_round_trips_and_counts_as_local() {
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                event(1, QuerySource::Local, 0),
                event(2, QuerySource::Rewrite, 0),
            ])
            .unwrap();

        // Newest first: the rewrite (at_ms 2) comes back with its own source.
        assert_eq!(store.recent(10).unwrap()[0].source, QuerySource::Rewrite);
        // Both a plain local answer and a rewrite count toward the "local" total.
        assert_eq!(store.stats().unwrap().local, 2);
    }

    #[test]
    fn recent_respects_the_limit() {
        let store = DuckStore::open_in_memory().unwrap();
        let events: Vec<QueryEvent> = (1..=5)
            .map(|at| event(at, QuerySource::Upstream, 0))
            .collect();
        store.insert_batch(&events).unwrap();
        assert_eq!(store.recent(2).unwrap().len(), 2);
    }

    #[test]
    fn stats_aggregate_sources_and_codes() {
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                event(1, QuerySource::Cache, 0),
                event(2, QuerySource::Upstream, 3),
                event(3, QuerySource::Upstream, 2),
                event(4, QuerySource::Local, 0),
            ])
            .unwrap();

        let stats = store.stats().unwrap();
        assert_eq!(stats.total, 4);
        assert_eq!(stats.cache_hits, 1);
        assert_eq!(stats.upstream, 2);
        assert_eq!(stats.local, 1);
        assert_eq!(stats.nxdomain, 1);
        assert_eq!(stats.servfail, 1);
    }

    #[test]
    fn day_buckets_by_hour_oldest_first() {
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                event(5, QuerySource::Upstream, 0),
                event(HOUR_MS - 1, QuerySource::Upstream, 0),
                event(HOUR_MS + 10, QuerySource::Upstream, 0),
            ])
            .unwrap();

        let buckets = store.day_buckets(None).unwrap();
        let shape: Vec<(i64, u64)> = buckets.iter().map(|b| (b.hour_ms, b.count)).collect();
        assert_eq!(shape, vec![(0, 2), (HOUR_MS, 1)]);
    }

    #[test]
    fn day_buckets_carry_blocked_duration_and_clients() {
        use std::net::{IpAddr, Ipv4Addr};

        let client_a = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 10));
        let client_b = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 20));
        let mk = |at_ms, source, client, duration_ms| QueryEvent {
            transport: None,
            at_ms,
            client,
            name: "example.com.".to_owned(),
            record_type: 1,
            response_code: 0,
            source,
            duration_ms,
            answers: 1,
            addresses: Vec::new(),
            resolver: None,
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: None,
            reason: None,
            trace: None,
        };
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                mk(5, QuerySource::Upstream, client_a, 10),
                mk(6, QuerySource::Blocked, client_a, 2),
                mk(7, QuerySource::Cache, client_b, 0),
            ])
            .unwrap();

        let buckets = store.day_buckets(None).unwrap();
        assert_eq!(buckets.len(), 1, "all three fall in hour 0");
        let hour = &buckets[0];
        assert_eq!(hour.count, 3);
        assert_eq!(hour.blocked, 1, "one blocked query");
        // Every query feeds the handling-time figures: 10 + 2 + 0.
        assert_eq!(hour.duration_sum_ms, 12, "all three durations summed");
        // The histogram bins all three: two instant (0 and 2 ms) in the low
        // buckets, the 10 ms one in the <=16 ms bucket.
        assert_eq!(hour.latency_hist[0], 1, "0 ms in the <=1 ms bucket");
        assert_eq!(hour.latency_hist[1], 1, "2 ms in the <=2 ms bucket");
        assert_eq!(hour.latency_hist[4], 1, "10 ms in the <=16 ms bucket");
        assert_eq!(hour.clients.get(&client_a), Some(&2));
        assert_eq!(hour.clients.get(&client_b), Some(&1));
    }

    #[test]
    fn day_buckets_seed_per_client_domain_counts() {
        use std::net::{IpAddr, Ipv4Addr};

        let client_a = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 10));
        let client_b = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 20));
        let mk = |at_ms, client, name: &str| QueryEvent {
            transport: None,
            at_ms,
            client,
            name: name.to_owned(),
            record_type: 1,
            response_code: 0,
            source: QuerySource::Upstream,
            duration_ms: 1,
            answers: 1,
            addresses: Vec::new(),
            resolver: None,
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: None,
            reason: None,
            trace: None,
        };
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                mk(5, client_a, "news.example."),
                mk(6, client_a, "news.example."),
                mk(7, client_a, "ads.example."),
                mk(8, client_b, "shop.example."),
            ])
            .unwrap();

        let buckets = store.day_buckets(None).unwrap();
        assert_eq!(buckets.len(), 1, "all four fall in hour 0");
        let domains = &buckets[0].client_domains;
        // client_a's two distinct domains are seeded with their counts.
        assert_eq!(
            domains.get(&client_a).and_then(|d| d.get("news.example.")),
            Some(&2)
        );
        assert_eq!(
            domains.get(&client_a).and_then(|d| d.get("ads.example.")),
            Some(&1)
        );
        // client_b's single domain, kept apart from client_a.
        assert_eq!(
            domains.get(&client_b).and_then(|d| d.get("shop.example.")),
            Some(&1)
        );
        assert!(
            domains
                .get(&client_b)
                .and_then(|d| d.get("news.example."))
                .is_none()
        );
    }

    #[test]
    fn day_buckets_seed_per_resolver_stats() {
        let client = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 10));
        let mk = |at_ms, resolver: Option<&str>, duration_ms, source| QueryEvent {
            transport: None,
            at_ms,
            client,
            name: "example.com.".to_owned(),
            record_type: 1,
            response_code: 0,
            source,
            duration_ms,
            answers: 1,
            addresses: Vec::new(),
            resolver: resolver.map(str::to_owned),
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: None,
            reason: None,
            trace: None,
        };
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                mk(1, Some("dns.quad9.net"), 10, QuerySource::Upstream),
                mk(2, Some("dns.quad9.net"), 20, QuerySource::Upstream),
                mk(
                    3,
                    Some("protective.joindns4.eu"),
                    100,
                    QuerySource::Upstream,
                ),
                // A cache hit carries no resolver and must not seed anything.
                mk(4, None, 0, QuerySource::Cache),
            ])
            .unwrap();

        let buckets = store.day_buckets(None).unwrap();
        assert_eq!(buckets.len(), 1, "all fall in hour 0");
        let resolvers = &buckets[0].resolvers;
        assert_eq!(
            resolvers.len(),
            2,
            "only the two upstreams, not the cache hit"
        );

        let quad9 = resolvers.get("dns.quad9.net").expect("quad9 seeded");
        assert_eq!(quad9.count, 2);
        assert_eq!(quad9.duration_sum_ms, 30, "10 + 20 ms summed");
        // 10 ms → <=16 bucket, 20 ms → <=32 bucket.
        assert_eq!(quad9.latency_hist[4], 1, "10 ms in the <=16 ms bucket");
        assert_eq!(quad9.latency_hist[5], 1, "20 ms in the <=32 ms bucket");

        let dns4eu = resolvers
            .get("protective.joindns4.eu")
            .expect("dns4eu seeded");
        assert_eq!(dns4eu.count, 1);
        assert_eq!(dns4eu.duration_sum_ms, 100);
        assert_eq!(dns4eu.latency_hist[7], 1, "100 ms in the <=128 ms bucket");
    }

    #[test]
    fn resolver_round_trips_through_the_log() {
        let store = DuckStore::open_in_memory().unwrap();
        let mut upstream = event(1, QuerySource::Upstream, 0);
        upstream.resolver = Some("dns.quad9.net".to_owned());
        let cached = event(2, QuerySource::Cache, 0); // no resolver
        store.insert_batch(&[upstream, cached]).unwrap();

        let recent = store.recent(10).unwrap();
        // Newest first: the cache hit has no resolver, the upstream one does.
        assert_eq!(recent[0].resolver, None);
        assert_eq!(recent[1].resolver.as_deref(), Some("dns.quad9.net"));
    }

    #[test]
    fn phishing_flag_round_trips_through_the_log() {
        use crate::event::{PhishingFlag, PhishingKind};

        let store = DuckStore::open_in_memory().unwrap();
        let mut warned = event(1, QuerySource::Upstream, 0);
        warned.phishing = Some(PhishingFlag {
            kind: PhishingKind::Lookalike,
            blocked: false,
            brand: Some("PayPal".to_owned()),
        });
        let mut blocked = event(2, QuerySource::Blocked, 3);
        blocked.phishing = Some(PhishingFlag {
            kind: PhishingKind::Nrd,
            blocked: true,
            brand: None,
        });
        let clean = event(3, QuerySource::Cache, 0); // no phishing flag
        store.insert_batch(&[warned, blocked, clean]).unwrap();

        let recent = store.recent(10).unwrap();
        // Newest first: the clean cache hit, then the NRD block, then the lookalike warn.
        assert_eq!(recent[0].phishing, None);
        assert_eq!(
            recent[1].phishing,
            Some(PhishingFlag {
                kind: PhishingKind::Nrd,
                blocked: true,
                brand: None,
            })
        );
        assert_eq!(
            recent[2].phishing,
            Some(PhishingFlag {
                kind: PhishingKind::Lookalike,
                blocked: false,
                brand: Some("PayPal".to_owned()),
            })
        );
    }

    #[test]
    fn phishing_filter_narrows_to_hits() {
        use crate::event::{PhishingFlag, PhishingKind};

        let store = DuckStore::open_in_memory().unwrap();
        let mut warned = event(1, QuerySource::Upstream, 0);
        warned.phishing = Some(PhishingFlag {
            kind: PhishingKind::Nrd,
            blocked: false,
            brand: None,
        });
        let mut blocked = event(2, QuerySource::Blocked, 3);
        blocked.phishing = Some(PhishingFlag {
            kind: PhishingKind::Lookalike,
            blocked: true,
            brand: Some("PayPal".to_owned()),
        });
        let clean = event(3, QuerySource::Cache, 0);
        store.insert_batch(&[warned, blocked, clean]).unwrap();
        let reader = store.reader().unwrap();

        let any: Vec<i64> = reader
            .query(&QueryFilter {
                phishing: Some(PhishingFilter::Any),
                ..all(10)
            })
            .unwrap()
            .iter()
            .map(|r| r.event.at_ms)
            .collect();
        assert_eq!(
            any,
            vec![2, 1],
            "both hits, newest first, not the clean row"
        );

        let warn: Vec<i64> = reader
            .query(&QueryFilter {
                phishing: Some(PhishingFilter::Warn),
                ..all(10)
            })
            .unwrap()
            .iter()
            .map(|r| r.event.at_ms)
            .collect();
        assert_eq!(warn, vec![1], "only the warn-mode hit");

        let block: Vec<i64> = reader
            .query(&QueryFilter {
                phishing: Some(PhishingFilter::Block),
                ..all(10)
            })
            .unwrap()
            .iter()
            .map(|r| r.event.at_ms)
            .collect();
        assert_eq!(block, vec![2], "only the block-mode hit");
    }

    /// A filter that reads everything, newest first, with a generous page size.
    fn all(limit: usize) -> QueryFilter {
        QueryFilter {
            limit,
            ..Default::default()
        }
    }

    #[test]
    fn empty_filter_matches_recent() {
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                event(1, QuerySource::Upstream, 0),
                event(2, QuerySource::Cache, 0),
                event(3, QuerySource::Blocked, 3),
            ])
            .unwrap();
        let reader = store.reader().unwrap();
        let rows = reader.query(&all(10)).unwrap();
        let times: Vec<i64> = rows.iter().map(|r| r.event.at_ms).collect();
        assert_eq!(times, vec![3, 2, 1], "newest first, same as recent");
    }

    #[test]
    fn filter_by_client_set_and_distinct_clients() {
        let mk = |at_ms, client: IpAddr| QueryEvent {
            transport: None,
            at_ms,
            client,
            name: "example.com.".to_owned(),
            record_type: 1,
            response_code: 0,
            source: QuerySource::Upstream,
            duration_ms: 1,
            answers: 1,
            addresses: Vec::new(),
            resolver: None,
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: None,
            reason: None,
            trace: None,
        };
        let a = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 10));
        let b = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 11));
        let c = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 12));
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[mk(1, a), mk(2, b), mk(3, a), mk(4, c)])
            .unwrap();
        let reader = store.reader().unwrap();

        // distinct_clients lists each address once.
        let mut clients = reader.distinct_clients(100).unwrap();
        clients.sort();
        assert_eq!(
            clients,
            vec![
                "192.168.20.10".to_owned(),
                "192.168.20.11".to_owned(),
                "192.168.20.12".to_owned()
            ]
        );

        // A client set restricts to just those addresses (a and c here).
        let rows = reader
            .query(&QueryFilter {
                clients: Some(vec!["192.168.20.10".to_owned(), "192.168.20.12".to_owned()]),
                ..all(10)
            })
            .unwrap();
        let times: Vec<i64> = rows.iter().map(|r| r.event.at_ms).collect();
        assert_eq!(times, vec![4, 3, 1], "only a's and c's rows, newest first");

        // An empty set matches nothing — a device filter that resolved to no
        // observed client must not read as "no filter".
        let none = reader
            .query(&QueryFilter {
                clients: Some(Vec::new()),
                ..all(10)
            })
            .unwrap();
        assert!(none.is_empty(), "empty client set returns no rows");
    }

    #[test]
    fn period_report_aggregates_over_the_window() {
        let mk = |at_ms, client: IpAddr, name: &str, source| QueryEvent {
            transport: None,
            at_ms,
            client,
            name: name.to_owned(),
            record_type: 1,
            response_code: 0,
            source,
            duration_ms: 10,
            answers: 1,
            addresses: Vec::new(),
            resolver: None,
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: None,
            reason: None,
            trace: None,
        };
        let a = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 10));
        let b = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 11));
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                mk(5, a, "old.example.", QuerySource::Upstream), // before window
                mk(100, a, "ads.example.", QuerySource::Blocked),
                mk(110, a, "ads.example.", QuerySource::Blocked),
                mk(120, b, "news.example.", QuerySource::Cache),
                mk(200, b, "shop.example.", QuerySource::Upstream),
                mk(300, a, "future.example.", QuerySource::Upstream), // at end bound, excluded
            ])
            .unwrap();
        let reader = store.reader().unwrap();

        // Window [100, 300): the four middle rows, old.example excluded (too early)
        // and future.example excluded (end is exclusive).
        let report = reader.period_report(100, 300, 10).unwrap();
        assert_eq!(report.total, 4);
        assert_eq!(report.blocked, 2);
        assert_eq!(report.cache, 1);
        assert_eq!(report.upstream, 1);
        assert_eq!(report.duration_sum_ms, 40, "4 rows × 10 ms");

        // Top blocked: only ads.example, twice.
        assert_eq!(report.top_blocked, vec![("ads.example.".to_owned(), 2)]);
        // Busiest client is a (two blocked + nothing else in window = 2) vs b (2).
        // a has 2 (both blocked), b has 2 (cache + upstream) → tie broken by address.
        let clients: Vec<&str> = report.top_clients.iter().map(|(c, _)| c.as_str()).collect();
        assert!(clients.contains(&"192.168.20.10"));
        assert!(clients.contains(&"192.168.20.11"));
        // Top domains include ads.example with the highest count.
        assert_eq!(
            report.top_domains.first().unwrap(),
            &("ads.example.".to_owned(), 2)
        );
    }

    #[test]
    fn blocked_counts_by_client_counts_only_blocked_in_window() {
        let mk = |at_ms, client: IpAddr, source| QueryEvent {
            transport: None,
            at_ms,
            client,
            name: "x.example.".to_owned(),
            record_type: 1,
            response_code: 0,
            source,
            duration_ms: 1,
            answers: 0,
            addresses: Vec::new(),
            resolver: None,
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: None,
            reason: None,
            trace: None,
        };
        let noisy = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let quiet = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                mk(5, noisy, QuerySource::Blocked), // before window
                mk(100, noisy, QuerySource::Blocked),
                mk(110, noisy, QuerySource::Blocked),
                mk(120, noisy, QuerySource::Blocked),
                mk(130, noisy, QuerySource::Upstream), // not blocked, ignored
                mk(140, quiet, QuerySource::Blocked),
                mk(300, noisy, QuerySource::Blocked), // at end bound, excluded
            ])
            .unwrap();
        // A peer's blocked row must not count toward this node's spike view.
        store
            .insert_remote("peer-1", &[mk(150, noisy, QuerySource::Blocked)])
            .unwrap();
        let reader = store.reader().unwrap();

        let counts = reader.blocked_counts_by_client(100, 300, 10).unwrap();
        // noisy: 3 blocked in window (not the upstream, not the out-of-window ones,
        // not the peer row); quiet: 1. Busiest first.
        assert_eq!(
            counts,
            vec![("10.0.0.1".to_owned(), 3), ("10.0.0.2".to_owned(), 1)]
        );
    }

    #[test]
    fn filter_by_source_type_code_resolver_and_time() {
        let client = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 10));
        let mk = |at_ms, source, record_type, response_code, resolver: Option<&str>| QueryEvent {
            transport: None,
            at_ms,
            client,
            name: "example.com.".to_owned(),
            record_type,
            response_code,
            source,
            duration_ms: 1,
            answers: 1,
            addresses: Vec::new(),
            resolver: resolver.map(str::to_owned),
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: None,
            reason: None,
            trace: None,
        };
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                mk(10, QuerySource::Blocked, 1, 3, None),
                mk(20, QuerySource::Upstream, 1, 0, Some("dns.quad9.net")),
                mk(30, QuerySource::Upstream, 28, 0, Some("dns.quad9.net")),
                mk(40, QuerySource::Cache, 1, 0, None),
                mk(50, QuerySource::Upstream, 1, 0, Some("one.one.one.one")),
            ])
            .unwrap();
        let reader = store.reader().unwrap();

        // Source OR: blocked and cache only.
        let rows = reader
            .query(&QueryFilter {
                sources: vec![QuerySource::Blocked, QuerySource::Cache],
                ..all(10)
            })
            .unwrap();
        let times: Vec<i64> = rows.iter().map(|r| r.event.at_ms).collect();
        assert_eq!(times, vec![40, 10]);

        // Record type (28 = AAAA).
        let rows = reader
            .query(&QueryFilter {
                record_type: Some(28),
                ..all(10)
            })
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].event.at_ms, 30);

        // Response code (3 = NXDOMAIN).
        let rows = reader
            .query(&QueryFilter {
                response_code: Some(3),
                ..all(10)
            })
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].event.at_ms, 10);

        // Resolver.
        let rows = reader
            .query(&QueryFilter {
                resolver: Some("dns.quad9.net".to_owned()),
                ..all(10)
            })
            .unwrap();
        let times: Vec<i64> = rows.iter().map(|r| r.event.at_ms).collect();
        assert_eq!(times, vec![30, 20]);

        // Time range (inclusive both ends).
        let rows = reader
            .query(&QueryFilter {
                start_ms: Some(20),
                end_ms: Some(40),
                ..all(10)
            })
            .unwrap();
        let times: Vec<i64> = rows.iter().map(|r| r.event.at_ms).collect();
        assert_eq!(times, vec![40, 30, 20]);
    }

    #[test]
    fn needle_matches_name_or_client() {
        let mk = |at_ms, client: &str, name: &str| QueryEvent {
            transport: None,
            at_ms,
            client: client.parse().unwrap(),
            name: name.to_owned(),
            record_type: 1,
            response_code: 0,
            source: QuerySource::Upstream,
            duration_ms: 1,
            answers: 1,
            addresses: Vec::new(),
            resolver: None,
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: None,
            reason: None,
            trace: None,
        };
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                mk(1, "192.168.20.10", "news.example."),
                mk(2, "192.168.20.20", "ADS.example."),
                mk(3, "10.0.0.5", "shop.test."),
            ])
            .unwrap();
        let reader = store.reader().unwrap();

        // Case-insensitive name match.
        let rows = reader
            .query(&QueryFilter {
                needle: Some("ads".to_owned()),
                ..all(10)
            })
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].event.at_ms, 2);

        // Client-address substring match.
        let rows = reader
            .query(&QueryFilter {
                needle: Some("192.168.20".to_owned()),
                ..all(10)
            })
            .unwrap();
        let times: Vec<i64> = rows.iter().map(|r| r.event.at_ms).collect();
        assert_eq!(times, vec![2, 1]);

        // A literal `%` must not act as a wildcard (it is escaped).
        let rows = reader
            .query(&QueryFilter {
                needle: Some("%".to_owned()),
                ..all(10)
            })
            .unwrap();
        assert!(rows.is_empty(), "literal % matches nothing here");
    }

    #[test]
    fn keyset_pagination_walks_every_row_once() {
        let store = DuckStore::open_in_memory().unwrap();
        // Ten rows, several sharing an at_ms, to exercise the rowid tie-break.
        let events: Vec<QueryEvent> = (0..10)
            .map(|i| event(100 + (i / 3), QuerySource::Upstream, 0))
            .collect();
        store.insert_batch(&events).unwrap();
        let reader = store.reader().unwrap();

        // Page through three at a time, following the cursor.
        let mut seen: Vec<i64> = Vec::new();
        let mut before: Option<Cursor> = None;
        loop {
            let rows = reader
                .query(&QueryFilter {
                    before,
                    limit: 3,
                    ..Default::default()
                })
                .unwrap();
            if rows.is_empty() {
                break;
            }
            for row in &rows {
                seen.push(row.event.at_ms);
            }
            let last = rows.last().unwrap();
            before = Some((last.event.at_ms, last.rowid));
            if rows.len() < 3 {
                break;
            }
        }

        assert_eq!(seen.len(), 10, "every row returned exactly once");
        // Monotonically non-increasing (newest first across page boundaries).
        assert!(seen.windows(2).all(|w| w[0] >= w[1]), "stays newest-first");
        let full = reader.query(&all(100)).unwrap();
        let expected: Vec<i64> = full.iter().map(|r| r.event.at_ms).collect();
        assert_eq!(seen, expected, "paginated order matches a single read");
    }

    #[test]
    fn origin_round_trips_and_node_local_views_exclude_peers() {
        let store = DuckStore::open_in_memory().unwrap();
        // Two local rows and one pulled from peer "nodeB".
        store
            .insert_batch(&[
                event(1, QuerySource::Upstream, 0),
                event(2, QuerySource::Cache, 0),
            ])
            .unwrap();
        store
            .insert_remote("nodeB", &[event(3, QuerySource::Upstream, 0)])
            .unwrap();

        // The explorer sees all three, each carrying its origin.
        let reader = store.reader().unwrap();
        let rows = reader.query(&all(10)).unwrap();
        assert_eq!(rows.len(), 3, "explorer unions local and peer rows");
        let peer_row = rows.iter().find(|r| r.event.at_ms == 3).unwrap();
        assert_eq!(peer_row.origin, "nodeB");
        let local_row = rows.iter().find(|r| r.event.at_ms == 1).unwrap();
        assert_eq!(local_row.origin, "", "a local row has an empty origin");

        // Filtering by origin narrows to one node.
        let only_peer = reader
            .query(&QueryFilter {
                origin: Some("nodeB".to_owned()),
                ..all(10)
            })
            .unwrap();
        assert_eq!(only_peer.len(), 1);
        assert_eq!(only_peer[0].event.at_ms, 3);

        // Node-local views (rehydrate sources) count only this node's rows.
        assert_eq!(store.stats().unwrap().total, 2, "stats exclude peer rows");
        assert_eq!(store.recent(10).unwrap().len(), 2, "recent excludes peers");

        // A node serves only its own rows to peers, oldest-first.
        let served = reader.since_local(0, 10).unwrap();
        let served_times: Vec<i64> = served.iter().map(|e| e.at_ms).collect();
        assert_eq!(served_times, vec![1, 2], "own rows only, oldest first");
    }

    #[test]
    fn insert_remote_is_idempotent_by_natural_key() {
        let store = DuckStore::open_in_memory().unwrap();
        let batch = [
            event(5, QuerySource::Upstream, 0),
            event(6, QuerySource::Cache, 0),
        ];
        store.insert_remote("nodeB", &batch).unwrap();

        // Re-ingesting the same rows: the caller filters against existing_keys.
        let reader = store.reader().unwrap();
        let existing = reader.existing_keys("nodeB", 0, i64::MAX).unwrap();
        let fresh: Vec<_> = batch
            .iter()
            .filter(|e| !existing.contains(&natural_key(e)))
            .cloned()
            .collect();
        assert!(fresh.is_empty(), "every row is recognised as already held");
        assert_eq!(
            existing.len(),
            2,
            "existing_keys reports both peer rows for this origin"
        );
    }

    #[test]
    fn prune_before_removes_old_rows_all_origins() {
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[event(100, QuerySource::Upstream, 0)])
            .unwrap();
        store
            .insert_remote("nodeB", &[event(150, QuerySource::Upstream, 0)])
            .unwrap();
        store
            .insert_batch(&[event(900, QuerySource::Upstream, 0)])
            .unwrap();

        let removed = store.prune_before(200).unwrap();
        assert_eq!(removed, 2, "both rows older than the cutoff go, any origin");
        let reader = store.reader().unwrap();
        let left = reader.query(&all(10)).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(
            left[0].event.at_ms, 900,
            "only the row at/after the cutoff stays"
        );
    }

    #[test]
    fn data_survives_reopening_the_file() {
        let temp = TempDb::new();
        {
            let store = DuckStore::open(&temp.path).unwrap();
            store
                .insert_batch(&[event(1, QuerySource::Upstream, 0)])
                .unwrap();
        }
        let reopened = DuckStore::open(&temp.path).unwrap();
        assert_eq!(reopened.stats().unwrap().total, 1);
        assert_eq!(reopened.recent(10).unwrap().len(), 1);
    }

    fn row(at_ms: i64, client: u8, name: &str, source: QuerySource, ms: u32) -> QueryEvent {
        let mut e = event(at_ms, source, 0);
        e.client = IpAddr::V4(Ipv4Addr::new(10, 0, 0, client));
        e.name = name.to_owned();
        e.duration_ms = ms;
        e
    }

    /// Local rows plus two peers, spread over a few 100 ms slots.
    fn mixed_store() -> DuckStore {
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                row(50, 1, "early.example.", QuerySource::Upstream, 1), // before window
                row(1_000, 1, "a.example.", QuerySource::Upstream, 10),
                row(1_050, 1, "ads.example.", QuerySource::Blocked, 0),
                row(1_099, 2, "b.example.", QuerySource::Cache, 2),
                row(1_300, 2, "ads.example.", QuerySource::Blocked, 0),
                row(1_500, 1, "end.example.", QuerySource::Upstream, 50), // at end, excluded
            ])
            .unwrap();
        store
            .insert_remote(
                "peer-a",
                &[
                    row(1_100, 3, "c.example.", QuerySource::Cache, 4),
                    row(1_150, 3, "track.example.", QuerySource::Blocked, 0),
                ],
            )
            .unwrap();
        store
            .insert_remote(
                "peer-b",
                &[row(1_200, 4, "d.example.", QuerySource::Rewrite, 6)],
            )
            .unwrap();
        store
    }

    #[test]
    fn slot_counts_fill_gaps_and_respect_bounds() {
        let store = mixed_store();
        let reader = store.reader().unwrap();
        let grid = reader
            .slot_counts(1_000, 1_500, 100, &OriginScope::All)
            .unwrap();
        let starts: Vec<i64> = grid.iter().map(|s| s.slot_ms).collect();
        assert_eq!(starts, vec![1_000, 1_100, 1_200, 1_300, 1_400]);
        assert_eq!(
            grid[0],
            SlotCount {
                slot_ms: 1_000,
                total: 3,
                blocked: 1,
                cached: 1,
                upstream: 1,
                clients: 2,
                median_ms: Some(2.0),
            }
        );
        assert_eq!((grid[1].total, grid[1].blocked, grid[1].cached), (2, 1, 1));
        assert_eq!(grid[2].total, 1);
        assert_eq!((grid[3].total, grid[3].blocked), (1, 1));
        // Empty slot and the excluded end row.
        assert_eq!(grid[4].total, 0);

        let local = reader
            .slot_counts(1_000, 1_500, 100, &OriginScope::Local)
            .unwrap();
        assert_eq!(local.iter().map(|s| s.total).sum::<u64>(), 4);
        assert_eq!(local[1].total, 0);

        let peer = reader
            .slot_counts(1_000, 1_500, 100, &OriginScope::Node("peer-a".into()))
            .unwrap();
        assert_eq!(peer.iter().map(|s| s.total).sum::<u64>(), 2);
        assert_eq!(peer[1].blocked, 1);

        // Partial last slot still gets its own entry.
        assert_eq!(
            reader
                .slot_counts(1_000, 1_250, 100, &OriginScope::All)
                .unwrap()
                .len(),
            3
        );
    }

    #[test]
    fn slot_counts_on_an_empty_log_are_all_zero() {
        let store = DuckStore::open_in_memory().unwrap();
        let reader = store.reader().unwrap();
        let grid = reader
            .slot_counts(0, 96 * 900_000, 900_000, &OriginScope::All)
            .unwrap();
        assert_eq!(grid.len(), 96);
        assert!(grid.iter().all(|s| s.total == 0));
        assert!(
            grid.iter()
                .all(|s| s.upstream == 0 && s.clients == 0 && s.median_ms.is_none()),
            "empty slots stay zero rows with no median"
        );
        assert_eq!(grid[95].slot_ms, 95 * 900_000);
        assert!(
            reader
                .slot_counts(10, 10, 5, &OriginScope::All)
                .unwrap()
                .is_empty()
        );
        assert!(
            reader
                .slot_counts(0, 10, 0, &OriginScope::All)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn slot_counts_by_origin_split_per_node() {
        let store = mixed_store();
        let reader = store.reader().unwrap();
        // Grid from 900, counting only [1_000, 1_500).
        let by = reader
            .slot_counts_by_origin(900, 200, 3, 1_000, 1_500)
            .unwrap();
        assert_eq!(by.len(), 3);
        let local = &by[""];
        assert_eq!(local.len(), 3);
        assert_eq!(local[0].slot_ms, 900);
        // 1_000, 1_050, 1_099 in [900, 1_100); 50 is outside the window.
        assert_eq!(
            (local[0].total, local[0].blocked, local[0].cached),
            (3, 1, 1)
        );
        assert_eq!(local[1].total, 0);
        assert_eq!(local[2].total, 1);
        assert_eq!(by["peer-a"][1].total, 2);
        assert_eq!(by["peer-b"][1].total, 1);
        assert!(!by.contains_key("peer-c"));
    }

    #[test]
    fn slot_counts_carry_upstream_clients_and_median() {
        let store = mixed_store();
        let reader = store.reader().unwrap();
        let grid = reader
            .slot_counts(1_000, 1_500, 100, &OriginScope::All)
            .unwrap();
        // Slot 1_000: upstream 10 ms, blocked 0 ms, cache 2 ms; clients .1 and .2.
        assert_eq!(
            (grid[0].upstream, grid[0].clients, grid[0].median_ms),
            (1, 2, Some(2.0))
        );
        // Slot 1_100: peer-a cache 4 ms and blocked 0 ms, both client .3.
        assert_eq!(
            (grid[1].upstream, grid[1].clients, grid[1].median_ms),
            (0, 1, Some(2.0))
        );
        // Slot 1_200: peer-b rewrite is not an upstream lookup.
        assert_eq!(
            (
                grid[2].total,
                grid[2].upstream,
                grid[2].clients,
                grid[2].median_ms
            ),
            (1, 0, 1, Some(6.0))
        );
        // Empty slot: no rows, no median.
        assert_eq!(
            (
                grid[4].total,
                grid[4].upstream,
                grid[4].clients,
                grid[4].median_ms
            ),
            (0, 0, 0, None)
        );
        // Same definition as the headline tile.
        let totals = reader
            .window_summary(1_000, 1_500, &OriginScope::All, 5)
            .unwrap()
            .totals;
        assert_eq!(grid.iter().map(|s| s.upstream).sum::<u64>(), totals.upstream);

        // Per origin: sparsamer Pfad, clients und median_ms bleiben leer.
        let by = reader
            .slot_counts_by_origin(900, 200, 3, 1_000, 1_500)
            .unwrap();
        assert_eq!((by[""][0].upstream, by[""][0].clients), (1, 0));
        assert_eq!(
            (by["peer-a"][1].clients, by["peer-a"][1].median_ms),
            (0, None)
        );
        assert_eq!(by["peer-b"][1].median_ms, None);
    }

    #[test]
    fn slot_upstream_sum_matches_tile_over_several_slots() {
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                row(1_000, 1, "a.example.", QuerySource::Upstream, 10),
                row(1_050, 2, "b.example.", QuerySource::Upstream, 20),
                row(1_120, 1, "c.example.", QuerySource::Cache, 2),
                row(1_210, 3, "d.example.", QuerySource::Upstream, 30),
                row(1_260, 1, "ads.example.", QuerySource::Blocked, 0),
                row(1_430, 2, "e.example.", QuerySource::Upstream, 40),
            ])
            .unwrap();
        store
            .insert_remote(
                "peer-a",
                &[
                    row(1_310, 4, "f.example.", QuerySource::Upstream, 15),
                    row(1_470, 4, "g.example.", QuerySource::Rewrite, 6),
                ],
            )
            .unwrap();
        let reader = store.reader().unwrap();
        let grid = reader
            .slot_counts(1_000, 1_500, 100, &OriginScope::All)
            .unwrap();
        let per_slot: Vec<u64> = grid.iter().map(|s| s.upstream).collect();
        assert_eq!(per_slot, vec![2, 0, 1, 1, 1]);
        let totals = reader
            .window_summary(1_000, 1_500, &OriginScope::All, 5)
            .unwrap()
            .totals;
        assert_eq!(grid.iter().map(|s| s.upstream).sum::<u64>(), totals.upstream);
        assert_eq!(totals.upstream, 5);

        let local = reader
            .slot_counts(1_000, 1_500, 100, &OriginScope::Local)
            .unwrap();
        let local_totals = reader
            .window_summary(1_000, 1_500, &OriginScope::Local, 5)
            .unwrap()
            .totals;
        assert_eq!(
            local.iter().map(|s| s.upstream).sum::<u64>(),
            local_totals.upstream
        );
    }

    #[test]
    fn merge_tally_adds_sums_and_weights_the_median() {
        // None plus Some: der vorhandene Median gewinnt.
        let mut slot = SlotCount {
            slot_ms: 100,
            ..SlotCount::default()
        };
        merge_tally(
            &mut slot,
            SlotCount {
                slot_ms: 0,
                total: 2,
                blocked: 1,
                cached: 0,
                upstream: 1,
                clients: 3,
                median_ms: Some(10.0),
            },
        );
        assert_eq!(
            (slot.slot_ms, slot.total, slot.blocked, slot.upstream),
            (100, 2, 1, 1)
        );
        assert_eq!((slot.clients, slot.median_ms), (3, Some(10.0)));

        // Some plus Some mit unterschiedlichen Gewichten: 2 Zeilen a 10, 6 Zeilen a 2.
        merge_tally(
            &mut slot,
            SlotCount {
                slot_ms: 0,
                total: 6,
                blocked: 0,
                cached: 4,
                upstream: 2,
                clients: 1,
                median_ms: Some(2.0),
            },
        );
        assert_eq!((slot.total, slot.cached, slot.upstream), (8, 4, 3));
        assert_eq!(slot.clients, 3);
        assert_eq!(slot.median_ms, Some(4.0));
    }

    #[test]
    fn weighted_median_without_rows() {
        assert_eq!(weighted_median(None, 0, None, 0), None);
        assert_eq!(weighted_median(Some(4.0), 0, Some(8.0), 0), Some(6.0));
        assert_eq!(weighted_median(None, 0, Some(8.0), 3), Some(8.0));
        assert_eq!(weighted_median(Some(4.0), 3, None, 0), Some(4.0));
    }

    #[test]
    fn window_summary_counts_median_and_top_lists() {
        let store = mixed_store();
        let reader = store.reader().unwrap();
        let all = reader
            .window_summary(1_000, 1_500, &OriginScope::All, 5)
            .unwrap();
        assert_eq!(all.totals.total, 7);
        assert_eq!(all.totals.blocked, 3);
        assert_eq!(all.totals.cached, 2);
        assert_eq!(all.totals.upstream, 1);
        assert_eq!(all.totals.active_clients, 4);
        // Durations 10,0,2,0,4,0,6: median 2.
        assert_eq!(all.totals.median_ms, Some(2.0));
        assert_eq!(all.top_blocked[0], ("ads.example.".to_owned(), 2));
        assert_eq!(all.top_blocked.len(), 2);
        let first = &all.top_clients[0];
        assert_eq!(first.count, 2);
        assert!(
            all.top_clients
                .iter()
                .any(|c| c.client == "10.0.0.3" && c.blocked == 1)
        );

        let local = reader
            .window_summary(1_000, 1_500, &OriginScope::Local, 1)
            .unwrap();
        assert_eq!(local.totals.total, 4);
        assert_eq!(local.totals.active_clients, 2);
        // Durations 10,0,2,0: median 1.
        assert_eq!(local.totals.median_ms, Some(1.0));
        assert_eq!(local.top_clients.len(), 1);
        assert_eq!(local.top_clients[0].client, "10.0.0.1");
        assert_eq!(local.top_clients[0].blocked, 1);

        let peer = reader
            .window_summary(1_000, 1_500, &OriginScope::Node("peer-b".into()), 5)
            .unwrap();
        assert_eq!(peer.totals.total, 1);
        assert_eq!(peer.totals.median_ms, Some(6.0));
        assert!(peer.top_blocked.is_empty());

        // End bound is exclusive, start inclusive.
        let edge = reader
            .window_summary(1_500, 1_501, &OriginScope::All, 5)
            .unwrap();
        assert_eq!(edge.totals.total, 1);
        let empty = reader
            .window_summary(1_501, 2_000, &OriginScope::All, 5)
            .unwrap();
        assert_eq!(empty.totals.total, 0);
        assert_eq!(empty.totals.median_ms, None);
        assert!(empty.top_clients.is_empty());
    }

    #[test]
    fn window_figures_count_clients_once_over_several_days() {
        const DAY: i64 = 24 * 60 * 60 * 1_000;
        let store = DuckStore::open_in_memory().unwrap();
        store
            .insert_batch(&[
                row(1_000, 1, "a.example.", QuerySource::Upstream, 2),
                row(1_000 + DAY, 1, "b.example.", QuerySource::Upstream, 4),
                row(1_000 + DAY, 2, "c.example.", QuerySource::Upstream, 6),
                row(1_000 + 2 * DAY, 1, "d.example.", QuerySource::Upstream, 8),
                row(1_000 + 2 * DAY, 3, "e.example.", QuerySource::Upstream, 10),
                row(1_000 + 5 * DAY, 4, "f.example.", QuerySource::Upstream, 100),
            ])
            .unwrap();
        let reader = store.reader().unwrap();

        // Drei Tage: Geraet 1 an jedem Tag, zaehlt einmal.
        let (clients, median) = reader
            .window_figures(0, 1_000 + 3 * DAY, &OriginScope::All)
            .unwrap();
        assert_eq!(clients, 3);
        // Dauern 2,4,6,8,10: Median 6.
        assert_eq!(median, Some(6.0));

        // Fenster ueber alle Tage nimmt den vierten Client mit.
        let (clients, _) = reader
            .window_figures(0, 1_000 + 6 * DAY, &OriginScope::All)
            .unwrap();
        assert_eq!(clients, 4);

        // Leeres Fenster und verdrehte Grenzen.
        assert_eq!(
            reader
                .window_figures(1_000 + 3 * DAY, 1_000 + 4 * DAY, &OriginScope::All)
                .unwrap(),
            (0, None)
        );
        assert_eq!(
            reader.window_figures(2_000, 1_000, &OriginScope::All).unwrap(),
            (0, None)
        );
    }

    #[test]
    fn window_figures_follow_the_origin_scope() {
        let store = mixed_store();
        let reader = store.reader().unwrap();
        let (all, _) = reader.window_figures(1_000, 1_500, &OriginScope::All).unwrap();
        assert_eq!(all, 4);
        let (local, _) = reader
            .window_figures(1_000, 1_500, &OriginScope::Local)
            .unwrap();
        assert_eq!(local, 2);
        let (peer, median) = reader
            .window_figures(1_000, 1_500, &OriginScope::Node("peer-b".into()))
            .unwrap();
        assert_eq!(peer, 1);
        assert_eq!(median, Some(6.0));
    }

    #[test]
    fn client_tallies_count_all_origins_with_blocked() {
        let store = mixed_store();
        let reader = store.reader().unwrap();
        let all = reader.client_tallies(1_000, 1_500, 100).unwrap();
        assert_eq!(all.iter().map(|c| c.count).sum::<u64>(), 7);
        assert_eq!(all.iter().map(|c| c.blocked).sum::<u64>(), 3);
        assert_eq!(all.len(), 4);
        assert!(all.windows(2).all(|w| w[0].count >= w[1].count));
        assert_eq!(reader.client_tallies(1_000, 1_500, 1).unwrap().len(), 1);
        assert!(reader.client_tallies(1_501, 2_000, 10).unwrap().is_empty());
        assert!(reader.client_tallies(2_000, 1_000, 10).unwrap().is_empty());
    }

    #[test]
    fn client_origin_counts_group_per_device_and_node() {
        let store = mixed_store();
        let reader = store.reader().unwrap();
        let rows = reader.client_origin_counts(0, 10_000).unwrap();
        assert!(!rows.is_empty());
        let total: u64 = rows.iter().map(|r| r.queries).sum();
        let all: u64 = reader
            .origin_summaries(0, 10_000)
            .unwrap()
            .iter()
            .map(|s| s.totals.total)
            .sum();
        assert_eq!(total, all);
        assert!(reader.client_origin_counts(5, 5).unwrap().is_empty());
    }

    #[test]
    fn origin_summaries_and_edges() {
        let store = mixed_store();
        let reader = store.reader().unwrap();
        let nodes = reader.origin_summaries(1_000, 1_500).unwrap();
        let origins: Vec<&str> = nodes.iter().map(|n| n.origin.as_str()).collect();
        assert_eq!(origins, vec!["", "peer-a", "peer-b"]);
        assert_eq!(nodes[0].totals.total, 4);
        assert_eq!(nodes[0].last_row_ms, Some(1_300));
        assert_eq!(nodes[1].totals.blocked, 1);
        assert_eq!(nodes[1].totals.median_ms, Some(2.0));
        assert_eq!(nodes[2].last_row_ms, Some(1_200));
        assert!(reader.origin_summaries(2_000, 2_000).unwrap().is_empty());

        assert_eq!(reader.first_row_ms(&OriginScope::All).unwrap(), Some(50));
        assert_eq!(
            reader.last_row_ms(&OriginScope::Local).unwrap(),
            Some(1_500)
        );
        assert_eq!(
            reader
                .first_row_ms(&OriginScope::Node("peer-a".into()))
                .unwrap(),
            Some(1_100)
        );
        assert_eq!(
            reader
                .last_row_ms(&OriginScope::Node("nope".into()))
                .unwrap(),
            None
        );
        let edges = reader.origin_edges().unwrap();
        let origins: Vec<&str> = edges.iter().map(|e| e.origin.as_str()).collect();
        assert_eq!(origins, vec!["", "peer-a", "peer-b"]);
        assert_eq!(edges[0].last_ms, 1_500);
        assert_eq!(edges[1].first_ms, 1_100);
        assert_eq!(edges.iter().map(|e| e.first_ms).min(), Some(50));
    }
}
