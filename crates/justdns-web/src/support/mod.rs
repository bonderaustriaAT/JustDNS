// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Support data: log folder, crash reports, run marker, support bundle.

pub(crate) mod api;
pub mod bundle;
pub(crate) mod client_errors;
pub mod redact;
pub(crate) mod reproduce;
pub mod system;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use justdns_journal::{self as journal, Area};

use crate::syslog::LogBuffer;

/// Name of the marker present while the process runs.
pub const RUN_MARKER: &str = ".running";
/// Crash reports are written at most this often.
const CRASH_MIN_GAP_MS: u64 = 60_000;
/// How often the log folder is pruned.
const PRUNE_INTERVAL: Duration = Duration::from_secs(10 * 60);
/// Ring lines copied into a crash report.
const CRASH_LOG_LINES: usize = 200;

struct Paths {
    log_dir: Option<PathBuf>,
    data_dir: PathBuf,
    logs: Option<LogBuffer>,
    retention: Duration,
}

static PATHS: OnceLock<Paths> = OnceLock::new();

/// Versionsdatei im Image, siehe Dockerfile.
pub const VERSION_FILE: &str = "/usr/share/justdns/version";

/// Laufende Version: Datei im Image vor `APP_VERSION` (kann als feste
/// Container-Variable veralten), sonst Crate-Version.
pub fn app_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        resolve_version(
            fs::read_to_string(VERSION_FILE).ok().as_deref(),
            std::env::var("APP_VERSION").ok().as_deref(),
        )
    })
}

fn clean_version(raw: Option<&str>) -> Option<String> {
    let value = raw?.trim();
    let ok = !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+' | b'_'));
    ok.then(|| value.to_owned())
}

fn resolve_version(file: Option<&str>, env: Option<&str>) -> String {
    clean_version(file)
        .or_else(|| clean_version(env))
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}
static LAST_CRASH_MS: AtomicU64 = AtomicU64::new(0);

/// Sets the folders once at startup. `log_dir` is `None` when the file log is off.
pub fn configure(
    log_dir: Option<PathBuf>,
    data_dir: PathBuf,
    logs: LogBuffer,
    retention: Duration,
) {
    if let Some(dir) = &log_dir {
        let _ = fs::create_dir_all(dir);
    }
    let _ = PATHS.set(Paths {
        log_dir,
        data_dir,
        logs: Some(logs),
        retention,
    });
}

pub fn log_dir() -> Option<&'static Path> {
    PATHS.get().and_then(|p| p.log_dir.as_deref())
}

pub fn data_dir() -> PathBuf {
    PATHS.get().map(|p| p.data_dir.clone()).unwrap_or_else(|| {
        PathBuf::from(std::env::var("JUSTDNS_DATA_DIR").unwrap_or_else(|_| ".".into()))
    })
}

pub fn retention() -> Duration {
    PATHS
        .get()
        .map(|p| p.retention)
        .unwrap_or(Duration::from_secs(24 * 3600))
}

fn stamp(now: SystemTime) -> String {
    chrono::DateTime::<chrono::Utc>::from(now)
        .format("%Y%m%dT%H%M%SZ")
        .to_string()
}

/// Checks the marker of the previous run, then writes a fresh one.
/// Returns the start time of an unclean previous run.
pub fn mark_running(version: &str) -> Option<String> {
    let dir = log_dir()?;
    let path = dir.join(RUN_MARKER);
    let previous = fs::read_to_string(&path).ok();
    let body = serde_json::json!({
        "startedMs": journal::now_ms(),
        "pid": std::process::id(),
        "version": version,
    });
    let _ = fs::write(&path, body.to_string());
    let previous = previous?;
    let detail = serde_json::from_str::<serde_json::Value>(&previous)
        .ok()
        .map(|v| {
            let started = v["startedMs"].as_u64().unwrap_or(0);
            let at = chrono::DateTime::from_timestamp_millis(started as i64)
                .map(|t| t.to_rfc3339())
                .unwrap_or_default();
            format!(
                "previous run (version {}, started {at}) ended without a clean stop",
                v["version"].as_str().unwrap_or("?")
            )
        })
        .unwrap_or_else(|| "previous run ended without a clean stop".into());
    journal::fail(Area::System, "unclean-stop")
        .detail(format!(
            "{detail}; typical causes: out of memory (OOM kill), host reboot, docker kill"
        ))
        .record();
    Some(detail)
}

/// Clean stop: removes the marker and flushes the journal.
pub fn mark_stopped() {
    journal::info(Area::System, "stop")
        .detail("clean stop")
        .record();
    journal::global().flush();
    if let Some(dir) = log_dir() {
        let _ = fs::remove_file(dir.join(RUN_MARKER));
    }
}

/// Exit with an error: recorded, marker removed (cause is known, see log).
pub fn mark_failed_exit() {
    journal::fail(Area::System, "exit-error")
        .detail("stopped because of an error, see the system log just before")
        .record();
    journal::global().flush();
    if let Some(dir) = log_dir() {
        let _ = fs::remove_file(dir.join(RUN_MARKER));
    }
}

