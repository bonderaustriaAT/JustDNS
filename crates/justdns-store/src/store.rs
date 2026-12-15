// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The query store the rest of JustDNS talks to. A cheap, cloneable handle
//! records each event into the hot in-memory view at once and streams it to a
//! dedicated writer thread that batches writes into the DuckDB log, so the DNS
//! path is never blocked on disk I/O. Reads are served from the hot view.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use tokio::task::JoinHandle;
use tracing::{error, warn};

use crate::duck::{
    AddressCountRow, ClientTally, Cursor, DuckReader, DuckStore, HistoryRow, OriginScope,
    OriginSummary, PeriodReport, QueryFilter, SlotCount, StoreError, TrackerScanRow, WindowSummary,
    natural_key, wall_now_ms,
};
use crate::event::{QueryEvent, QueryTrace};
use crate::recorder::{
    ActivityBucket, ClientActivity, ClientCount, DayStats, DomainCount, Recorder, ResolverStat,
    Stats,
};

/// Force a flush to DuckDB once this many events have accumulated.
const FLUSH_BATCH: usize = 128;
/// Flush whatever has accumulated at least this often, even below the batch.
const FLUSH_INTERVAL: Duration = Duration::from_secs(2);
/// Bound on the writer queue. Past this, new events still reach the hot view
/// but skip the durable log rather than slowing the DNS path.
const CHANNEL_CAPACITY: usize = 4096;
/// Most rows kept for retry while the log cannot be written; the oldest go first.
const MAX_RETAINED: usize = 10_000;
/// Retry backoff after a failed flush, doubling up to the max.
const RETRY_MIN: Duration = Duration::from_secs(2);
const RETRY_MAX: Duration = Duration::from_secs(60);
/// At most one warning per this interval for a recurring writer problem.
const WARN_INTERVAL: Duration = Duration::from_secs(60);
const WARN_INTERVAL_MS: i64 = 60_000;
/// Time budget per retention-prune pass; the rest continues on later ticks.
const PRUNE_BUDGET: Duration = Duration::from_secs(2);
/// Takt fuer das Leeren des DuckDB-Puffer-Caches.
const RELEASE_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// Erst ab dieser Belegung leeren.
const RELEASE_MIN_BYTES: u64 = 32 * 1024 * 1024;
/// How long the distinct-client list is reused.
const CLIENTS_CACHE_TTL: Duration = Duration::from_secs(60);
/// Largest distinct-client list kept in the cache (bounds its memory).
const CLIENTS_CACHE_MAX: usize = 50_000;

/// A message to the background writer: a log row (event + its origin, empty for a
/// locally answered query) or a retention prune up to a cutoff.
enum WriterMsg {
    Row(Box<QueryEvent>, String),
    Prune(i64),
    /// Flush the pending batch now and acknowledge, so a caller can be sure every
    /// queued row is queryable through the history reader before it reads.
    Flush(std::sync::mpsc::Sender<()>),
}

/// A wake signal for the alert evaluator. The evaluator runs a pass on a timer,
/// but a freshly recorded alert-worthy event (a phishing hit) bumps the
/// generation and wakes any waiter at once, so the notification webhook goes out
/// in a moment instead of waiting for the next tick. A monotonic generation
/// counter (rather than a bare notify) means a nudge that lands between passes is
/// not lost: the waiter compares against the generation it last saw.
#[derive(Default)]
struct AlertWaker {
    generation: Mutex<u64>,
    changed: Condvar,
}

/// Rate limit for the "queue full" warning: last warn time and drops since.
#[derive(Default)]
struct DropWarn {
    last_ms: AtomicI64,
    dropped: AtomicU64,
}

impl DropWarn {
    /// Count one drop; warn at most once per [`WARN_INTERVAL_MS`].
    fn note(&self, what: &str) {
        let dropped = self.dropped.fetch_add(1, Ordering::Relaxed) + 1;
        let now = wall_now_ms();
        let last = self.last_ms.load(Ordering::Relaxed);
        if now - last >= WARN_INTERVAL_MS
            && self
                .last_ms
                .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            self.dropped.store(0, Ordering::Relaxed);
            warn!(dropped, "query-log writer queue full; {what}");
            justdns_journal::info(justdns_journal::Area::Querylog, "queue-full")
                .detail(format!(
                    "writer queue full, {dropped} events dropped; {what}"
                ))
                .record();
        }
    }
}

/// Cached distinct-client list: when it was read and the list.
type ClientsCache = Mutex<Option<(Instant, Arc<Vec<String>>)>>;

/// The sending side of the writer thread. When the last [`Store`] clone goes,
/// the queue is closed and the thread joined, so its final flush and the DuckDB
/// teardown finish before process exit instead of racing it.
struct WriterLink {
    tx: Option<SyncSender<WriterMsg>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl WriterLink {
    fn try_send(&self, msg: WriterMsg) -> Result<(), TrySendError<WriterMsg>> {
        match &self.tx {
            Some(tx) => tx.try_send(msg),
            None => Err(TrySendError::Disconnected(msg)),
        }
    }
}

impl Drop for WriterLink {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Lock a mutex, recovering the data if a panic poisoned it.
fn relock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lese-Verbindungen fuer Auswertungen. Mehrere, damit Uhr, Cluster und Bereich
/// parallel statt nacheinander laufen. Speicherlimit gilt fuer die ganze DB.
const READERS: usize = 2;

struct ReaderPool {
    readers: Vec<Mutex<DuckReader>>,
    next: std::sync::atomic::AtomicUsize,
}

impl ReaderPool {
    fn new(duck: &DuckStore) -> Result<Self, StoreError> {
        let readers = (0..READERS)
            .map(|_| duck.reader().map(Mutex::new))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            readers,
            next: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// Freie Verbindung, sonst reihum warten.
    fn get(&self) -> MutexGuard<'_, DuckReader> {
        for reader in &self.readers {
            match reader.try_lock() {
                Ok(guard) => return guard,
                Err(TryLockError::Poisoned(poisoned)) => return poisoned.into_inner(),
                Err(TryLockError::WouldBlock) => {}
            }
        }
        let index =
            self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % self.readers.len();
        relock(&self.readers[index])
    }

