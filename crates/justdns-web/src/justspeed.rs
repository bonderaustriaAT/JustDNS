// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{Datelike, Utc, Weekday};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use justdns_audit::AuditEntry;

use super::{AppState, Identity, cluster_role, record};

// ── DNS bypass ──────────────────────────────────────────────────────

/// Domains the speed module needs; bypassed if module is enabled.
pub const SPEED_BYPASS_DOMAINS: &[&str] = &[
    "librespeed.org",
    "speed.hetzner.de",
];

// ── Config ──────────────────────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum ServerMode {
    Auto,
    Custom,
}

impl Default for ServerMode {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeedSchedule {
    pub mon: bool,
    pub tue: bool,
    pub wed: bool,
    pub thu: bool,
    pub fri: bool,
    pub sat: bool,
    pub sun: bool,
    /// "HH:MM" entries, e.g. ["06:00", "18:00"].
    pub times: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ExpectedSpeed {
    pub download_mbps: f64,
    pub upload_mbps: f64,
}

impl Default for ExpectedSpeed {
    fn default() -> Self {
        Self {
            download_mbps: 100.0,
            upload_mbps: 40.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeedConfig {
    pub server_mode: ServerMode,
    pub custom_server: Option<String>,
    pub fallback_url: String,
    pub schedule: SpeedSchedule,
    pub expected: ExpectedSpeed,
    /// Alert when measured speed falls below this percent of expected.
    pub threshold_pct: u8,
    pub notify: bool,
}

impl Default for SpeedConfig {
    fn default() -> Self {
        Self {
            server_mode: ServerMode::Auto,
            custom_server: None,
            fallback_url: "https://speed.hetzner.de/100MB.bin".into(),
            schedule: SpeedSchedule::default(),
            expected: ExpectedSpeed::default(),
            threshold_pct: 80,
            notify: false,
        }
    }
}

// ── Result ──────────────────────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedResult {
    pub id: u64,
    pub timestamp: String,
    pub server_name: String,
    pub server_location: String,
    pub download_mbps: f64,
    pub upload_mbps: f64,
    pub latency_ms: f64,
    pub jitter_ms: f64,
    pub packet_loss_pct: f64,
}

// ── Aggregated stats ────────────────────────────────────────────────

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedStats {
    pub count: u64,
    pub avg_download: f64,
    pub avg_upload: f64,
    pub avg_latency: f64,
    pub min_download: f64,
    pub max_download: f64,
    pub min_upload: f64,
    pub max_upload: f64,
    pub min_latency: f64,
    pub max_latency: f64,
}

// ── Live-Fortschritt ────────────────────────────────────────────────

/// Phase eines laufenden Tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SpeedPhase {
    #[default]
    Idle,
    Server,
    Latency,
    Download,
    Upload,
    Done,
}

/// Zwischenstand waehrend eines Tests, nicht persistiert.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedProgress {
    pub running: bool,
    pub phase: SpeedPhase,
    pub server_name: String,
    pub download_mbps: f64,
    pub upload_mbps: f64,
    pub latency_ms: f64,
    pub jitter_ms: f64,
    /// Fortschritt der aktuellen Phase, 0 bis 100.
    pub phase_pct: f64,
    pub error: Option<String>,
}

// ── Persisted state ─────────────────────────────────────────────────

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    config: SpeedConfig,
    results: Vec<SpeedResult>,
    next_id: u64,
}

// ── Service ─────────────────────────────────────────────────────────

pub struct SpeedService {
    path: PathBuf,
    state: RwLock<Stored>,
    write: Mutex<()>,
    /// Prevents concurrent test runs.
    running: Mutex<bool>,
    /// Live-Zwischenstand des laufenden Tests.
    progress: RwLock<SpeedProgress>,
}

impl SpeedService {
    pub fn load(path: impl Into<PathBuf>) -> Arc<Self> {
        let path = path.into();
        let stored = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Stored>(&s).ok())
            .unwrap_or_default();
        Arc::new(Self {
            path,
            state: RwLock::new(stored),
            write: Mutex::new(()),
            running: Mutex::new(false),
            progress: RwLock::new(SpeedProgress::default()),
        })
    }

    fn save(&self) {
        let _guard = self.write.lock().unwrap();
        let state = self.state.read().unwrap();
        let json = serde_json::to_string_pretty(&*state).unwrap();
        if let Err(e) = std::fs::write(&self.path, json.as_bytes()) {
            warn!(error = %e, "JustSpeed Konfiguration nicht geschrieben");
        }
    }

    pub fn progress(&self) -> SpeedProgress {
        self.progress.read().unwrap().clone()
    }

