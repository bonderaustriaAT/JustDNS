// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Support bundle: one ZIP with everything of the chosen time window.

use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::IpAddr;
use std::path::Path;

use justdns_journal::{self as journal, Area};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

use super::redact::Redactor;
use crate::AppState;

/// Layout version of the bundle.
pub const BUNDLE_FORMAT: u32 = 1;
pub const ALLOWED_HOURS: [u64; 4] = [1, 6, 12, 24];
/// Largest system log part read from disk; older lines are skipped.
const MAX_LOG_BYTES: u64 = 24 * 1024 * 1024;
/// Largest updater log part.
const MAX_UPDATER_BYTES: usize = 2 * 1024 * 1024;
/// Device excerpt: window and row cap.
pub const DEVICE_WINDOW_MS: u64 = 60 * 60 * 1000;
const DEVICE_ROWS: usize = 2000;
/// Ring lines and journal events per area a peer sends.
const PEER_LOG_LINES: usize = 1500;
const PEER_EVENTS_PER_AREA: usize = 200;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub hours: u64,
    pub anonymize: bool,
    /// Query excerpt (last hour) for this client address.
    pub device: Option<IpAddr>,
    /// Parts of the other cluster nodes.
    pub cluster: bool,
}

pub struct Bundle {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

struct Entry {
    path: String,
    bytes: usize,
}

struct Writer {
    zip: zip::ZipWriter<std::io::Cursor<Vec<u8>>>,
    files: Vec<Value>,
}

impl Writer {
    fn add(&mut self, path: &str, body: &[u8]) -> Result<(), String> {
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o644);
        self.zip
            .start_file(path, options)
            .map_err(|e| e.to_string())?;
        self.zip.write_all(body).map_err(|e| e.to_string())?;
        self.files
            .push(json!({ "path": path, "bytes": body.len() }));
        Ok(())
    }

    /// Opens an entry that is filled with [`Writer::write`].
    fn begin(&mut self, path: &str) -> Result<Entry, String> {
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o644);
        self.zip
            .start_file(path, options)
            .map_err(|e| e.to_string())?;
        Ok(Entry {
            path: path.to_string(),
            bytes: 0,
        })
    }

    fn write(&mut self, entry: &mut Entry, text: &str) -> Result<(), String> {
        self.zip
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string())?;
        entry.bytes += text.len();
        Ok(())
    }

    fn end(&mut self, entry: Entry) {
        self.files
            .push(json!({ "path": entry.path, "bytes": entry.bytes }));
    }

    fn json(&mut self, path: &str, value: &Value) -> Result<(), String> {
        let body = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
        self.add(path, &body)
    }
}