    /// Alle Verbindungen frei: Guards fuer die Dauer der Cache-Freigabe.
    fn try_all(&self) -> Option<Vec<MutexGuard<'_, DuckReader>>> {
        self.readers
            .iter()
            .map(|reader| match reader.try_lock() {
                Ok(guard) => Some(guard),
                Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
                Err(TryLockError::WouldBlock) => None,
            })
            .collect()
    }
}

/// A cloneable handle to the query store.
#[derive(Clone)]
pub struct Store {
    recorder: Arc<Recorder>,
    writer: Arc<WriterLink>,
    /// Rate limit for queue-full warnings.
    drop_warn: Arc<DropWarn>,
    /// Short-lived cache of the distinct-client list.
    clients_cache: Arc<ClientsCache>,
    /// Wakes the alert evaluator the moment an alert-worthy event is recorded.
    alert: Arc<AlertWaker>,
    /// DuckDB connections for reading the full history. Cloned from the
    /// writer's connection before it was moved into the writer task, so they see
    /// flushed rows. Each behind a `Mutex` because a DuckDB connection is `!Sync`; a
    /// history read is a quick, blocking statement and never held across await.
    reader: Arc<ReaderPool>,
}

impl Store {
    /// Open the log at `path`, keep `capacity` events in the hot view, and start
    /// the writer thread. The returned [`JoinHandle`] resolves once the writer has
    /// flushed its final batch after the last handle is dropped. Must be called
    /// inside a tokio runtime.
    ///
    /// A log that cannot be opened (a corrupt file) is set aside as
    /// `<file>.corrupt-<ms>` (and its `.wal` alongside) and a fresh log is started,
    /// so a damaged file never crash-loops the node. Nothing is deleted. A file
    /// held by another process is not touched; that error is returned.
    pub fn open(
        path: impl AsRef<Path>,
        capacity: usize,
    ) -> Result<(Self, JoinHandle<()>), StoreError> {
        let path = path.as_ref();
        let duck = match DuckStore::open(path) {
            Ok(duck) => duck,
            Err(first) if path.exists() && !is_lock_error(&first) => {
                let moved = set_aside_corrupt(path, wall_now_ms());
                error!(
                    error = %first,
                    moved = ?moved,
                    "query log could not be opened; set it aside and starting a fresh log"
                );
                justdns_journal::fail(justdns_journal::Area::Querylog, "open")
                    .detail(format!(
                        "query log damaged ({first}), moved aside to {moved:?}, started a fresh log"
                    ))
                    .record();
                DuckStore::open(path)?
            }
            Err(error) => return Err(error),
        };
        Self::spawn(duck, Recorder::with_wall_clock(capacity))
    }

    /// Like [`Store::open`], but backed by an in-memory DuckDB log (tests). The
    /// day figures are not trimmed by wall clock, so fixed test times work.
    pub fn in_memory(capacity: usize) -> Result<(Self, JoinHandle<()>), StoreError> {
        Self::spawn(DuckStore::open_in_memory()?, Recorder::new(capacity))
    }

    fn spawn(duck: DuckStore, recorder: Recorder) -> Result<(Self, JoinHandle<()>), StoreError> {
        let recorder = Arc::new(recorder);
        // Rehydrate the hot view from the log so a restart continues the figures
        // rather than starting blank. Best-effort: a failed read starts blank.
        rehydrate(&duck, &recorder);

        // Clone the read connection off the same database before the original is
        // moved into the writer thread; afterwards the web layer cannot reach it.
        let reader = Arc::new(ReaderPool::new(&duck)?);
        let (tx, rx) = mpsc::sync_channel(CHANNEL_CAPACITY);
        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
        let idle_reader = reader.clone();
        let thread = std::thread::Builder::new()
            .name("justdns-querylog".to_owned())
            .spawn(move || {
                writer_loop(duck, rx, &idle_reader);
                let _ = done_tx.send(());
            })
            .map_err(|error| {
                StoreError::Io(format!("cannot start the query-log writer: {error}"))
            })?;
        let handle = tokio::spawn(async move {
            let _ = done_rx.await;
        });
        let writer = Arc::new(WriterLink {
            tx: Some(tx),
            thread: Some(thread),
        });
        Ok((
            Self {
                recorder,
                writer,
                drop_warn: Arc::new(DropWarn::default()),
                clients_cache: Arc::new(Mutex::new(None)),
                reader,
                alert: Arc::new(AlertWaker::default()),
            },
            handle,
        ))
    }

    /// Lock a history reader, recovering it if a panic poisoned the mutex.
    fn reader(&self) -> MutexGuard<'_, DuckReader> {
        self.reader.get()
    }