    fn set_progress(&self, p: SpeedProgress) {
        *self.progress.write().unwrap() = p;
    }

    pub fn config(&self) -> SpeedConfig {
        self.state.read().unwrap().config.clone()
    }

    pub fn set_config(&self, cfg: SpeedConfig) {
        {
            let mut state = self.state.write().unwrap();
            state.config = cfg;
        }
        self.save();
    }

    pub fn results(&self, limit: usize, offset: usize) -> Vec<SpeedResult> {
        let state = self.state.read().unwrap();
        let total = state.results.len();
        if offset >= total {
            return Vec::new();
        }
        // newest first
        let start = total.saturating_sub(offset + limit);
        let end = total.saturating_sub(offset);
        state.results[start..end].iter().rev().cloned().collect()
    }

    pub fn latest(&self) -> Option<SpeedResult> {
        self.state.read().unwrap().results.last().cloned()
    }

    pub fn stats(&self, days: u64) -> SpeedStats {
        let state = self.state.read().unwrap();
        let cutoff = Utc::now() - chrono::Duration::days(days as i64);
        let cutoff_str = cutoff.to_rfc3339();
        let filtered: Vec<&SpeedResult> = state
            .results
            .iter()
            .filter(|r| r.timestamp.as_str() >= cutoff_str.as_str())
            .collect();
        if filtered.is_empty() {
            return SpeedStats::default();
        }
        let n = filtered.len() as f64;
        SpeedStats {
            count: filtered.len() as u64,
            avg_download: filtered.iter().map(|r| r.download_mbps).sum::<f64>() / n,
            avg_upload: filtered.iter().map(|r| r.upload_mbps).sum::<f64>() / n,
            avg_latency: filtered.iter().map(|r| r.latency_ms).sum::<f64>() / n,
            min_download: filtered.iter().map(|r| r.download_mbps).fold(f64::MAX, f64::min),
            max_download: filtered.iter().map(|r| r.download_mbps).fold(0.0_f64, f64::max),
            min_upload: filtered.iter().map(|r| r.upload_mbps).fold(f64::MAX, f64::min),
            max_upload: filtered.iter().map(|r| r.upload_mbps).fold(0.0_f64, f64::max),
            min_latency: filtered.iter().map(|r| r.latency_ms).fold(f64::MAX, f64::min),
            max_latency: filtered.iter().map(|r| r.latency_ms).fold(0.0_f64, f64::max),
        }
    }

    fn push_result(&self, mut result: SpeedResult) -> SpeedResult {
        {
            let mut state = self.state.write().unwrap();
            result.id = state.next_id;
            state.next_id += 1;
            state.results.push(result.clone());
            // 365 Tage maximal
            let cutoff = Utc::now() - chrono::Duration::days(365);
            let cutoff_str = cutoff.to_rfc3339();
            state.results.retain(|r| r.timestamp.as_str() >= cutoff_str.as_str());
        }
        self.save();
        result
    }
}

// ── Speedtest engine ────────────────────────────────────────────────

// Messmethodik nach RMBT (RTR-Netztest): 3 Verbindungen, 2 s Vortest, 7 s Fenster.
const DOWN_STREAMS: usize = 3;
const UP_STREAMS: usize = 3;
/// Vortest: waermt Verbindungen, bestimmt die Upload-Blockgroesse. Zaehlt nicht zur Messung.
const PRETEST: Duration = Duration::from_secs(2);
const WINDOW: Duration = Duration::from_secs(7);
/// LibreSpeed garbage.php: Anzahl 1-MB-Bloecke je Anfrage.
const DOWN_CHUNKS: u32 = 100;
/// Zielzeit je Upload-Block, bestimmt im Vortest die Blockgroesse.
const UP_BLOCK_SECS: f64 = 0.5;
const UP_BLOCK_MIN: u64 = 128 * 1024;
const UP_BLOCK_MAX: u64 = 32 * 1_048_576;
/// Obergrenze im Vortest: haelt den Vortest nahe an PRETEST.
const UP_PRETEST_MAX: u64 = 8 * 1_048_576;

#[derive(Clone, Debug, Deserialize)]
#[allow(non_snake_case)]
struct LibreSpeedServer {
    name: String,
    server: String,
    #[serde(default)]
    dlURL: String,
    #[serde(default)]
    ulURL: String,
    #[serde(default)]
    pingURL: String,
}

fn agent(total: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_per_read(Some(Duration::from_secs(5)))
        .timeout_per_write(Some(Duration::from_secs(5)))
        .timeout_global(Some(total))
        .build()
        .into()
}

fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

fn with_query(url: &str, param: &str) -> String {
    let sep = if url.contains('?') { '&' } else { '?' };
    format!("{url}{sep}{param}")
}

fn mbps(bytes: u64, secs: f64) -> f64 {
    (bytes as f64 * 8.0) / (secs * 1_000_000.0)
}

/// Latenz per HTTP HEAD auf einer wiederverwendeten Verbindung (Median, Jitter).
fn measure_latency(url: &str) -> (f64, f64) {
    latency_samples(url, 10)
}

fn latency_samples(url: &str, samples: usize) -> (f64, f64) {
    let agent = agent(Duration::from_secs(5));
    // Verbindungsaufbau nicht mitmessen
    if agent.head(url).call().is_err() {
        return (0.0, 0.0);
    }
    let mut times = Vec::new();
    for _ in 0..samples {
        let start = Instant::now();
        if agent.head(url).call().is_ok() {
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    if times.is_empty() {
        return (0.0, 0.0);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = times[times.len() / 2];
    // Jitter = Standardabweichung
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let variance = times.iter().map(|t| (t - mean).powi(2)).sum::<f64>() / times.len() as f64;
    (median, variance.sqrt())
}

/// Wartet Anlaufphase ab, misst dann Bytes im Fenster. Bricht ab wenn kein Stream mehr laeuft.
/// `report` bekommt laufend den bisherigen Mittelwert und den Phasenfortschritt.
fn run_window(
    counter: &AtomicU64,
    alive: &AtomicUsize,
    stop: &AtomicBool,
    report: &dyn Fn(f64, f64),
) -> f64 {
    let tick = Duration::from_millis(50);
    let total = (PRETEST + WINDOW).as_secs_f64();
    let begin = Instant::now();
    let mut ticks = 0u32;
    while begin.elapsed() < PRETEST && alive.load(Ordering::Relaxed) > 0 {
        std::thread::sleep(tick);
        ticks += 1;
        let secs = begin.elapsed().as_secs_f64();
        if ticks % 5 == 0 && secs > 0.1 {
            report(mbps(counter.load(Ordering::Relaxed), secs), secs / total * 100.0);
        }
    }
    let base = counter.load(Ordering::Relaxed);
    let start = Instant::now();
    while start.elapsed() < WINDOW && alive.load(Ordering::Relaxed) > 0 {
        std::thread::sleep(tick);
        ticks += 1;
        let secs = start.elapsed().as_secs_f64();
        if ticks % 5 == 0 && secs > 0.1 {
            let pct = (begin.elapsed().as_secs_f64() / total * 100.0).min(100.0);
            report(mbps(counter.load(Ordering::Relaxed) - base, secs), pct);
        }
    }
    let secs = start.elapsed().as_secs_f64();
    let bytes = counter.load(Ordering::Relaxed) - base;
    stop.store(true, Ordering::Relaxed);
    if secs < 0.5 {
        return 0.0;
    }
    mbps(bytes, secs)
}

fn download_worker(agent: &ureq::Agent, url: &str, counter: &AtomicU64, stop: &AtomicBool) {
    let mut buf = vec![0u8; 65536];
    let mut fails = 0;
    while !stop.load(Ordering::Relaxed) && fails < 3 {
        let Ok(response) = agent.get(url).call() else {
            fails += 1;
            continue;
        };
        let mut reader = response.into_body().into_reader();
        let mut got = 0u64;
        while !stop.load(Ordering::Relaxed) {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    got += n as u64;
                    counter.fetch_add(n as u64, Ordering::Relaxed);
                }
            }
        }
        if got == 0 {
            fails += 1;
        } else {
            fails = 0;
        }
    }
}

/// Download: mehrere parallele Streams, Mbit/s im Messfenster.
fn measure_download(url: &str, report: &dyn Fn(f64, f64)) -> f64 {
    let url = with_query(url, &format!("ckSize={DOWN_CHUNKS}"));
    let agent = agent(PRETEST + WINDOW + Duration::from_secs(10));
    let counter = AtomicU64::new(0);
    let alive = AtomicUsize::new(DOWN_STREAMS);
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        for _ in 0..DOWN_STREAMS {
            s.spawn(|| {
                download_worker(&agent, &url, &counter, &stop);
                alive.fetch_sub(1, Ordering::Relaxed);
            });
        }
        run_window(&counter, &alive, &stop, report)
    })
}

/// Liefert Blockdaten bis `left` leer ist.
/// Zaehlt bewusst nicht mit: gezaehlt wird erst nach der Serverantwort.
struct UploadBody<'a> {
    block: &'a [u8],
    left: u64,
    stop: &'a AtomicBool,
}