/// Called from the panic hook. Rate limited, never panics.
pub fn write_crash(thread: &str, location: &str, message: &str) {
    let now = journal::now_ms();
    let last = LAST_CRASH_MS.load(Ordering::Relaxed);
    if now.saturating_sub(last) < CRASH_MIN_GAP_MS {
        return;
    }
    LAST_CRASH_MS.store(now, Ordering::Relaxed);
    journal::fail(Area::System, "panic")
        .detail(format!("{thread} at {location}: {message}"))
        .record();
    let Some(paths) = PATHS.get() else { return };
    let Some(dir) = &paths.log_dir else { return };
    let backtrace = std::backtrace::Backtrace::force_capture();
    let mut text = format!(
        "JustDNS crash report\ntime: {}\nversion: {}\nthread: {thread}\nlocation: {location}\nmessage: {message}\n\nbacktrace:\n{backtrace}\n\nlast log lines (newest first):\n",
        chrono::Utc::now().to_rfc3339(),
        app_version(),
    );
    if let Some(logs) = &paths.logs {
        for line in logs.try_snapshot(CRASH_LOG_LINES) {
            text.push_str(&format!(
                "{} {} {} {} {}\n",
                line.time, line.level, line.target, line.message, line.fields
            ));
        }
    }
    let text = redact::Redactor::secrets_only().text(&text);
    let _ = fs::write(
        dir.join(format!("crash-{}.txt", stamp(SystemTime::now()))),
        text,
    );
}

/// Prunes the log folder now, then every few minutes.
pub fn spawn_pruner() {
    let Some(dir) = log_dir() else { return };
    let rules = journal::prune::Rules {
        max_age: retention(),
        ..journal::prune::Rules::default()
    };
    prune_once(dir, &rules);
    crate::liveness::spawn_supervised("diag-log-prune", None, move || {
        let rules = rules.clone();
        move || {
            std::thread::sleep(PRUNE_INTERVAL);
            prune_once(dir, &rules);
        }
    });
}

fn prune_once(dir: &Path, rules: &journal::prune::Rules) {
    let report = journal::prune::prune(dir, rules, SystemTime::now());
    if report.removed > 0 {
        tracing::debug!(
            removed = report.removed,
            freed = report.freed,
            "log folder pruned"
        );
    }
}

/// Writes `startup-<time>.json` and records changes against the previous one.
/// `extra`: listen addresses, listener results, disk space from the binary.
pub fn write_startup_report(version: &str, extra: serde_json::Value) {
    let report = serde_json::json!({
        "generatedMs": journal::now_ms(),
        "version": version,
        "system": system::info(),
        "liveness": crate::liveness::global().report().errors.iter()
            .map(|(n, e)| serde_json::json!({"component": n, "error": e}))
            .collect::<Vec<_>>(),
        "startup": extra,
    });
    let Some(dir) = log_dir() else { return };
    let previous = journal::prune::list(dir)
        .into_iter()
        .filter(|f| f.kind == journal::prune::Kind::Startup)
        .max_by(|a, b| a.name.cmp(&b.name))
        .and_then(|f| fs::read_to_string(f.path).ok())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let path = dir.join(format!("startup-{}.json", stamp(SystemTime::now())));
    let mut stored = report.clone();
    redact::Redactor::secrets_only().json(&mut stored);
    if let Ok(body) = serde_json::to_vec_pretty(&stored) {
        let _ = fs::write(&path, body);
    }
    let entry = journal::info(Area::System, "startup-report");
    let Some(previous) = previous else {
        entry
            .detail(format!("version {version}, first startup report"))
            .record();
        return;
    };
    let changes = startup_changes(&previous, &stored);
    if changes.is_empty() {
        entry
            .detail(format!(
                "version {version}, nothing changed since the last start"
            ))
            .record();
    } else {
        entry
            .detail(format!(
                "changed since the last start: {}",
                changes.join("; ")
            ))
            .record();
    }
}

/// Human readable differences of the fields that explain most problems.
pub fn startup_changes(old: &serde_json::Value, new: &serde_json::Value) -> Vec<String> {
    const FIELDS: &[(&str, &str)] = &[
        ("/version", "version"),
        ("/system/user", "user"),
        ("/system/network/modeGuess", "network mode"),
        ("/system/network/ipv4", "IPv4 addresses"),
        ("/system/network/detectedLanIpv4", "LAN address"),
        ("/system/network/defaultGateway", "gateway"),
        ("/system/memory/cgroupLimit", "memory limit"),
        ("/system/env", "environment"),
        ("/startup/listen", "listen addresses"),
        ("/startup/listeners", "listeners up"),
    ];
    FIELDS
        .iter()
        .filter_map(|(pointer, label)| {
            let a = old.pointer(pointer).unwrap_or(&serde_json::Value::Null);
            let b = new.pointer(pointer).unwrap_or(&serde_json::Value::Null);
            (a != b).then(|| format!("{label}: {a} -> {b}"))
        })
        .collect()
}

static RESTART: OnceLock<tokio::sync::Notify> = OnceLock::new();
static RESTART_ASKED: AtomicBool = AtomicBool::new(false);

fn restart_gate() -> &'static tokio::sync::Notify {
    RESTART.get_or_init(tokio::sync::Notify::new)
}

pub fn request_restart() {
    RESTART_ASKED.store(true, Ordering::SeqCst);
    restart_gate().notify_waiters();
}

pub fn restart_requested() -> bool {
    RESTART_ASKED.load(Ordering::SeqCst)
}

pub async fn await_restart() {
    if restart_requested() {
        return;
    }
    let notified = restart_gate().notified();
    if restart_requested() {
        return;
    }
    notified.await;
}

#[cfg(test)]
mod tests {
    use super::resolve_version;

    #[test]
    fn version_file_beats_stale_env() {
        assert_eq!(resolve_version(Some("v0.56.0\n"), Some("v0.56.0-rc11")), "v0.56.0");
        assert_eq!(resolve_version(None, Some("v0.56.0-rc11")), "v0.56.0-rc11");
        assert_eq!(resolve_version(Some("  \n"), Some("v1.2.3")), "v1.2.3");
        assert_eq!(resolve_version(Some("v1;rm -rf"), None), env!("CARGO_PKG_VERSION"));
        assert_eq!(resolve_version(None, None), env!("CARGO_PKG_VERSION"));
    }
}