pub(crate) fn build(state: &AppState, options: Options) -> Result<Bundle, String> {
    let now = journal::now_ms();
    let since = now.saturating_sub(options.hours * 3600 * 1000);
    let settings = state.config.get();
    // Peers first: their host, device and user names feed the anonymizer.
    let mut peer_parts = if options.cluster {
        cluster(state, options.hours)
    } else {
        Vec::new()
    };
    let mut peer_names = PeerNames::default();
    for (_, part) in &mut peer_parts {
        peer_names.take_from(part);
    }
    let redactor = if options.anonymize {
        let devices = state.clients.view();
        let hosts = [
            super::system::hostname(),
            Some(settings.instance_name.clone()).filter(|n| n != "JustDNS"),
        ];
        Redactor::anonymizing(
            keep_addresses(state, &settings),
            devices
                .into_iter()
                .map(|d| d.name)
                .chain(peer_names.devices),
        )
        .with_aliases(
            state
                .users
                .list()
                .into_iter()
                .map(|u| u.username)
                .chain(peer_names.users),
            "user",
        )
        .with_aliases(hosts.into_iter().flatten().chain(peer_names.hosts), "host")
    } else {
        Redactor::secrets_only()
    }
    .with_literals(secret_values(state, &settings));
    let mut w = Writer {
        zip: zip::ZipWriter::new(std::io::Cursor::new(Vec::new())),
        files: Vec::new(),
    };

    // Summary first: the viewer reads it for the overview.
    let mut summary = summary(state, since);
    redactor.json(&mut summary);
    w.json("summary.json", &summary)?;

    for area in Area::ALL {
        let mut events = journal::global().snapshot(Some(area), since, journal::RING_PER_AREA);
        if events.is_empty() {
            continue;
        }
        events.reverse();
        let mut body = String::new();
        for event in events {
            let mut value = serde_json::to_value(&event).unwrap_or(Value::Null);
            redactor.json(&mut value);
            body.push_str(&value.to_string());
            body.push('\n');
        }
        w.add(&format!("journal/{}.jsonl", area.as_str()), body.as_bytes())?;
    }

    system_log(&mut w, state, since, &redactor)?;

    if let Some(dir) = super::log_dir() {
        add_reports(&mut w, dir, now, &redactor)?;
    }

    // State of the features.
    let mut value = {
        let mut s = settings.clone();
        crate::redact_settings_secrets(&mut s);
        serde_json::to_value(&s).unwrap_or(Value::Null)
    };
    redactor.json(&mut value);
    w.json("state/settings.json", &value)?;

    let mut ha = crate::ha_tools::diag_part(state);
    if let Some(map) = ha.as_object_mut() {
        map.remove("logs");
    }
    redactor.json(&mut ha);
    w.json("state/ha.json", &ha)?;

    let mut home = serde_json::to_value(crate::home::view(state)).unwrap_or(Value::Null);
    redactor.json(&mut home);
    w.json("state/home.json", &home)?;

    let mut lists = serde_json::to_value(state.lists.view()).unwrap_or(Value::Null);
    redactor.json(&mut lists);
    w.json("state/lists.json", &lists)?;

    let mut certs = match crate::cert_list(state) {
        Ok(list) => serde_json::to_value(list).unwrap_or(Value::Null),
        Err((_, error)) => json!({ "unavailable": error }),
    };
    redactor.json(&mut certs);
    w.json("state/certs.json", &certs)?;

    let mut backup =
        serde_json::to_value(crate::BackupSyncView::from(settings.backup_sync.clone()))
            .unwrap_or(Value::Null);
    redactor.json(&mut backup);
    w.json("state/backup.json", &backup)?;

    let mut devices = json!(state.clients.view());
    redactor.json(&mut devices);
    w.json("state/devices.json", &devices)?;

    let mut update = json!({
        "view": crate::update_view(&state.update),
        "files": update_files(),
    });
    redactor.json(&mut update);
    w.json("state/updater.json", &update)?;

    let audit = audit_lines(state, since, &redactor);
    w.add("audit.jsonl", audit.as_bytes())?;

    let updater_log = updater_log(since, &redactor);
    if !updater_log.is_empty() {
        w.add("updater/updater.log", updater_log.as_bytes())?;
    }

    let mut ui_errors = json!(super::client_errors::recent(since));
    redactor.json(&mut ui_errors);
    w.json("ui-errors.json", &ui_errors)?;

    if let Some(device) = options.device {
        let body = device_excerpt(state, device, now, options.anonymize, &redactor);
        w.add("queries/device.jsonl", body.as_bytes())?;
    }

    // Written one by one, each dropped right after.
    let mut cluster_parts = Vec::new();
    for (name, mut part) in peer_parts.drain(..) {
        redactor.json(&mut part);
        w.json(&format!("cluster/{name}.json"), &part)?;
        cluster_parts.push(name);
    }

    w.add("README.txt", README.as_bytes())?;

    let node_id = state.ha.node_id();
    let manifest = json!({
        "kind": "justdns-support-bundle",
        "bundleFormat": BUNDLE_FORMAT,
        "generatedMs": now,
        "sinceMs": since,
        "hours": options.hours,
        "version": state.status.version(),
        "nodeId": node_id,
        "nodeName": settings.instance_name,
        "anonymized": options.anonymize,
        "redactions": redactor.redactions(),
        "fileLog": super::log_dir().is_some(),
        "deviceExcerpt": options.device.is_some(),
        "cluster": cluster_parts,
        "files": w.files,
    });
    w.json("manifest.json", &manifest)?;

    let bytes = w.zip.finish().map_err(|e| e.to_string())?.into_inner();
    let short: String = node_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(8)
        .collect();
    let stamp = chrono::DateTime::from_timestamp_millis(now as i64)
        .map(|t| t.format("%Y%m%d-%H%M").to_string())
        .unwrap_or_default();
    Ok(Bundle {
        file_name: format!("justdns-support-{short}-{stamp}-{}h.zip", options.hours),
        bytes,
    })
}

