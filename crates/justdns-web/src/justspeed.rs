// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::PathBuf;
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
    "ip-api.com",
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

#[derive(Deserialize)]
struct GeoIpResponse {
    lat: f64,
    lon: f64,
}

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
    #[serde(default)]
    lat: String,
    #[serde(default)]
    lon: String,
}

fn haversine(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r = 6371.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    r * 2.0 * a.sqrt().asin()
}

/// Latenz per HTTP HEAD (10 Versuche, Median).
fn measure_latency(url: &str) -> (f64, f64) {
    let mut times = Vec::new();
    for _ in 0..10 {
        let start = Instant::now();
        let ok = ureq::head(url).call().is_ok();
        if ok {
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

/// Download-Messung: Bytes pro Sekunde ueber 10 Sekunden.
/// `report` bekommt laufend den bisherigen Mittelwert und den Phasenfortschritt.
fn measure_download(url: &str, report: &dyn Fn(f64, f64)) -> f64 {
    let start = Instant::now();
    let mut total_bytes: u64 = 0;
    let limit = Duration::from_secs(10);
    let mut last_report = Instant::now();

    match ureq::get(url).call() {
        Ok(response) => {
            let mut buf = [0u8; 65536];
            let mut reader = response.into_body().into_reader();
            loop {
                let elapsed = start.elapsed();
                if elapsed > limit {
                    break;
                }
                match std::io::Read::read(&mut reader, &mut buf) {
                    Ok(0) => break,
                    Ok(n) => total_bytes += n as u64,
                    Err(_) => break,
                }
                if last_report.elapsed() >= Duration::from_millis(250) {
                    last_report = Instant::now();
                    let secs = elapsed.as_secs_f64();
                    if secs > 0.1 {
                        let mbps = (total_bytes as f64 * 8.0) / (secs * 1_000_000.0);
                        report(mbps, secs / limit.as_secs_f64() * 100.0);
                    }
                }
            }
        }
        Err(_) => return 0.0,
    }

    let elapsed = start.elapsed().as_secs_f64();
    if elapsed < 0.1 {
        return 0.0;
    }
    (total_bytes as f64 * 8.0) / (elapsed * 1_000_000.0) // Mbit/s
}

/// Upload-Messung: generierte Daten POST-en, Bytes/Sekunde.
/// `report` bekommt laufend den bisherigen Mittelwert und den Phasenfortschritt.
fn measure_upload(url: &str, report: &dyn Fn(f64, f64)) -> f64 {
    let chunk = vec![0u8; 1_048_576]; // 1 MB
    let start = Instant::now();
    let mut total_bytes: u64 = 0;
    let limit = Duration::from_secs(10);

    // Mehrere Runden bis Zeitlimit
    while start.elapsed() < limit {
        let size = chunk.len().min(
            ((limit.as_secs_f64() - start.elapsed().as_secs_f64()) * 10_000_000.0) as usize,
        );
        if size == 0 {
            break;
        }
        let data = &chunk[..size];
        match ureq::post(url)
            .header("Content-Type", "application/octet-stream")
            .send(data)
        {
            Ok(_) => total_bytes += size as u64,
            Err(_) => break,
        }
        let secs = start.elapsed().as_secs_f64();
        if secs > 0.1 {
            let mbps = (total_bytes as f64 * 8.0) / (secs * 1_000_000.0);
            report(mbps, (secs / limit.as_secs_f64() * 100.0).min(100.0));
        }
    }

    let elapsed = start.elapsed().as_secs_f64();
    if elapsed < 0.1 {
        return 0.0;
    }
    (total_bytes as f64 * 8.0) / (elapsed * 1_000_000.0)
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
            (url.to_owned(), "Eigener Server".into(), format!("{url}/download"), format!("{url}/upload"), url.to_owned())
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

fn select_server() -> Result<(String, String, String, String, String), String> {
    // GeoIP
    let mut geo_body = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(
            ureq::get("http://ip-api.com/json")
                .call()
                .map_err(|e| format!("GeoIP-Abfrage fehlgeschlagen: {e}"))?
                .into_body()
                .into_reader(),
            64_000,
        ),
        &mut geo_body,
    )
    .map_err(|e| format!("GeoIP lesen: {e}"))?;
    let geo: GeoIpResponse =
        serde_json::from_slice(&geo_body).map_err(|e| format!("GeoIP ungueltig: {e}"))?;

    // Serverliste
    let mut list_body = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(
            ureq::get("https://librespeed.org/backend-servers/servers.php")
                .call()
                .map_err(|e| format!("Serverliste nicht abrufbar: {e}"))?
                .into_body()
                .into_reader(),
            2_000_000,
        ),
        &mut list_body,
    )
    .map_err(|e| format!("Serverliste lesen: {e}"))?;
    let servers: Vec<LibreSpeedServer> =
        serde_json::from_slice(&list_body).map_err(|e| format!("Serverliste ungueltig: {e}"))?;

    if servers.is_empty() {
        return Err("Keine LibreSpeed-Server gefunden".into());
    }

    // Kandidaten: nach Distanz wenn Koordinaten vorhanden, sonst alle
    let mut with_coords: Vec<(f64, &LibreSpeedServer)> = servers
        .iter()
        .filter_map(|s| {
            let slat: f64 = s.lat.parse().ok()?;
            let slon: f64 = s.lon.parse().ok()?;
            Some((haversine(geo.lat, geo.lon, slat, slon), s))
        })
        .collect();
    with_coords.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());

    let candidates: Vec<&LibreSpeedServer> = if with_coords.is_empty() {
        servers.iter().take(10).collect()
    } else {
        with_coords.iter().take(5).map(|(_, s)| *s).collect()
    };

    // Latenz-Vortest
    let mut best: Option<(f64, &LibreSpeedServer)> = None;
    for server in &candidates {
        let ping_url = if server.pingURL.is_empty() {
            format!("{}/empty.php", server.server)
        } else {
            format!("{}/{}", server.server, server.pingURL)
        };
        let (lat, _) = measure_latency(&ping_url);
        if lat > 0.0 {
            if best.is_none() || lat < best.unwrap().0 {
                best = Some((lat, server));
            }
        }
    }

    let server = best
        .map(|(_, s)| s)
        .or_else(|| candidates.first().copied())
        .ok_or("Kein erreichbarer Server gefunden")?;

    let dl_url = if server.dlURL.is_empty() {
        format!("{}/download", server.server)
    } else {
        format!("{}/{}", server.server, server.dlURL)
    };
    let ul_url = if server.ulURL.is_empty() {
        format!("{}/upload", server.server)
    } else {
        format!("{}/{}", server.server, server.ulURL)
    };
    let ping_url = if server.pingURL.is_empty() {
        format!("{}/empty.php", server.server)
    } else {
        format!("{}/{}", server.server, server.pingURL)
    };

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
    fn haversine_wien_frankfurt() {
        let d = haversine(48.2082, 16.3738, 50.1109, 8.6821);
        assert!((d - 598.0).abs() < 20.0);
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