impl Read for UploadBody<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("stop"));
        }
        let n = (buf.len().min(self.block.len()) as u64).min(self.left) as usize;
        buf[..n].copy_from_slice(&self.block[..n]);
        self.left -= n as u64;
        Ok(n)
    }
}

/// Nicht komprimierbarer Block (xorshift).
fn noise_block(len: usize) -> Vec<u8> {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(len);
    out
}

/// Sendet einen Block und wartet die Serverantwort ab.
fn post_block(agent: &ureq::Agent, url: &str, block: &[u8], blob: u64, stop: &AtomicBool) -> bool {
    let mut body = UploadBody { block, left: blob, stop };
    match agent
        .post(url)
        .header("Content-Type", "application/octet-stream")
        .header("Content-Length", blob.to_string())
        .send(ureq::SendBody::from_reader(&mut body))
    {
        Ok(mut response) => {
            let _ = response.body_mut().read_to_vec();
            true
        }
        Err(_) => false,
    }
}

/// Blockgroesse aus der im Vortest gemessenen Rate: eine Anfrage soll rund
/// `UP_BLOCK_SECS` dauern, damit im Messfenster genug Bloecke bestaetigt werden.
fn up_block_size(bytes_per_sec: f64) -> u64 {
    let per_stream = (bytes_per_sec / UP_STREAMS as f64).max(1.0);
    ((per_stream * UP_BLOCK_SECS) as u64).clamp(UP_BLOCK_MIN, UP_BLOCK_MAX)
}

/// Vortest auf einer Verbindung: waermt die Strecke und schaetzt die Rate.
/// Liefert Blockgroesse und geschaetzte Mbit/s.
fn upload_pretest(
    agent: &ureq::Agent,
    url: &str,
    block: &[u8],
    report: &dyn Fn(f64, f64),
) -> (u64, f64) {
    let stop = AtomicBool::new(false);
    let total = (PRETEST + WINDOW).as_secs_f64();
    let begin = Instant::now();
    let mut blob = UP_BLOCK_MIN;
    let mut bytes = 0u64;
    let mut secs = 0.0;
    while begin.elapsed() < PRETEST {
        if !post_block(agent, url, block, blob, &stop) {
            break;
        }
        bytes += blob;
        secs = begin.elapsed().as_secs_f64();
        report(mbps(bytes, secs), (secs / total * 100.0).min(100.0));
        blob = (blob * 2).min(UP_PRETEST_MAX);
    }
    if bytes == 0 || secs <= 0.0 {
        return (UP_BLOCK_MIN, 0.0);
    }
    (up_block_size(bytes as f64 / secs), mbps(bytes, secs))
}

/// Zaehlwerk der Messphase: bestaetigte Bytes und Zeitpunkt der letzten
/// Bestaetigung in Mikrosekunden seit `origin`.
struct UpTally {
    bytes: AtomicU64,
    done_us: AtomicU64,
    origin: Instant,
    stop: AtomicBool,
}

impl UpTally {
    fn new() -> Self {
        Self {
            bytes: AtomicU64::new(0),
            done_us: AtomicU64::new(0),
            origin: Instant::now(),
            stop: AtomicBool::new(false),
        }
    }

    fn confirm(&self, blob: u64) {
        self.bytes.fetch_add(blob, Ordering::Relaxed);
        self.done_us
            .fetch_max(self.origin.elapsed().as_micros() as u64, Ordering::Relaxed);
    }

    /// Mbit/s aus bestaetigten Bytes bis zur letzten Bestaetigung.
    fn rate(&self) -> Option<f64> {
        let secs = self.done_us.load(Ordering::Relaxed) as f64 / 1_000_000.0;
        let bytes = self.bytes.load(Ordering::Relaxed);
        (bytes > 0 && secs > 0.0).then(|| mbps(bytes, secs))
    }
}

/// Sendet Bloecke und zaehlt erst nach der Serverantwort.
fn upload_worker(agent: &ureq::Agent, url: &str, block: &[u8], blob: u64, tally: &UpTally) {
    let mut fails = 0;
    while !tally.stop.load(Ordering::Relaxed) && fails < 3 {
        if post_block(agent, url, block, blob, &tally.stop) {
            // Nach Fensterende bestaetigte Bloecke zaehlen nicht mehr mit.
            if tally.stop.load(Ordering::Relaxed) {
                return;
            }
            tally.confirm(blob);
            fails = 0;
        } else {
            fails += 1;
        }
    }
}