const README: &str = "JustDNS support bundle\n\
\n\
Contents:\n\
  manifest.json      what is inside, time window, version\n\
  summary.json       current problems, listeners, background loops\n\
  journal/*.jsonl    events per feature area\n\
  logs/system.log    full system log of the time window\n\
  reports/           startup reports, crash reports\n\
  state/*.json       state of each feature (secrets removed)\n\
  audit.jsonl        audit log of the time window\n\
  updater/           log of the updater sidecar\n\
  ui-errors.json     errors reported by the browser UI\n\
  queries/           query excerpt of one device (last hour), when chosen\n\
  cluster/           parts of the other cluster nodes, when chosen\n\
\n\
Passwords, tokens, keys and the configured webhook address are removed.\n\
With anonymize on, device addresses, MAC addresses, device names, user names\n\
and host names are replaced by placeholders. Queried domains stay readable.\n";

/// Query rows of one client in the last hour, oldest first.
fn device_excerpt(
    state: &AppState,
    device: IpAddr,
    now: u64,
    anonymize: bool,
    redactor: &Redactor,
) -> String {
    let filter = justdns_store::QueryFilter {
        start_ms: Some(now.saturating_sub(DEVICE_WINDOW_MS) as i64),
        end_ms: Some(now as i64),
        clients: Some(vec![device.to_string()]),
        limit: DEVICE_ROWS,
        ..Default::default()
    };
    let mut out = String::new();
    match state.store.history(&filter) {
        Ok((mut rows, _)) => {
            rows.reverse();
            for mut row in rows {
                // Reverse lookups name other devices' addresses.
                if anonymize && is_reverse_name(&row.event.name) {
                    row.event.name = "(reverse lookup).arpa.".into();
                }
                let mut value = json!({ "origin": row.origin, "event": row.event });
                redactor.json(&mut value);
                out.push_str(&value.to_string());
                out.push('\n');
            }
        }
        Err(error) => {
            out.push_str(&json!({ "error": error.to_string() }).to_string());
            out.push('\n');
        }
    }
    out
}

fn is_reverse_name(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    name.ends_with(".in-addr.arpa") || name.ends_with(".ip6.arpa")
}

/// Names a peer reports for the asking node's anonymizer.
#[derive(Default)]
struct PeerNames {
    hosts: Vec<String>,
    devices: Vec<String>,
    users: Vec<String>,
}