    /// Record a handled query: into the hot view at once, and queued for the
    /// durable log with an empty origin (this node). A full queue drops the durable
    /// write rather than blocking.
    pub fn record(&self, event: QueryEvent) {
        // A phishing hit is what the notification evaluator alerts on, so wake it
        // at once instead of letting the alert wait for the next timed pass.
        let alert_worthy = event.phishing.is_some();
        // The hot view never carries the heavy decision trace; only the durable
        // log on disk does. The reason tag (tiny) stays, so the live list can
        // colour it without a read.
        let mut hot = event.clone();
        hot.trace = None;
        self.recorder.record(hot);
        if self
            .writer
            .try_send(WriterMsg::Row(Box::new(event), String::new()))
            .is_err()
        {
            self.drop_warn.note("dropping durable log entries");
        }
        if alert_worthy {
            self.nudge_alert();
        }
    }

    /// The current alert generation, captured once before a wait so a nudge that
    /// lands during a pass is still seen on the next [`wait_for_alert`].
    pub fn alert_generation(&self) -> u64 {
        *relock(&self.alert.generation)
    }

    /// Block until an alert-worthy event is recorded (the generation moves past
    /// `*seen`) or `timeout` elapses, then store the generation reached in `*seen`.
    /// This is how the notification evaluator paces itself: a timed pass for the
    /// conditions it polls, plus an immediate wake when a phishing hit lands.
    pub fn wait_for_alert(&self, seen: &mut u64, timeout: Duration) {
        let guard = relock(&self.alert.generation);
        let (guard, _) = self
            .alert
            .changed
            .wait_timeout_while(guard, timeout, |generation| *generation == *seen)
            .unwrap_or_else(PoisonError::into_inner);
        *seen = *guard;
    }

    fn nudge_alert(&self) {
        let mut generation = relock(&self.alert.generation);
        *generation = generation.wrapping_add(1);
        self.alert.changed.notify_all();
    }

    /// Flush the pending write batch to the durable log and wait for it, so a
    /// caller that is about to read the history sees every row recorded so far.
    /// Best-effort: if the writer queue is full the flush is skipped, and if the
    /// writer does not acknowledge within a few seconds the wait gives up rather
    /// than blocking the caller.
    pub fn flush_blocking(&self) {
        let (ack, done) = std::sync::mpsc::channel();
        if self.writer.try_send(WriterMsg::Flush(ack)).is_ok() {
            let _ = done.recv_timeout(Duration::from_secs(5));
        }
    }

    /// Ingest a peer's events (pulled over the HA mesh), tagged with that peer's
    /// `origin` node id, into the **durable log only** — never the hot in-memory
    /// view, so the dashboard and its running totals stay this node's own (the
    /// explorer unions all nodes). Idempotent: `events` must be oldest-first; rows
    /// already held are skipped (the puller re-pulls its watermark inclusively).
    /// Returns the highest `at_ms` durably queued, to advance the watermark; `None`
    /// when nothing was queued. The hot view deliberately never sees these, and a
    /// restart rehydrates the dashboard from `origin = ''` alone.
    pub fn ingest_remote(&self, origin: &str, events: &[QueryEvent]) -> Option<i64> {
        let since_ms = events.first()?.at_ms;
        let until_ms = events.iter().map(|event| event.at_ms).max()?;
        let mut seen = self
            .reader()
            .existing_keys(origin, since_ms, until_ms)
            .unwrap_or_default();
        let mut watermark = None;
        for event in events {
            let key = natural_key(event);
            if seen.contains(&key) {
                // Already held (or a within-batch duplicate): count it as consumed.
                watermark = Some(event.at_ms);
                continue;
            }
            if self
                .writer
                .try_send(WriterMsg::Row(Box::new(event.clone()), origin.to_owned()))
                .is_err()
            {
                warn!("query-log writer queue full; pausing peer ingest for this cycle");
                break;
            }
            seen.insert(key);
            watermark = Some(event.at_ms);
        }
        watermark
    }

    /// Queue a retention prune: delete every durable row older than `cutoff_ms`
    /// (all origins). Best-effort and processed in order with the writes, so it
    /// never races the appender. A full queue drops it; the next cycle retries.
    pub fn prune(&self, cutoff_ms: i64) {
        if let Err(TrySendError::Full(_)) = self.writer.try_send(WriterMsg::Prune(cutoff_ms)) {
            self.drop_warn.note("skipping a retention prune");
        }
    }

    /// Clear the query log up to `cutoff_ms`: the durable rows go through the
    /// same queued prune as retention, the hot view is trimmed at once so the
    /// UI does not keep showing rows that are on their way out. `reset_totals`
    /// belongs to a purge of the whole log; a partial purge keeps the figures.
    ///
    /// Peer sync watermarks stay where they are on purpose. They never rewind,
    /// so a primary does not pull the deleted rows back in on the next cycle.
    pub fn clear_log(&self, cutoff_ms: i64, reset_totals: bool) {
        self.recorder.clear_before(cutoff_ms, reset_totals);
        self.prune(cutoff_ms);
    }

    /// The most recent events, newest first, up to `limit`.
    pub fn recent(&self, limit: usize) -> Vec<QueryEvent> {
        self.recorder.recent(limit)
    }

    /// The most recent events whose name or client address contains `needle`
    /// (case-insensitive), newest first, up to `limit`.
    pub fn search(&self, needle: &str, limit: usize) -> Vec<QueryEvent> {
        self.recorder.search(needle, limit)
    }