/// Upload: Vortest, dann parallele Streams im Messfenster.
/// Gezaehlt werden nur vom Server bestaetigte Bloecke, sonst zaehlen Bytes mit,
/// die noch im Sendepuffer stehen, und die Rate faellt zu hoch aus.
fn measure_upload(url: &str, report: &dyn Fn(f64, f64)) -> f64 {
    let block = noise_block(1_048_576);
    let agent = agent(PRETEST + WINDOW + Duration::from_secs(30));
    let total = (PRETEST + WINDOW).as_secs_f64();
    let (blob, pre_mbps) = upload_pretest(&agent, url, &block, report);

    let tally = UpTally::new();
    let alive = AtomicUsize::new(UP_STREAMS);
    std::thread::scope(|s| {
        for _ in 0..UP_STREAMS {
            s.spawn(|| {
                upload_worker(&agent, url, &block, blob, &tally);
                alive.fetch_sub(1, Ordering::Relaxed);
            });
        }
        let tick = Duration::from_millis(50);
        let mut ticks = 0u32;
        while tally.origin.elapsed() < WINDOW && alive.load(Ordering::Relaxed) > 0 {
            std::thread::sleep(tick);
            ticks += 1;
            if ticks % 5 == 0 {
                let pct = ((PRETEST.as_secs_f64() + tally.origin.elapsed().as_secs_f64()) / total
                    * 100.0)
                    .min(100.0);
                report(tally.rate().unwrap_or(pre_mbps), pct);
            }
        }
        tally.stop.store(true, Ordering::Relaxed);
        tally.rate().unwrap_or(pre_mbps)
    })
}

/// Wie `run_speed_test`, meldet aber jeden Zwischenstand an `report`.
pub fn run_speed_test_reporting(
    config: &SpeedConfig,
    report: &dyn Fn(SpeedProgress),
) -> Result<SpeedResult, String> {
    let mut live = SpeedProgress {
        running: true,
        phase: SpeedPhase::Server,
        ..SpeedProgress::default()
    };
    report(live.clone());

    let (server_name, server_location, dl_url, ul_url, ping_url) = match config.server_mode {
        ServerMode::Auto => select_server()?,
        ServerMode::Custom => {
            let url = config
                .custom_server
                .as_deref()
                .ok_or("Kein eigener Server eingetragen")?;
            (
                url.to_owned(),
                "Eigener Server".into(),
                join_url(url, "download"),
                join_url(url, "upload"),
                url.to_owned(),
            )
        }
    };

    live.server_name = server_name.clone();
    live.phase = SpeedPhase::Latency;
    live.phase_pct = 0.0;
    report(live.clone());

    let (latency, jitter) = measure_latency(&ping_url);

    live.latency_ms = (latency * 100.0).round() / 100.0;
    live.jitter_ms = (jitter * 100.0).round() / 100.0;
    live.phase = SpeedPhase::Download;
    live.phase_pct = 0.0;
    report(live.clone());

    let download = {
        let base = live.clone();
        measure_download(&dl_url, &|mbps, pct| {
            let mut p = base.clone();
            p.download_mbps = (mbps * 100.0).round() / 100.0;
            p.phase_pct = pct;
            report(p);
        })
    };

    live.download_mbps = (download * 100.0).round() / 100.0;
    live.phase = SpeedPhase::Upload;
    live.phase_pct = 0.0;
    report(live.clone());

    let upload = {
        let base = live.clone();
        measure_upload(&ul_url, &|mbps, pct| {
            let mut p = base.clone();
            p.upload_mbps = (mbps * 100.0).round() / 100.0;
            p.phase_pct = pct;
            report(p);
        })
    };

    live.upload_mbps = (upload * 100.0).round() / 100.0;
    live.phase = SpeedPhase::Done;
    live.phase_pct = 100.0;
    live.running = false;
    report(live);

    Ok(SpeedResult {
        id: 0,
        timestamp: Utc::now().to_rfc3339(),
        server_name,
        server_location,
        download_mbps: (download * 100.0).round() / 100.0,
        upload_mbps: (upload * 100.0).round() / 100.0,
        latency_ms: (latency * 100.0).round() / 100.0,
        jitter_ms: (jitter * 100.0).round() / 100.0,
        packet_loss_pct: 0.0,
    })
}

fn server_urls(server: &LibreSpeedServer) -> (String, String, String) {
    let part = |path: &str, fallback: &str| {
        join_url(&server.server, if path.is_empty() { fallback } else { path })
    };
    (
        part(&server.dlURL, "download"),
        part(&server.ulURL, "upload"),
        part(&server.pingURL, "empty.php"),
    )
}