impl PeerNames {
    /// Moves the `aliases` field out of a peer part.
    fn take_from(&mut self, part: &mut Value) {
        let Some(aliases) = part
            .get_mut("data")
            .and_then(|d| d.as_object_mut())
            .and_then(|d| d.remove("aliases"))
        else {
            return;
        };
        let list = |key: &str| -> Vec<String> {
            aliases
                .get(key)
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        self.hosts.extend(list("hosts"));
        self.devices.extend(list("devices"));
        self.users.extend(list("users"));
    }
}

/// This node's part for a peer's bundle (secrets removed here, the asking
/// node anonymizes with the names in `aliases`).
pub(crate) fn peer_part(state: &AppState, hours: u64) -> Value {
    let since = journal::now_ms().saturating_sub(hours * 3600 * 1000);
    let mut journal_events = serde_json::Map::new();
    for area in Area::ALL {
        let mut events = journal::global().snapshot(Some(area), since, PEER_EVENTS_PER_AREA);
        if events.is_empty() {
            continue;
        }
        events.reverse();
        journal_events.insert(area.as_str().into(), json!(events));
    }
    let mut lines = state.logs.snapshot(None, PEER_LOG_LINES);
    lines.reverse();
    let log: Vec<String> = lines
        .into_iter()
        .map(|l| {
            format!(
                "{} {:>5} {}: {} {}",
                l.time, l.level, l.target, l.message, l.fields
            )
        })
        .collect();
    let settings = state.config.get();
    let hosts: Vec<String> = [
        super::system::hostname(),
        Some(settings.instance_name.clone()).filter(|n| n != "JustDNS"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut value = json!({
        "summary": summary(state, since),
        "journal": journal_events,
        "log": log,
        "uiErrors": super::client_errors::recent(since),
        "aliases": {
            "hosts": hosts,
            "devices": state.clients.view().into_iter().map(|d| d.name).collect::<Vec<_>>(),
            "users": state.users.list().into_iter().map(|u| u.username).collect::<Vec<_>>(),
        },
    });
    Redactor::secrets_only()
        .with_literals(secret_values(state, &settings))
        .json(&mut value);
    value
}

/// Parts of all peers; a peer without the endpoint is noted as unavailable.
fn cluster(state: &AppState, hours: u64) -> Vec<(String, Value)> {
    state
        .ha
        .peers()
        .into_iter()
        .enumerate()
        .map(|(i, peer)| {
            let id = peer.peer_node_id.clone().unwrap_or_default();
            let short: String = id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .take(8)
                .collect();
            let name = if short.is_empty() {
                format!("peer-{}", i + 1)
            } else {
                short
            };
            let part = match state
                .ha
                .get_sealed_json(&peer.url, &format!("api/ha/peer-support?hours={hours}"))
            {
                Ok(data) => json!({ "nodeId": id, "url": peer.url, "ok": true, "data": data }),
                Err(error) => json!({
                    "nodeId": id,
                    "url": peer.url,
                    "ok": false,
                    "error": format!("unavailable (older version or not reachable): {error}"),
                }),
            };
            (name, part)
        })
        .collect()
}

/// Current secret values: replaced as text wherever they show up.
fn secret_values(state: &AppState, settings: &justdns_config::Settings) -> Vec<String> {
    let mut out = vec![
        settings.metrics_token.clone(),
        settings.backup_sync.password.clone(),
        settings.backup_sync.backup_password.clone(),
    ];
    let webhook = settings.notifications.webhook_url.trim();
    if !webhook.is_empty() {
        out.push(webhook.to_owned());
        // Path part alone (often logged without the host).
        if let Some(path) = webhook
            .split("://")
            .nth(1)
            .and_then(|rest| rest.split_once('/'))
            .map(|(_, path)| path)
        {
            out.push(path.to_owned());
        }
    }
    if let Some(key) = state.ha.effective_key() {
        out.push(key);
    }
    for (name, value) in std::env::vars() {
        let upper = name.to_ascii_uppercase();
        if upper.starts_with("JUSTDNS_")
            && ["KEY", "TOKEN", "PASS", "SECRET"]
                .iter()
                .any(|w| upper.contains(w))
            && !upper.ends_with("_PATH")
            && !upper.ends_with("_FILE")
        {
            out.push(value);
        }
    }
    out
}

/// Node, peer and server addresses that stay readable when anonymizing.
fn keep_addresses(state: &AppState, settings: &justdns_config::Settings) -> HashSet<IpAddr> {
    let mut keep = HashSet::new();
    for raw in [
        &settings.block_page.server_ipv4,
        &settings.block_page.server_ipv6,
    ] {
        if let Ok(ip) = raw.trim().parse() {
            keep.insert(ip);
        }
    }
    if let Some(ip) = crate::home::detect_lan_ipv4() {
        keep.insert(IpAddr::V4(ip));
    }
    for peer in state.ha.peers() {
        if let Some(ip) = host_ip(&peer.url) {
            keep.insert(ip);
        }
    }
    if let Some(url) = state.ha.status().self_url.as_deref().and_then(host_ip) {
        keep.insert(url);
    }
    keep
}

fn host_ip(url: &str) -> Option<IpAddr> {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split('/').next()?;
    let host = if let Some(v6) = host.strip_prefix('[') {
        v6.split(']').next()?
    } else {
        host.rsplit_once(':').map_or(host, |(h, _)| h)
    };
    host.parse().ok()
}

/// Overview for the viewer, with system facts.
pub(crate) fn summary(state: &AppState, since: u64) -> Value {
    let mut value = summary_without_system(state, since);
    if let Some(map) = value.as_object_mut() {
        map.insert("system".into(), super::system::info());
    }
    value
}

/// Overview for the UI card (polled, no file reads).
pub(crate) fn summary_without_system(state: &AppState, since: u64) -> Value {
    let (udp, tcp, dot, doh) = state.status.listeners();
    let feed = state.status.feed();
    let live = crate::liveness::global();
    let report = live.report();
    let settings = state.config.get();
    json!({
        "version": state.status.version(),
        "uptimeSecs": state.status.uptime_secs(),
        "nodeId": state.ha.node_id(),
        "nodeName": settings.instance_name,
        "logLevel": state.log_level.current(),
        "listeners": { "udp": udp, "tcp": tcp, "dot": dot, "doh": doh },
        "feeds": { "lastRefresh": feed.last_refresh, "lastError": feed.last_error },
        "liveness": {
            "failing": report.failing,
            "errors": report.errors.iter().map(|(n, e)| json!({ "component": n, "error": e })).collect::<Vec<_>>(),
            "loops": live.loops(),
        },
        "problems": journal::global().problems(since),
        "areas": journal::global().summary(since),
        "ha": {
            "enabled": state.ha.status().enabled,
            "peers": state.ha.peers().len(),
        },
    })
}

/// File log lines of the window, streamed into the ZIP; ring buffer when
/// the file log is off. At most [`MAX_LOG_BYTES`] are read from disk.
fn system_log(
    w: &mut Writer,
    state: &AppState,
    since: u64,
    redactor: &Redactor,
) -> Result<(), String> {
    let mut entry = w.begin("logs/system.log")?;
    let Some(dir) = super::log_dir() else {
        let mut lines = state.logs.snapshot(None, usize::MAX);
        lines.reverse();
        w.write(
            &mut entry,
            "# file log is off (JUSTDNS_SYSLOG), in-memory ring only\n",
        )?;
        for l in lines {
            let text = redactor.text(&format!(
                "{} {:>5} {}: {} {}\n",
                l.time, l.level, l.target, l.message, l.fields
            ));
            w.write(&mut entry, &text)?;
        }
        w.end(entry);
        return Ok(());
    };
    let since_secs = (since / 1000) as i64;
    let mut files: Vec<_> = journal::prune::list(dir)
        .into_iter()
        .filter(|f| f.kind == journal::prune::Kind::Log)
        .filter(|f| {
            f.modified
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64 >= since_secs)
                .unwrap_or(true)
        })
        .collect();
    files.sort_by(|a, b| a.modified.cmp(&b.modified).then(a.name.cmp(&b.name)));
    // Budget from the newest file backwards.
    let mut budget = MAX_LOG_BYTES;
    let mut first = files.len();
    let mut offset = 0;
    for (i, file) in files.iter().enumerate().rev() {
        first = i;
        if file.size >= budget {
            offset = file.size - budget;
            break;
        }
        budget -= file.size;
    }
    if offset > 0 || first > 0 {
        w.write(
            &mut entry,
            &format!(
                "# older lines cut, part limited to {} MB\n",
                MAX_LOG_BYTES / 1024 / 1024
            ),
        )?;
    }
    let mut record = Records::new(since_secs);
    for (i, file) in files.iter().enumerate().skip(first) {
        let Ok(mut handle) = fs::File::open(&file.path) else {
            continue;
        };
        let mut reader = if i == first && offset > 0 {
            if handle.seek(SeekFrom::Start(offset)).is_err() {
                continue;
            }
            let mut reader = BufReader::new(handle);
            let mut skip = Vec::new();
            let _ = reader.read_until(b'\n', &mut skip);
            reader
        } else {
            BufReader::new(handle)
        };
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match reader.read_until(b'\n', &mut raw) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = String::from_utf8_lossy(&raw);
            if let Some(done) = record.push(line.trim_end_matches(['\r', '\n'])) {
                w.write(&mut entry, &redactor.text(&done))?;
            }
        }
        if let Some(done) = record.finish() {
            w.write(&mut entry, &redactor.text(&done))?;
        }
    }
    w.end(entry);
    Ok(())
}

/// Groups a timestamp line with its continuation lines, so multi-line
/// secrets are redacted as one block. Keeps records at or after `since`.
struct Records {
    since: i64,
    keep: bool,
    current: String,
}

impl Records {
    fn new(since: i64) -> Self {
        Self {
            since,
            keep: false,
            current: String::new(),
        }
    }