    /// Run a filtered, paginated query over the **full durable history** in
    /// DuckDB (not just the in-memory ring), newest first. Returns the matching
    /// events and, when a full page came back, the [`Cursor`] to pass as
    /// `filter.before` for the next page; `None` means the last page. The read
    /// is a quick blocking statement, so callers on an async runtime should wrap
    /// this in `spawn_blocking`.
    pub fn history(
        &self,
        filter: &QueryFilter,
    ) -> Result<(Vec<HistoryRow>, Option<Cursor>), StoreError> {
        let rows = { self.reader().query(filter)? };
        // A full page means there may be more; the cursor is the last row's key.
        let next = (rows.len() == filter.limit)
            .then(|| rows.last().map(|row| (row.event.at_ms, row.rowid)))
            .flatten();
        Ok((rows, next))
    }

    /// The decision trace for one log entry (matched by time, client, name and
    /// record type), read from the durable log on demand when its detail is opened.
    /// `None` when the row has no stored trace or no row matches. A quick blocking
    /// read; callers on an async runtime should wrap it in `spawn_blocking`.
    pub fn trace_for(
        &self,
        at_ms: i64,
        client: &str,
        name: &str,
        record_type: u16,
    ) -> Result<Option<QueryTrace>, StoreError> {
        self.reader().trace_for(at_ms, client, name, record_type)
    }

    /// This node's own (locally answered) events with `at_ms >= since_ms`, oldest
    /// first, up to `limit` — what a node serves to a peer over the HA mesh. Only
    /// own rows, so a four-node mesh never re-forwards another node's events. The
    /// read is a quick blocking statement; callers on an async runtime should wrap
    /// it in `spawn_blocking`.
    pub fn queries_since_local(
        &self,
        since_ms: i64,
        limit: usize,
    ) -> Result<Vec<QueryEvent>, StoreError> {
        self.reader().since_local(since_ms, limit)
    }

    /// Every distinct client address in the durable log, up to `limit`. The
    /// explorer resolves these against the device catalogue to turn a device- or
    /// group-filter (which may be a CIDR range) into the exact addresses to match.
    /// A quick blocking read; wrap async callers in `spawn_blocking`.
    pub fn distinct_clients(&self, limit: usize) -> Result<Vec<String>, StoreError> {
        self.reader().distinct_clients(limit)
    }

    /// Every distinct client address in the log for which `keep` is true, with no
    /// cap on how many addresses are scanned. The full list is cached for a
    /// minute (when it is not huge) so paging through a device filter does not
    /// rescan the log each time. A blocking read; wrap async callers in
    /// `spawn_blocking`.
    pub fn clients_matching<F>(&self, mut keep: F) -> Result<Vec<String>, StoreError>
    where
        F: FnMut(&str) -> bool,
    {
        let cached = relock(&self.clients_cache)
            .as_ref()
            .filter(|(at, _)| at.elapsed() < CLIENTS_CACHE_TTL)
            .map(|(_, list)| Arc::clone(list));
        if let Some(list) = cached {
            return Ok(list.iter().filter(|c| keep(c)).cloned().collect());
        }
        let mut all: Option<Vec<String>> = Some(Vec::new());
        let mut matched = Vec::new();
        self.reader().distinct_clients_each(|client| {
            if keep(&client) {
                matched.push(client.clone());
            }
            if let Some(list) = all.as_mut() {
                if list.len() < CLIENTS_CACHE_MAX {
                    list.push(client);
                } else {
                    // Too many to cache; keep streaming without it.
                    all = None;
                }
            }
        })?;
        if let Some(list) = all {
            *relock(&self.clients_cache) = Some((Instant::now(), Arc::new(list)));
        }
        Ok(matched)
    }

    /// Lookups per `(client, answer addresses)` over `[start_ms, end_ms]`, busiest
    /// first, up to `limit` groups; aggregated in SQL so the network view never
    /// loads raw rows. A blocking read; wrap async callers in `spawn_blocking`.
    pub fn address_counts(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
    ) -> Result<Vec<AddressCountRow>, StoreError> {
        self.reader().address_counts(start_ms, end_ms, limit)
    }

    /// Aggregate the durable log over `[start_ms, end_ms)` for a scheduled report —
    /// totals, source breakdown, DNSSEC verdicts, summed handling time and the top
    /// `top_n` domains / blocked domains / clients, over the whole cluster. A quick
    /// blocking read; wrap async callers in `spawn_blocking`.
    pub fn period_report(
        &self,
        start_ms: i64,
        end_ms: i64,
        top_n: usize,
    ) -> Result<PeriodReport, StoreError> {
        self.reader().period_report(start_ms, end_ms, top_n)
    }

    /// Gapless slot grid over `[start_ms, end_ms)` for `scope`. Blocking read.
    pub fn slot_counts(
        &self,
        start_ms: i64,
        end_ms: i64,
        slot_ms: i64,
        scope: &OriginScope,
    ) -> Result<Vec<SlotCount>, StoreError> {
        self.reader().slot_counts(start_ms, end_ms, slot_ms, scope)
    }