fn select_server() -> Result<(String, String, String, String, String), String> {
    let mut list_body = Vec::new();
    agent(Duration::from_secs(10))
        .get("https://librespeed.org/backend-servers/servers.php")
        .call()
        .map_err(|e| format!("Serverliste nicht abrufbar: {e}"))?
        .into_body()
        .into_reader()
        .take(2_000_000)
        .read_to_end(&mut list_body)
        .map_err(|e| format!("Serverliste lesen: {e}"))?;
    let servers: Vec<LibreSpeedServer> =
        serde_json::from_slice(&list_body).map_err(|e| format!("Serverliste ungueltig: {e}"))?;

    if servers.is_empty() {
        return Err("Keine LibreSpeed-Server gefunden".into());
    }

    // Latenz-Vortest gegen alle Server parallel
    let latencies: Vec<f64> = std::thread::scope(|s| {
        let handles: Vec<_> = servers
            .iter()
            .take(64)
            .map(|server| s.spawn(move || latency_samples(&server_urls(server).2, 3).0))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or(0.0))
            .collect()
    });

    let server = servers
        .iter()
        .zip(&latencies)
        .filter(|(_, lat)| **lat > 0.0)
        .min_by(|a, b| a.1.partial_cmp(b.1).unwrap())
        .map(|(s, _)| s)
        .ok_or("Kein erreichbarer Server gefunden")?;

    let (dl_url, ul_url, ping_url) = server_urls(server);
    Ok((
        server.name.clone(),
        server.server.clone(),
        dl_url,
        ul_url,
        ping_url,
    ))
}

// ── Scheduler ───────────────────────────────────────────────────────

fn day_enabled(sched: &SpeedSchedule, wd: Weekday) -> bool {
    match wd {
        Weekday::Mon => sched.mon,
        Weekday::Tue => sched.tue,
        Weekday::Wed => sched.wed,
        Weekday::Thu => sched.thu,
        Weekday::Fri => sched.fri,
        Weekday::Sat => sched.sat,
        Weekday::Sun => sched.sun,
    }
}

/// Pruefen ob jetzt ein geplanter Zeitpunkt ist (Minute genau).
pub fn is_scheduled_now(sched: &SpeedSchedule, tz: &str) -> bool {
    let now = if let Ok(tz) = tz.parse::<chrono_tz::Tz>() {
        Utc::now().with_timezone(&tz).naive_local()
    } else {
        Utc::now().naive_utc()
    };
    let wd = now.weekday();
    if !day_enabled(sched, wd) {
        return false;
    }
    let now_hm = now.time().format("%H:%M").to_string();
    sched.times.iter().any(|t| t == &now_hm)
}