    /// Returns the finished previous record when `line` starts a new one.
    fn push(&mut self, line: &str) -> Option<String> {
        let mut done = None;
        if let Some(at) = line_time(line) {
            done = self.finish();
            self.keep = at >= self.since;
        }
        if self.keep {
            self.current.push_str(line);
            self.current.push('\n');
        }
        done
    }

    fn finish(&mut self) -> Option<String> {
        (!self.current.is_empty()).then(|| std::mem::take(&mut self.current))
    }
}

/// Seconds of an RFC 3339 line prefix (`2026-12-05T14:03:11.123Z ...`).
pub fn line_time(line: &str) -> Option<i64> {
    let token = line.split_whitespace().next()?;
    if !token.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(token)
        .ok()
        .map(|t| t.timestamp())
}

fn add_reports(w: &mut Writer, dir: &Path, now: u64, redactor: &Redactor) -> Result<(), String> {
    let files = journal::prune::list(dir);
    let mut startups: Vec<_> = files
        .iter()
        .filter(|f| f.kind == journal::prune::Kind::Startup)
        .collect();
    startups.sort_by(|a, b| b.name.cmp(&a.name));
    for file in startups.into_iter().take(2) {
        if let Ok(text) = fs::read_to_string(&file.path) {
            let mut value: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));
            redactor.json(&mut value);
            w.json(&format!("reports/{}", file.name), &value)?;
        }
    }
    let day_ago = std::time::SystemTime::UNIX_EPOCH
        + std::time::Duration::from_millis(now.saturating_sub(86_400_000));
    for file in files
        .iter()
        .filter(|f| f.kind == journal::prune::Kind::Crash && f.modified >= day_ago)
    {
        if let Ok(text) = fs::read_to_string(&file.path) {
            w.add(
                &format!("reports/{}", file.name),
                redactor.text(&text).as_bytes(),
            )?;
        }
    }
    if let Ok(marker) = fs::read_to_string(dir.join(super::RUN_MARKER)) {
        w.add("reports/running.json", marker.as_bytes())?;
    }
    Ok(())
}