    /// Slot grids per origin, see [`DuckReader::slot_counts_by_origin`]. Blocking read.
    pub fn slot_counts_by_origin(
        &self,
        grid_start_ms: i64,
        slot_ms: i64,
        slots: usize,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<HashMap<String, Vec<SlotCount>>, StoreError> {
        self.reader()
            .slot_counts_by_origin(grid_start_ms, slot_ms, slots, from_ms, to_ms)
    }

    /// Totals and top lists over `[start_ms, end_ms)` for `scope`. Blocking read.
    pub fn window_summary(
        &self,
        start_ms: i64,
        end_ms: i64,
        scope: &OriginScope,
        top_n: usize,
    ) -> Result<WindowSummary, StoreError> {
        self.reader().window_summary(start_ms, end_ms, scope, top_n)
    }

    /// Clients and median handling time over `[start_ms, end_ms)` for `scope`.
    /// Both approximated. Blocking read.
    pub fn window_figures(
        &self,
        start_ms: i64,
        end_ms: i64,
        scope: &OriginScope,
    ) -> Result<(u64, Option<f64>), StoreError> {
        self.reader().window_figures(start_ms, end_ms, scope)
    }

    /// Total and blocked lookups per client over `[start_ms, end_ms)`, all
    /// origins, up to `limit` clients. Blocking read.
    pub fn client_tallies(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
    ) -> Result<Vec<ClientTally>, StoreError> {
        self.reader().client_tallies(start_ms, end_ms, limit)
    }

    /// Blocked lookups per list key over `[start_ms, end_ms)`, all origins, up
    /// to `limit` keys. Blocking read.
    pub fn list_hits(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
    ) -> Result<Vec<(String, u64)>, StoreError> {
        self.reader().list_hits(start_ms, end_ms, limit)
    }

    /// Per-origin totals over `[start_ms, end_ms)`. Blocking read.
    pub fn origin_summaries(
        &self,
        start_ms: i64,
        end_ms: i64,
    ) -> Result<Vec<OriginSummary>, StoreError> {
        self.reader().origin_summaries(start_ms, end_ms)
    }

    /// Anfragen je Gerät und Node, siehe [`DuckReader::client_origin_counts`].
    pub fn client_origin_counts(
        &self,
        start_ms: i64,
        end_ms: i64,
    ) -> Result<Vec<crate::ClientOrigin>, StoreError> {
        self.reader().client_origin_counts(start_ms, end_ms)
    }

    /// Oldest and newest row per origin, see [`DuckReader::origin_edges`]. Blocking read.
    pub fn origin_edges(&self) -> Result<Vec<crate::OriginEdge>, StoreError> {
        self.reader().origin_edges()
    }

    /// Oldest row time for `scope`. Blocking read.
    pub fn first_row_ms(&self, scope: &OriginScope) -> Result<Option<i64>, StoreError> {
        self.reader().first_row_ms(scope)
    }

    /// Newest row time for `scope`. Blocking read.
    pub fn last_row_ms(&self, scope: &OriginScope) -> Result<Option<i64>, StoreError> {
        self.reader().last_row_ms(scope)
    }

    /// How many **blocked** lookups each client made over `[start_ms, end_ms)`,
    /// busiest first, up to `limit` clients — the spike alert's input. Node-local
    /// only. A quick blocking read; wrap async callers in `spawn_blocking`.
    pub fn blocked_counts_by_client(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
    ) -> Result<Vec<(String, u64)>, StoreError> {
        self.reader()
            .blocked_counts_by_client(start_ms, end_ms, limit)
    }

    /// Per-client, per-name lookup counts over `[start_ms, end_ms)` for the
    /// privacy dashboard — which names each device reached and whether they were
    /// blocked — up to `limit` rows, busiest first. Node-local only. A quick
    /// blocking read; wrap async callers in `spawn_blocking`.
    pub fn tracker_scan(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
    ) -> Result<Vec<TrackerScanRow>, StoreError> {
        self.reader().tracker_scan(start_ms, end_ms, limit)
    }

    /// Stream the privacy scan, handing each row to `visit` as it is read rather
    /// than collecting them all. Lets the privacy views fold millions of lookups
    /// into a few hundred companies without holding the whole result set at once.
    /// A quick blocking read; wrap async callers in `spawn_blocking`.
    pub fn tracker_scan_each<F>(
        &self,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
        visit: F,
    ) -> Result<(), StoreError>
    where
        F: FnMut(TrackerScanRow),
    {
        self.reader()
            .tracker_scan_each(start_ms, end_ms, limit, visit)
    }

    /// A snapshot of the running totals.
    pub fn stats(&self) -> Stats {
        self.recorder.stats()
    }

    /// Hourly activity, oldest hour first.
    pub fn activity(&self) -> Vec<ActivityBucket> {
        self.recorder.activity()
    }

    /// Totals over the last day: queries handled, how many were blocked, and the
    /// mean handling time.
    pub fn day_stats(&self) -> DayStats {
        self.recorder.day_stats()
    }

    /// The busiest clients over the last day, most queries first, up to `n`.
    pub fn top_clients(&self, n: usize) -> Vec<ClientCount> {
        self.recorder.top_clients(n)
    }

    /// The domains `client` looked up most over the last day, most lookups first,
    /// up to `n`. Empty when the client made no recorded lookups in the window.
    pub fn top_domains_for_client(&self, client: std::net::IpAddr, n: usize) -> Vec<DomainCount> {
        self.recorder.top_domains_for_client(client, n)
    }

    /// The upstream resolvers that answered over the last day, busiest first, up
    /// to `n`, each with its answer count and handling-time figures. Empty when
    /// no query was forwarded to an upstream in the window.
    pub fn resolver_stats(&self, n: usize) -> Vec<ResolverStat> {
        self.recorder.resolver_stats(n)
    }

    /// Every client seen over the last day, with its query count and when it was
    /// last seen (most recently seen first). Feeds the devices view.
    pub fn client_activity(&self) -> Vec<ClientActivity> {
        self.recorder.client_activity()
    }

    pub fn query_type_counts(
        &self,
        start_ms: i64,
        end_ms: i64,
        scope: &OriginScope,
    ) -> Result<Vec<(u16, u64)>, StoreError> {
        self.reader().query_type_counts(start_ms, end_ms, scope)
    }

    pub fn block_reason_counts(
        &self,
        start_ms: i64,
        end_ms: i64,
        scope: &OriginScope,
    ) -> Result<Vec<(String, u64)>, StoreError> {
        self.reader().block_reason_counts(start_ms, end_ms, scope)
    }
}

/// Seed the hot view from the log. Each read is best-effort, so a damaged
/// aggregate leaves that part blank instead of failing startup.
fn rehydrate(duck: &DuckStore, recorder: &Recorder) {
    let recent = duck.recent(recorder.capacity()).unwrap_or_else(|error| {
        warn!(%error, "could not reload recent queries from the log");
        Vec::new()
    });
    let stats = duck.stats().unwrap_or_else(|error| {
        warn!(%error, "could not reload query totals from the log");
        Stats::default()
    });
    let day = duck
        .day_buckets(recorder.day_floor_ms())
        .unwrap_or_else(|error| {
            warn!(%error, "could not reload the day's activity from the log");
            Vec::new()
        });
    let loaded = recent.len();
    recorder.rehydrate(recent, stats, day);
    justdns_journal::info(justdns_journal::Area::Querylog, "reload")
        .detail(format!("{loaded} recent queries loaded from the log"))
        .record();
}

/// Whether an open error is another process holding the file lock (not damage).
fn is_lock_error(error: &StoreError) -> bool {
    let text = error.to_string().to_ascii_lowercase();
    text.contains("could not set lock") || text.contains("conflicting lock")
}

/// Rename the log and its `.wal` to `*.corrupt-<ms>`. Returns the new paths.
fn set_aside_corrupt(path: &Path, now_ms: i64) -> Vec<PathBuf> {
    let mut moved = Vec::new();
    let mut wal = path.as_os_str().to_owned();
    wal.push(".wal");
    for from in [path.to_path_buf(), PathBuf::from(wal)] {
        if !from.exists() {
            continue;
        }
        let mut to = from.as_os_str().to_owned();
        to.push(format!(".corrupt-{now_ms}"));
        let to = PathBuf::from(to);
        match std::fs::rename(&from, &to) {
            Ok(()) => moved.push(to),
            Err(error) => {
                error!(%error, path = %from.display(), "could not set the damaged query log aside")
            }
        }
    }
    moved
}

/// The writer's pending batch plus its retry and warning state.
struct Pending {
    batch: Vec<(QueryEvent, String)>,
    /// No size-triggered flush before this (backoff after a failure).
    retry_at: Option<Instant>,
    backoff: Duration,
    /// Rows dropped because the retained batch hit [`MAX_RETAINED`].
    dropped: u64,
    last_warn: Option<Instant>,
}

impl Pending {
    fn new() -> Self {
        Self {
            batch: Vec::with_capacity(FLUSH_BATCH),
            retry_at: None,
            backoff: RETRY_MIN,
            dropped: 0,
            last_warn: None,
        }
    }