/// Scheduler-Thread: prueft jede Minute ob ein Test ansteht.
pub(crate) fn spawn_scheduler(state: AppState) {
    super::liveness::spawn_supervised("justspeed-scheduler", None, move || {
        std::thread::sleep(Duration::from_secs(30));
        move || {
            let settings = state.config.get();
            if !settings.modules.just_speed.enabled
                || !settings.modules.just_speed.consent_given
            {
                std::thread::sleep(Duration::from_secs(60));
                return;
            }

            if !cluster_role(&state).is_primary {
                std::thread::sleep(Duration::from_secs(60));
                return;
            }

            let config = state.speed.config();
            let tz = &settings.timezone;
            if is_scheduled_now(&config.schedule, tz) {
                run_and_store(&state);
            }
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

fn run_and_store(state: &AppState) {
    let speed = &state.speed;
    {
        let mut running = speed.running.lock().unwrap();
        if *running {
            return;
        }
        *running = true;
    }

    let config = speed.config();
    let result = {
        let svc = speed.clone();
        run_speed_test_reporting(&config, &move |p| svc.set_progress(p))
    };
    *speed.running.lock().unwrap() = false;

    match result {
        Ok(result) => {
            let result = speed.push_result(result);
            info!(
                download = result.download_mbps,
                upload = result.upload_mbps,
                latency = result.latency_ms,
                server = %result.server_name,
                "Speedtest abgeschlossen"
            );
            check_threshold(state, &config, &result);
        }
        Err(e) => {
            warn!(error = %e, "Speedtest fehlgeschlagen");
        }
    }
}

fn check_threshold(state: &AppState, config: &SpeedConfig, result: &SpeedResult) {
    if !config.notify {
        return;
    }
    let threshold = config.threshold_pct as f64 / 100.0;
    let dl_ok = result.download_mbps >= config.expected.download_mbps * threshold;
    let ul_ok = result.upload_mbps >= config.expected.upload_mbps * threshold;
    if !dl_ok || !ul_ok {
        let body = format!(
            "Download {:.1} Mbit/s (erwartet {:.0}), Upload {:.1} Mbit/s (erwartet {:.0})",
            result.download_mbps,
            config.expected.download_mbps,
            result.upload_mbps,
            config.expected.upload_mbps,
        );
        let notifications = &state.config.get().notifications;
        super::notify::dispatch(notifications, "speed_below", "Speedtest unter Schwelle", &body);
    }
}

// ── API Handler ─────────────────────────────────────────────────────

/// GET /api/speed/config
pub(crate) async fn get_config(State(state): State<AppState>) -> Json<SpeedConfig> {
    Json(state.speed.config())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedConfigUpdate {
    pub server_mode: Option<ServerMode>,
    pub custom_server: Option<Option<String>>,
    pub fallback_url: Option<String>,
    pub schedule: Option<SpeedSchedule>,
    pub expected: Option<ExpectedSpeed>,
    pub threshold_pct: Option<u8>,
    pub notify: Option<bool>,
}

/// PUT /api/speed/config
pub(crate) async fn put_config(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<SpeedConfigUpdate>,
) -> Json<SpeedConfig> {
    let mut cfg = state.speed.config();
    if let Some(mode) = body.server_mode {
        cfg.server_mode = mode;
    }
    if let Some(server) = body.custom_server {
        cfg.custom_server = server;
    }
    if let Some(url) = body.fallback_url {
        cfg.fallback_url = url;
    }
    if let Some(schedule) = body.schedule {
        cfg.schedule = schedule;
    }
    if let Some(expected) = body.expected {
        cfg.expected = expected;
    }
    if let Some(pct) = body.threshold_pct {
        cfg.threshold_pct = pct.clamp(1, 100);
    }
    if let Some(notify) = body.notify {
        cfg.notify = notify;
    }
    state.speed.set_config(cfg.clone());
    info!(user = %identity.username, "JustSpeed-Konfiguration aktualisiert");
    record(&state, AuditEntry::success(&identity.username, "speed.config.update"));
    Json(cfg)
}

/// POST /api/speed/run
pub(crate) async fn run_test(
    State(state): State<AppState>,
    identity: Identity,
) -> Result<Json<SpeedResult>, (StatusCode, String)> {
    let settings = state.config.get();
    if !settings.modules.just_speed.enabled {
        return Err((StatusCode::CONFLICT, "JustSpeed ist deaktiviert".into()));
    }
    if !settings.modules.just_speed.consent_given {
        return Err((StatusCode::CONFLICT, "Zustimmung zur externen Datennutzung fehlt".into()));
    }

    {
        let running = state.speed.running.lock().unwrap();
        if *running {
            return Err((StatusCode::CONFLICT, "Ein Speedtest laeuft bereits".into()));
        }
    }

    let speed = state.speed.clone();
    let config = speed.config();

    // Test blockierend im Threadpool ausfuehren
    let result = tokio::task::spawn_blocking(move || {
        *speed.running.lock().unwrap() = true;
        let svc = speed.clone();
        let r = run_speed_test_reporting(&config, &move |p| svc.set_progress(p));
        if let Err(e) = &r {
            speed.set_progress(SpeedProgress {
                running: false,
                phase: SpeedPhase::Done,
                error: Some(e.clone()),
                ..SpeedProgress::default()
            });
        }
        *speed.running.lock().unwrap() = false;
        r
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Fehler: {e}")))?
    .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;

    let result = state.speed.push_result(result);
    info!(user = %identity.username, download = result.download_mbps, "Manueller Speedtest");
    record(&state, AuditEntry::success(&identity.username, "speed.run"));
    Ok(Json(result))
}

/// GET /api/speed/progress
pub(crate) async fn get_progress(State(state): State<AppState>) -> Json<SpeedProgress> {
    Json(state.speed.progress())
}

#[derive(Deserialize)]
pub struct ResultsQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

/// GET /api/speed/results
pub(crate) async fn get_results(
    State(state): State<AppState>,
    Query(q): Query<ResultsQuery>,
) -> Json<Vec<SpeedResult>> {
    let limit = q.limit.unwrap_or(50).min(500);
    let offset = q.offset.unwrap_or(0);
    Json(state.speed.results(limit, offset))
}

/// GET /api/speed/results/latest
pub(crate) async fn get_latest(State(state): State<AppState>) -> Json<Option<SpeedResult>> {
    Json(state.speed.latest())
}

#[derive(Deserialize)]
pub struct StatsQuery {
    pub period: Option<String>,
}

fn parse_period(s: &str) -> u64 {
    let s = s.trim().to_lowercase();
    if s.ends_with('d') {
        s[..s.len() - 1].parse().unwrap_or(7)
    } else if s.ends_with('h') {
        let hours: u64 = s[..s.len() - 1].parse().unwrap_or(24);
        (hours + 23) / 24
    } else {
        s.parse().unwrap_or(7)
    }
}

/// GET /api/speed/stats
pub(crate) async fn get_stats(
    State(state): State<AppState>,
    Query(q): Query<StatsQuery>,
) -> Json<SpeedStats> {
    let days = parse_period(q.period.as_deref().unwrap_or("7d"));
    Json(state.speed.stats(days))
}

/// POST /api/speed/consent
pub(crate) async fn post_consent(
    State(state): State<AppState>,
    identity: Identity,
) -> Json<serde_json::Value> {
    let _ = state.config.update(|settings| {
        settings.modules.just_speed.consent_given = true;
        settings.modules.just_speed.consent_ts = Some(Utc::now().to_rfc3339());
    });
    info!(user = %identity.username, "JustSpeed Zustimmung erteilt");
    record(&state, AuditEntry::success(&identity.username, "speed.consent"));
    Json(serde_json::json!({ "ok": true }))
}

// ── Tests ───────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_helpers() {
        assert_eq!(join_url("https://a.example/", "backend/empty.php"), "https://a.example/backend/empty.php");
        assert_eq!(join_url("https://a.example/backend", "/garbage.php"), "https://a.example/backend/garbage.php");
        assert_eq!(with_query("https://a.example/g.php", "ckSize=100"), "https://a.example/g.php?ckSize=100");
        assert_eq!(with_query("https://a.example/g.php?r=1", "ckSize=100"), "https://a.example/g.php?r=1&ckSize=100");
    }

    #[test]
    fn upload_body_fills_and_stops() {
        let block = noise_block(1000);
        let stop = AtomicBool::new(false);
        let mut body = UploadBody { block: &block, left: 2500, stop: &stop };
        let mut out = Vec::new();
        body.read_to_end(&mut out).unwrap();
        assert_eq!(out.len(), 2500);
        stop.store(true, Ordering::Relaxed);
        assert!(body.read(&mut [0u8; 8]).is_err());
    }

    #[test]
    fn tally_rate_needs_confirmed_block() {
        let tally = UpTally::new();
        assert!(tally.rate().is_none());
        std::thread::sleep(Duration::from_millis(20));
        tally.confirm(1_000_000);
        let rate = tally.rate().expect("Rate nach bestaetigtem Block");
        assert!(rate > 0.0, "rate = {rate}");
    }

    #[test]
    fn block_size_follows_rate() {
        // 30 MByte/s auf 3 Streams, 0,5 s je Block
        assert_eq!(up_block_size(30.0 * 1_048_576.0), 5 * 1_048_576);
        // langsame Leitung: Untergrenze
        assert_eq!(up_block_size(1000.0), UP_BLOCK_MIN);
        // sehr schnelle Leitung: Obergrenze
        assert_eq!(up_block_size(10e9), UP_BLOCK_MAX);
        assert_eq!(up_block_size(0.0), UP_BLOCK_MIN);
    }

    #[test]
    fn window_ends_without_streams() {
        let counter = AtomicU64::new(0);
        let start = Instant::now();
        let rate = run_window(&counter, &AtomicUsize::new(0), &AtomicBool::new(false), &|_, _| {});
        assert_eq!(rate, 0.0);
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn schedule_check() {
        let mut sched = SpeedSchedule::default();
        sched.mon = true;
        sched.times.push("06:00".into());
        // Prueft nur die Logik, nicht die Uhrzeit
        assert!(!day_enabled(&sched, Weekday::Tue));
        assert!(day_enabled(&sched, Weekday::Mon));
    }

    #[test]
    fn config_defaults() {
        let cfg = SpeedConfig::default();
        assert_eq!(cfg.threshold_pct, 80);
        assert_eq!(cfg.server_mode, ServerMode::Auto);
    }

    #[test]
    fn stats_empty() {
        let stats = SpeedStats::default();
        assert_eq!(stats.count, 0);
    }

    #[test]
    fn parse_period_variants() {
        assert_eq!(parse_period("7d"), 7);
        assert_eq!(parse_period("24h"), 1);
        assert_eq!(parse_period("30d"), 30);
        assert_eq!(parse_period("90"), 90);
    }
}