fn audit_lines(state: &AppState, since: u64, redactor: &Redactor) -> String {
    let mut out = String::new();
    let mut entries = state.audit.recent(usize::MAX);
    entries.reverse();
    for entry in entries {
        let at = chrono::DateTime::parse_from_rfc3339(&entry.time)
            .map(|t| t.timestamp_millis() as u64)
            .unwrap_or(0);
        if at < since {
            continue;
        }
        let mut value = serde_json::to_value(&entry).unwrap_or(Value::Null);
        redactor.json(&mut value);
        out.push_str(&value.to_string());
        out.push('\n');
    }
    out
}

fn update_dir() -> std::path::PathBuf {
    super::data_dir().join("update")
}

fn update_files() -> Value {
    let dir = update_dir();
    let mut map = serde_json::Map::new();
    for name in ["status.json", "updater.json", "request.json", "channel"] {
        if let Ok(text) = fs::read_to_string(dir.join(name)) {
            let value = serde_json::from_str(&text).unwrap_or(Value::String(text));
            map.insert(name.into(), value);
        }
    }
    Value::Object(map)
}

fn updater_log(since: u64, redactor: &Redactor) -> String {
    let dir = update_dir();
    let mut out = String::new();
    let mut records = Records::new((since / 1000) as i64);
    for name in ["updater.log.1", "updater.log"] {
        let Ok(mut file) = fs::File::open(dir.join(name)) else {
            continue;
        };
        let mut raw = Vec::new();
        if file.read_to_end(&mut raw).is_err() {
            continue;
        }
        for line in String::from_utf8_lossy(&raw).lines() {
            if let Some(done) = records.push(line) {
                out.push_str(&redactor.text(&done));
            }
        }
        if let Some(done) = records.finish() {
            out.push_str(&redactor.text(&done));
        }
    }
    if out.len() > MAX_UPDATER_BYTES {
        let mut cut = out.len() - MAX_UPDATER_BYTES;
        while !out.is_char_boundary(cut) {
            cut += 1;
        }
        out = out[cut..].to_string();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_line_times() {
        assert_eq!(
            line_time("2026-12-05T14:00:00.123456Z  INFO x"),
            Some(1_796_479_200)
        );
        assert_eq!(line_time("  continuation"), None);
        assert_eq!(line_time("not a time"), None);
    }

    #[test]
    fn records_group_continuation_lines() {
        let mut r = Records::new(0);
        assert_eq!(r.push("2026-12-05T14:00:00Z  WARN a"), None);
        assert_eq!(r.push("-----BEGIN PRIVATE KEY-----"), None);
        assert_eq!(r.push("MIIabc"), None);
        assert_eq!(r.push("-----END PRIVATE KEY-----"), None);
        let done = r.push("2026-12-05T14:00:01Z  INFO b").unwrap();
        let out = Redactor::secrets_only().text(&done);
        assert!(!out.contains("MIIabc"));
        assert_eq!(
            r.finish().as_deref(),
            Some("2026-12-05T14:00:01Z  INFO b\n")
        );
    }

    #[test]
    fn records_drop_lines_before_the_window() {
        let mut r = Records::new(1_796_479_200);
        assert_eq!(r.push("2026-12-05T13:00:00Z  INFO old"), None);
        assert_eq!(r.push("  continuation"), None);
        assert_eq!(r.push("2026-12-05T14:00:00Z  INFO new"), None);
        assert_eq!(
            r.finish().as_deref(),
            Some("2026-12-05T14:00:00Z  INFO new\n")
        );
    }

    #[test]
    fn reverse_names_are_detected() {
        assert!(is_reverse_name("23.1.168.192.in-addr.arpa."));
        assert!(is_reverse_name("b.a.ip6.arpa"));
        assert!(!is_reverse_name("example.com."));
    }

    #[test]
    fn peer_names_are_taken_out_of_the_part() {
        let mut part = json!({ "ok": true, "data": {
            "aliases": { "hosts": ["nas-2"], "devices": ["Kinder-PC"], "users": ["anna"] },
            "log": []
        }});
        let mut names = PeerNames::default();
        names.take_from(&mut part);
        assert_eq!(names.hosts, vec!["nas-2"]);
        assert_eq!(names.devices, vec!["Kinder-PC"]);
        assert_eq!(names.users, vec!["anna"]);
        assert!(part["data"].get("aliases").is_none());
    }

    #[test]
    fn host_ip_from_urls() {
        assert_eq!(
            host_ip("http://192.168.20.5:8080"),
            "192.168.20.5".parse().ok()
        );
        assert_eq!(host_ip("https://[fd00::5]:8443/x"), "fd00::5".parse().ok());
        assert_eq!(host_ip("http://dns.local:8080"), None);
    }
}