    fn push(&mut self, row: (QueryEvent, String)) {
        if self.batch.len() >= MAX_RETAINED {
            // Keep the newest rows; drop the oldest beyond the cap.
            let excess = self.batch.len() + 1 - MAX_RETAINED;
            self.batch.drain(..excess);
            self.dropped += excess as u64;
        }
        self.batch.push(row);
    }

    fn in_backoff(&self) -> bool {
        self.retry_at.is_some_and(|at| Instant::now() < at)
    }

    /// Flush on size, unless a failed flush is waiting out its backoff.
    fn maybe_flush(&mut self, duck: &DuckStore) {
        if self.batch.len() >= FLUSH_BATCH && !self.in_backoff() {
            self.flush(duck);
        }
    }

    /// Timer/explicit flush; still honours the backoff after a failure.
    fn flush_due(&mut self, duck: &DuckStore) {
        if !self.in_backoff() {
            self.flush(duck);
        }
    }

    /// Write the batch. On failure the rows are kept (bounded) for a later retry
    /// so a transient error does not lose them, and the warning is rate-limited.
    fn flush(&mut self, duck: &DuckStore) {
        if self.batch.is_empty() {
            return;
        }
        match duck.insert_mixed(&self.batch) {
            Ok(()) => {
                self.batch.clear();
                if self.batch.capacity() > FLUSH_BATCH * 4 {
                    self.batch.shrink_to(FLUSH_BATCH);
                }
                if self.retry_at.take().is_some() || self.dropped > 0 {
                    warn!(
                        dropped = self.dropped,
                        "query-log writes recovered after a failure"
                    );
                    justdns_journal::transition(
                        justdns_journal::Area::Querylog,
                        "write",
                        true,
                        "write",
                        format!("writes work again, {} rows were dropped", self.dropped),
                    );
                }
                self.dropped = 0;
                self.backoff = RETRY_MIN;
            }
            Err(error) => {
                self.retry_at = Some(Instant::now() + self.backoff);
                self.backoff = (self.backoff * 2).min(RETRY_MAX);
                let now = Instant::now();
                // Records only the change to failing (deduped by transition).
                justdns_journal::transition(
                    justdns_journal::Area::Querylog,
                    "write",
                    false,
                    "write",
                    format!(
                        "query log write failed ({error}), {} rows waiting, retrying",
                        self.batch.len()
                    ),
                );
                if self
                    .last_warn
                    .is_none_or(|last| now.duration_since(last) >= WARN_INTERVAL)
                {
                    self.last_warn = Some(now);
                    warn!(
                        %error,
                        retained = self.batch.len(),
                        dropped = self.dropped,
                        "failed to write to the query log; retrying"
                    );
                }
            }
        }
    }
}

/// Drain events into batches and persist them, flushing on size or on a timer,
/// and once more when every sender has been dropped. Runs on its own thread, so
/// the blocking DuckDB work never stalls the async runtime.
fn writer_loop(duck: DuckStore, rx: mpsc::Receiver<WriterMsg>, reader: &ReaderPool) {
    let mut pending = Pending::new();
    let mut next_tick = Instant::now() + FLUSH_INTERVAL;
    let mut next_release = Instant::now() + RELEASE_INTERVAL;
    // A retention prune still to finish (it runs in time-bounded slices).
    let mut prune_to: Option<i64> = None;

    loop {
        let wait = next_tick.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(WriterMsg::Row(event, origin)) => {
                pending.push((*event, origin));
                pending.maybe_flush(&duck);
            }
            // Flush first so the prune sees every queued row, then delete on the
            // same connection (no race with the appender, which only this thread
            // drives).
            Ok(WriterMsg::Prune(cutoff_ms)) => {
                pending.flush_due(&duck);
                prune_to = Some(prune_to.map_or(cutoff_ms, |old| old.max(cutoff_ms)));
                run_prune(&duck, &mut prune_to);
            }
            // Flush on demand and acknowledge, so a caller waiting on the flush
            // knows every queued row is now in the log and queryable.
            Ok(WriterMsg::Flush(ack)) => {
                pending.flush_due(&duck);
                let _ = ack.send(());
            }
            Err(RecvTimeoutError::Timeout) => {
                next_tick = Instant::now() + FLUSH_INTERVAL;
                pending.flush_due(&duck);
                if prune_to.is_some() {
                    run_prune(&duck, &mut prune_to);
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                pending.flush(&duck);
                break;
            }
        }
        if Instant::now() >= next_release {
            next_release = Instant::now() + RELEASE_INTERVAL;
            pending.flush_due(&duck);
            release_idle_cache(&duck, reader);
        }
    }
}

/// DuckDB-Puffer-Cache leeren, wenn kein Lesezugriff laeuft. Schreiber ist
/// dieser Thread selbst, Leser blockiert der gehaltene Reader-Lock.
fn release_idle_cache(duck: &DuckStore, reader: &ReaderPool) {
    // Abfrage laeuft: naechster Takt.
    let Some(_guards) = reader.try_all() else {
        return;
    };
    let before = match duck.memory_usage_bytes() {
        Ok(bytes) if bytes >= RELEASE_MIN_BYTES => bytes,
        Ok(_) => return,
        Err(error) => {
            tracing::debug!(%error, "query log: cache size not readable");
            return;
        }
    };
    match duck.release_memory() {
        Ok(after) => tracing::debug!(before, after, "query log: cache released"),
        Err(error) => warn!(%error, "query log: cache release failed"),
    }
}

/// One time-bounded retention pass; clears `prune_to` once it is done.
fn run_prune(duck: &DuckStore, prune_to: &mut Option<i64>) {
    let Some(cutoff_ms) = *prune_to else {
        return;
    };
    match duck.prune_before_chunked(cutoff_ms, Some(PRUNE_BUDGET)) {
        Ok((removed, done)) => {
            if removed > 0 {
                tracing::debug!(removed, done, "pruned query-log rows past retention");
            }
            justdns_journal::transition(
                justdns_journal::Area::Querylog,
                "prune",
                true,
                "prune",
                "pruning works again",
            );
            if done {
                *prune_to = None;
            }
        }
        Err(error) => {
            warn!(%error, "failed to prune the query log");
            justdns_journal::transition(
                justdns_journal::Area::Querylog,
                "prune",
                false,
                "prune",
                format!("pruning old rows failed: {error}"),
            );
            *prune_to = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_release_waits_while_a_read_holds_the_reader() {
        let duck = DuckStore::open_in_memory().unwrap();
        let pool = ReaderPool::new(&duck).unwrap();
        let held = pool.get();
        // Darf nicht blockieren: Lock belegt, Freigabe faellt aus.
        release_idle_cache(&duck, &pool);
        drop(held);
        release_idle_cache(&duck, &pool);
    }

    #[test]
    fn reader_pool_serves_parallel_reads() {
        let duck = DuckStore::open_in_memory().unwrap();
        let pool = ReaderPool::new(&duck).unwrap();
        let first = pool.get();
        // Zweite Verbindung frei, kein Warten auf die erste.
        let second = pool.get();
        assert!(pool.try_all().is_none());
        drop((first, second));
        assert!(pool.try_all().is_some());
    }

    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::{AtomicU32, Ordering};

    fn event(at_ms: i64) -> QueryEvent {
        QueryEvent {
            transport: None,
            at_ms,
            client: IpAddr::V4(Ipv4Addr::new(192, 168, 20, 10)),
            name: "example.com.".to_owned(),
            record_type: 1,
            response_code: 0,
            source: crate::QuerySource::Upstream,
            duration_ms: 3,
            answers: 1,
            addresses: Vec::new(),
            resolver: None,
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: None,
            reason: None,
            trace: None,
        }
    }

    fn temp_path() -> std::path::PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        std::env::temp_dir().join(format!(
            "justdns-store-glue-{}-{}.duckdb",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[tokio::test]
    async fn record_updates_the_hot_view_immediately() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        store.record(event(1));
        store.record(event(2));

        assert_eq!(store.stats().total, 2);
        assert_eq!(store.recent(10).len(), 2);
    }

    #[tokio::test]
    async fn a_phishing_hit_nudges_the_alert_waker_but_a_plain_query_does_not() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        let before = store.alert_generation();

        // A plain query never wakes the notification evaluator.
        store.record(event(1));
        assert_eq!(
            store.alert_generation(),
            before,
            "a plain query does not nudge the alert waker"
        );

        // A phishing hit does, so the webhook goes out at once.
        let mut hit = event(2);
        hit.phishing = Some(crate::PhishingFlag {
            kind: crate::PhishingKind::Nrd,
            blocked: true,
            brand: None,
        });
        store.record(hit);
        assert_ne!(
            store.alert_generation(),
            before,
            "a phishing hit nudges the alert waker"
        );

        // A waiter that last saw `before` returns at once rather than waiting out
        // the timeout, because the generation has moved.
        let mut seen = before;
        store.wait_for_alert(&mut seen, Duration::from_secs(5));
        assert_ne!(seen, before, "the waiter observes the nudge immediately");
    }

    #[tokio::test]
    async fn ingest_remote_fills_the_log_but_not_the_hot_view() {
        let (store, _writer) = Store::in_memory(100).unwrap();
        store.record(event(1)); // a local query
        let peer = [event(2), event(3)];
        let watermark = store.ingest_remote("nodeB", &peer);
        assert_eq!(watermark, Some(3), "watermark is the newest ingested at_ms");

        // The hot view (dashboard totals) stays this node's own: just the local one.
        assert_eq!(store.stats().total, 1, "peer rows never reach the hot view");
        assert_eq!(store.recent(10).len(), 1);

        // Re-ingesting reports the same watermark so the puller advances; the hot
        // view is still untouched. (DB-level dedup by natural key is covered in the
        // duck tests, which flush and read back.)
        assert_eq!(store.ingest_remote("nodeB", &peer), Some(3));
        assert_eq!(store.stats().total, 1, "still only the local query");
    }

    #[tokio::test]
    async fn events_persist_and_rehydrate_after_restart() {
        let path = temp_path();
        {
            let (store, writer) = Store::open(&path, 100).unwrap();
            store.record(event(1));
            store.record(event(2));
            drop(store); // close the writer queue
            writer.await.unwrap(); // let the final batch flush
        }

        let (reopened, _writer) = Store::open(&path, 100).unwrap();
        assert_eq!(
            reopened.stats().total,
            2,
            "counters rehydrated from the log"
        );
        assert_eq!(reopened.recent(10).len(), 2);

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("duckdb.wal"));
    }

    #[tokio::test]
    async fn a_corrupt_log_is_set_aside_and_a_fresh_one_opens() {
        let path = temp_path();
        std::fs::write(&path, b"definitely not a duckdb file").unwrap();
        let (store, writer) = Store::open(&path, 10).expect("fresh log after recovery");
        store.record(event(1));
        drop(store);
        writer.await.unwrap();

        let dir = path.parent().unwrap();
        let stem = path.file_name().unwrap().to_string_lossy().into_owned();
        let aside: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(&format!("{stem}.corrupt-")))
            .collect();
        assert_eq!(aside.len(), 1, "the damaged file is kept, renamed");
        let kept = std::fs::read(dir.join(&aside[0])).unwrap();
        assert_eq!(kept, b"definitely not a duckdb file");

        let _ = std::fs::remove_file(dir.join(&aside[0]));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("duckdb.wal"));
    }

    #[test]
    fn retained_batch_is_capped_dropping_the_oldest() {
        let mut pending = Pending::new();
        for at in 0..(MAX_RETAINED as i64 + 5) {
            pending.push((event(at), String::new()));
        }
        assert_eq!(pending.batch.len(), MAX_RETAINED);
        assert_eq!(pending.dropped, 5);
        assert_eq!(pending.batch[0].0.at_ms, 5, "oldest rows dropped first");
    }

    #[tokio::test]
    async fn clients_matching_filters_and_uses_the_cache() {
        let (store, _writer) = Store::in_memory(10).unwrap();
        let mut other = event(2);
        other.client = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9));
        store.record(event(1));
        store.record(other);
        store.flush_blocking();
        let hit = store.clients_matching(|c| c == "10.0.0.9").unwrap();
        assert_eq!(hit, vec!["10.0.0.9".to_owned()]);
        // Cached: the same answer without a rescan.
        let all = store.clients_matching(|_| true).unwrap();
        assert_eq!(all.len(), 2);
    }

    #[tokio::test]
    async fn lifetime_totals_survive_beyond_the_recent_window() {
        let path = temp_path();
        {
            // A hot view that only keeps 2 events, but 5 go to the durable log.
            let (store, writer) = Store::open(&path, 2).unwrap();
            for at in 1..=5 {
                store.record(event(at));
            }
            drop(store);
            writer.await.unwrap();
        }

        let (reopened, _writer) = Store::open(&path, 2).unwrap();
        // The total reflects the whole log, not just the rehydrated window.
        assert_eq!(
            reopened.stats().total,
            5,
            "running totals survive a restart (and an update) in full"
        );
        // The recent ring is still bounded by the capacity.
        assert_eq!(reopened.recent(10).len(), 2);

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("duckdb.wal"));
    }
}
