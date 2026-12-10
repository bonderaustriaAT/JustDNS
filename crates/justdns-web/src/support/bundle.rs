// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Support bundle: one ZIP with everything of the chosen time window, in a
//! cluster with every node in its own folder.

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
use crate::ha::Peer;

/// Layout version of the bundle. 2: one folder per node under `nodes/`.
pub const BUNDLE_FORMAT: u32 = 2;
/// Layout version of the part a peer sends. 2: file log and updater log.
pub const PEER_PART_FORMAT: u32 = 2;
pub const ALLOWED_HOURS: [u64; 4] = [1, 6, 12, 24];
/// Largest system log part read from disk; older lines are skipped.
const MAX_LOG_BYTES: u64 = 24 * 1024 * 1024;
/// Largest system log part a peer sends (sealed response, held in memory).
const MAX_PEER_LOG_BYTES: u64 = 6 * 1024 * 1024;
/// Largest updater log part.
const MAX_UPDATER_BYTES: usize = 2 * 1024 * 1024;
/// Journal events per area a peer sends.
const PEER_EVENTS_PER_AREA: usize = 200;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub hours: u64,
    pub anonymize: bool,
}

pub struct Bundle {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

/// Cluster role of a node, in bundle order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Primary,
    Follower,
    /// No primary designated, or a single node.
    Member,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Primary => "primary",
            Role::Follower => "follower",
            Role::Member => "member",
        }
    }

    fn of(primary: &str, node_id: &str) -> Self {
        if primary.is_empty() {
            Role::Member
        } else if primary == node_id {
            Role::Primary
        } else {
            Role::Follower
        }
    }
}

/// One node of the bundle.
struct Node {
    node_id: String,
    url: Option<String>,
    role: Role,
    local: bool,
    /// Peer part (peers only), `Err` when not reachable.
    part: Result<Value, String>,
    took_ms: u64,
    /// Last known version (peers: from the sync, replaced by the part).
    version: Option<String>,
}

impl Node {
    fn name(&self) -> Option<String> {
        self.part
            .as_ref()
            .ok()
            .and_then(|p| p.pointer("/summary/nodeName"))
            .and_then(Value::as_str)
            .map(str::to_string)
    }

    fn version(&self) -> Option<String> {
        self.part
            .as_ref()
            .ok()
            .and_then(|p| p.pointer("/summary/version"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| self.version.clone())
    }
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
    let path = format!("api/ha/peer-support?hours={}", options.hours);
    build_with(state, options, |peer| {
        state.ha.get_sealed_json(&peer.url, &path)
    })
}

/// [`build`] with the peer request passed in (tests).
pub(crate) fn build_with<F>(state: &AppState, options: Options, fetch: F) -> Result<Bundle, String>
where
    F: Fn(&Peer) -> Result<Value, String> + Sync,
{
    let now = journal::now_ms();
    let since = now.saturating_sub(options.hours * 3600 * 1000);
    let settings = state.config.get();
    let primary = settings.cluster.primary_node_id.trim().to_owned();
    let local_id = state.ha.node_id();

    // Peers first: their host, device and user names feed the anonymizer.
    let mut nodes = vec![Node {
        role: Role::of(&primary, &local_id),
        node_id: local_id.clone(),
        url: state.ha.status().self_url,
        local: true,
        part: Ok(Value::Null),
        took_ms: 0,
        version: Some(state.status.version().to_string()),
    }];
    nodes.extend(fetch_peers(state, &primary, &fetch));
    let mut peer_names = PeerNames::default();
    for node in &mut nodes {
        if let Ok(part) = &mut node.part {
            peer_names.take_from(part);
        }
    }
    nodes.sort_by(|a, b| (a.role, !a.local, &a.node_id).cmp(&(b.role, !b.local, &b.node_id)));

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

    // Written one by one, each part dropped right after.
    let mut listed = Vec::new();
    for (i, mut node) in nodes.into_iter().enumerate() {
        let folder = node_folder(i, &node);
        let mut info = node_info(&node, &folder, i, &settings, options.anonymize);
        redactor.json(&mut info);
        w.json(&format!("{folder}/node.json"), &info)?;
        if node.local {
            write_local(&mut w, &folder, state, &settings, now, since, &redactor)?;
        } else if let Ok(part) = &mut node.part {
            redactor.json(part);
            write_peer(&mut w, &folder, part)?;
        }
        listed.push(info);
    }

    w.add("README.txt", README.as_bytes())?;

    let manifest = json!({
        "kind": "justdns-support-bundle",
        "bundleFormat": BUNDLE_FORMAT,
        "generatedMs": now,
        "sinceMs": since,
        "hours": options.hours,
        "version": state.status.version(),
        "nodeId": local_id,
        "anonymized": options.anonymize,
        "redactions": redactor.redactions(),
        "fileLog": super::log_dir().is_some(),
        "nodes": listed,
        "files": w.files,
    });
    w.json("manifest.json", &manifest)?;

    let bytes = w.zip.finish().map_err(|e| e.to_string())?.into_inner();
    let stamp = chrono::DateTime::from_timestamp_millis(now as i64)
        .map(|t| t.format("%Y%m%d-%H%M").to_string())
        .unwrap_or_default();
    Ok(Bundle {
        file_name: format!(
            "justdns-support-{}-{stamp}-{}h.zip",
            short_id(&local_id),
            options.hours
        ),
        bytes,
    })
}

const README: &str = "JustDNS support bundle\n\
\n\
Contents:\n\
  manifest.json            time window, version, list of the nodes\n\
  nodes/<n>-<role>-<id>/   one folder per node (primary first)\n\
    node.json              node id, name, role, version, reachable\n\
    summary.json           current problems, listeners, background loops\n\
    journal/*.jsonl        events per feature area\n\
    logs/system.log        system log of the time window\n\
    updater/updater.log    log of the updater sidecar\n\
    state/updater.json     state of the updater sidecar\n\
    ui-errors.json         errors reported by the browser UI\n\
  only the node that built the bundle:\n\
    reports/               startup reports, crash reports\n\
    state/*.json           state of the other features (secrets removed)\n\
    audit.jsonl            audit log of the time window\n\
\n\
A node that could not be reached has only node.json, with the reason.\n\
Passwords, tokens, keys and the configured webhook address are removed.\n\
With anonymize on, device addresses, MAC addresses, device names, user names\n\
and host names are replaced by placeholders, node addresses by node-<n>.\n";

fn short_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(8)
        .collect()
}

/// `nodes/1-primary-ab12cd34`; position keeps the bundle order.
fn node_folder(i: usize, node: &Node) -> String {
    let short = short_id(&node.node_id);
    let short = if short.is_empty() {
        "unknown".to_string()
    } else {
        short
    };
    format!("nodes/{}-{}-{short}", i + 1, node.role.as_str())
}

/// Manifest of one node (also listed in the top manifest).
fn node_info(
    node: &Node,
    folder: &str,
    i: usize,
    settings: &justdns_config::Settings,
    anonymize: bool,
) -> Value {
    let name = if node.local {
        Some(settings.instance_name.clone())
    } else {
        node.name()
    };
    let address = if anonymize {
        Some(format!("node-{}", i + 1))
    } else {
        node.url.clone()
    };
    let (reachable, error) = match &node.part {
        Ok(_) => (true, None),
        Err(e) => (false, Some(e.clone())),
    };
    json!({
        "folder": folder,
        "nodeId": node.node_id,
        "name": name,
        "address": address,
        "role": node.role.as_str(),
        "local": node.local,
        "version": node.version(),
        "reachable": reachable,
        "error": error,
        "tookMs": (!node.local).then_some(node.took_ms),
        "partFormat": node.part.as_ref().ok().and_then(|p| p.get("partFormat")).cloned(),
    })
}

/// All peers at once; a peer without the endpoint or not reachable is kept
/// with the reason.
fn fetch_peers<F>(state: &AppState, primary: &str, fetch: &F) -> Vec<Node>
where
    F: Fn(&Peer) -> Result<Value, String> + Sync,
{
    let peers = state.ha.peers();
    std::thread::scope(|scope| {
        let handles: Vec<_> = peers
            .iter()
            .map(|peer| {
                scope.spawn(move || {
                    let started = std::time::Instant::now();
                    let part = fetch(peer).map_err(|error| {
                        format!("not reachable or older version without support part: {error}")
                    });
                    (part, started.elapsed().as_millis() as u64)
                })
            })
            .collect();
        peers
            .iter()
            .zip(handles)
            .map(|(peer, handle)| {
                let (part, took_ms) = handle
                    .join()
                    .unwrap_or_else(|_| (Err("request failed".into()), 0));
                let node_id = peer.peer_node_id.clone().unwrap_or_default();
                Node {
                    role: Role::of(primary, &node_id),
                    node_id,
                    url: Some(peer.url.clone()),
                    local: false,
                    part,
                    took_ms,
                    version: peer.peer_version.clone(),
                }
            })
            .collect()
    })
}

/// Files of the node that builds the bundle.
fn write_local(
    w: &mut Writer,
    dir: &str,
    state: &AppState,
    settings: &justdns_config::Settings,
    now: u64,
    since: u64,
    redactor: &Redactor,
) -> Result<(), String> {
    let mut summary = summary(state, since);
    redactor.json(&mut summary);
    w.json(&format!("{dir}/summary.json"), &summary)?;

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
        w.add(
            &format!("{dir}/journal/{}.jsonl", area.as_str()),
            body.as_bytes(),
        )?;
    }

    let mut entry = w.begin(&format!("{dir}/logs/system.log"))?;
    system_log(state, since, MAX_LOG_BYTES, &mut |text| {
        w.write(&mut entry, &redactor.text(text))
    })?;
    w.end(entry);

    if let Some(log_dir) = super::log_dir() {
        add_reports(w, dir, log_dir, now, redactor)?;
    }

    // State of the features.
    let mut value = {
        let mut s = settings.clone();
        crate::redact_settings_secrets(&mut s);
        serde_json::to_value(&s).unwrap_or(Value::Null)
    };
    redactor.json(&mut value);
    w.json(&format!("{dir}/state/settings.json"), &value)?;

    let mut ha = crate::ha_tools::diag_part(state);
    if let Some(map) = ha.as_object_mut() {
        map.remove("logs");
    }
    redactor.json(&mut ha);
    w.json(&format!("{dir}/state/ha.json"), &ha)?;

    let mut home = serde_json::to_value(crate::home::view(state)).unwrap_or(Value::Null);
    redactor.json(&mut home);
    w.json(&format!("{dir}/state/home.json"), &home)?;

    let mut lists = serde_json::to_value(state.lists.view()).unwrap_or(Value::Null);
    redactor.json(&mut lists);
    w.json(&format!("{dir}/state/lists.json"), &lists)?;

    let mut certs = match crate::cert_list(state) {
        Ok(list) => serde_json::to_value(list).unwrap_or(Value::Null),
        Err((_, error)) => json!({ "unavailable": error }),
    };
    redactor.json(&mut certs);
    w.json(&format!("{dir}/state/certs.json"), &certs)?;

    let mut backup =
        serde_json::to_value(crate::BackupSyncView::from(settings.backup_sync.clone()))
            .unwrap_or(Value::Null);
    redactor.json(&mut backup);
    w.json(&format!("{dir}/state/backup.json"), &backup)?;

    let mut devices = json!(state.clients.view());
    redactor.json(&mut devices);
    w.json(&format!("{dir}/state/devices.json"), &devices)?;

    let mut update = json!({
        "view": crate::update_view(&state.update),
        "files": update_files(),
        // Datenformat-Marker: welche Version diese Daten schrieb und welche
        // vorher lief. Bei einem Fehler nach einem Sprung die erste Frage.
        "format": format_marker(),
    });
    redactor.json(&mut update);
    w.json(&format!("{dir}/state/updater.json"), &update)?;

    let audit = audit_lines(state, since, redactor);
    w.add(&format!("{dir}/audit.jsonl"), audit.as_bytes())?;

    let updater_log = updater_log(since, redactor);
    if !updater_log.is_empty() {
        w.add(
            &format!("{dir}/updater/updater.log"),
            updater_log.as_bytes(),
        )?;
    }

    let mut ui_errors = json!(super::client_errors::recent(since));
    redactor.json(&mut ui_errors);
    w.json(&format!("{dir}/ui-errors.json"), &ui_errors)
}

/// Files of a peer, from its part (already redacted).
fn write_peer(w: &mut Writer, dir: &str, part: &Value) -> Result<(), String> {
    if let Some(summary) = part.get("summary") {
        w.json(&format!("{dir}/summary.json"), summary)?;
    }
    if let Some(areas) = part.get("journal").and_then(Value::as_object) {
        for (area, events) in areas {
            let Some(events) = events.as_array().filter(|e| !e.is_empty()) else {
                continue;
            };
            // Area names come from the peer: plain names only.
            if !area.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                continue;
            }
            let mut body = String::new();
            for event in events {
                body.push_str(&event.to_string());
                body.push('\n');
            }
            w.add(&format!("{dir}/journal/{area}.jsonl"), body.as_bytes())?;
        }
    }
    // Part 1 (older peers): ring lines only.
    let log = match part.get("systemLog").and_then(Value::as_str) {
        Some(text) => text.to_string(),
        None => {
            let mut text = String::from("# older node version, in-memory ring only\n");
            for line in part
                .get("log")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                text.push_str(line);
                text.push('\n');
            }
            text
        }
    };
    w.add(&format!("{dir}/logs/system.log"), log.as_bytes())?;
    if let Some(text) = part
        .get("updaterLog")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
    {
        w.add(&format!("{dir}/updater/updater.log"), text.as_bytes())?;
    }
    if let Some(errors) = part.get("uiErrors") {
        w.json(&format!("{dir}/ui-errors.json"), errors)?;
    }
    if let Some(update) = part.get("updater") {
        w.json(&format!("{dir}/state/updater.json"), update)?;
    }
    Ok(())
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
        let Some(aliases) = part.as_object_mut().and_then(|d| d.remove("aliases")) else {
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
    let settings = state.config.get();
    let redactor = Redactor::secrets_only().with_literals(secret_values(state, &settings));
    let mut journal_events = serde_json::Map::new();
    for area in Area::ALL {
        let mut events = journal::global().snapshot(Some(area), since, PEER_EVENTS_PER_AREA);
        if events.is_empty() {
            continue;
        }
        events.reverse();
        journal_events.insert(area.as_str().into(), json!(events));
    }
    let mut log = String::new();
    let _ = system_log(state, since, MAX_PEER_LOG_BYTES, &mut |text| {
        log.push_str(&redactor.text(text));
        Ok(())
    });
    let hosts: Vec<String> = [
        super::system::hostname(),
        Some(settings.instance_name.clone()).filter(|n| n != "JustDNS"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut value = json!({
        "partFormat": PEER_PART_FORMAT,
        "summary": summary(state, since),
        "journal": journal_events,
        "uiErrors": super::client_errors::recent(since),
        "updater": {
            "view": crate::update_view(&state.update),
            "files": update_files(),
            // Auch vom Follower: gerade der Node, der von weit unten kam, ist der,
            // den man nach seiner Herkunft fragt.
            "format": format_marker(),
        },
        "aliases": {
            "hosts": hosts,
            "devices": state.clients.view().into_iter().map(|d| d.name).collect::<Vec<_>>(),
            "users": state.users.list().into_iter().map(|u| u.username).collect::<Vec<_>>(),
        },
    });
    redactor.json(&mut value);
    // Logs already redacted per record.
    if let Some(map) = value.as_object_mut() {
        map.insert("systemLog".into(), Value::String(log));
        map.insert(
            "updaterLog".into(),
            Value::String(updater_log(since, &redactor)),
        );
    }
    value
}

/// Current secret values: replaced as text wherever they show up.
fn secret_values(state: &AppState, settings: &justdns_config::Settings) -> Vec<String> {
    let mut out = vec![
        settings.metrics_token.clone(),
        settings.backup_sync.password.clone(),
        settings.backup_sync.backup_password.clone(),
    ];
    // Every notification method carries its own secret: the webhook URL (which
    // for Telegram is the bot token) and the mail password.
    let webhooks = settings
        .notifications
        .methods
        .iter()
        .map(|method| method.webhook.url.clone())
        .chain(std::iter::once(settings.notifications.webhook_url.clone()));
    for webhook in webhooks {
        let webhook = webhook.trim();
        if webhook.is_empty() {
            continue;
        }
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
    for method in &settings.notifications.methods {
        if !method.mail.password.is_empty() {
            out.push(method.mail.password.clone());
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
        &settings.portal.server_ipv4,
        &settings.portal.server_ipv6,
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

/// File log records of the window, passed to `emit` unredacted; ring buffer
/// when the file log is off. At most `max_bytes` are read from disk.
fn system_log(
    state: &AppState,
    since: u64,
    max_bytes: u64,
    emit: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    let Some(dir) = super::log_dir() else {
        let mut lines = state.logs.snapshot(None, usize::MAX);
        lines.reverse();
        emit("# file log is off (JUSTDNS_SYSLOG), in-memory ring only\n")?;
        for l in lines {
            emit(&format!(
                "{} {:>5} {}: {} {}\n",
                l.time, l.level, l.target, l.message, l.fields
            ))?;
        }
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
    let mut budget = max_bytes;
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
        emit(&format!(
            "# older lines cut, part limited to {} MB\n",
            max_bytes / 1024 / 1024
        ))?;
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
                emit(&done)?;
            }
        }
        if let Some(done) = record.finish() {
            emit(&done)?;
        }
    }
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

fn add_reports(
    w: &mut Writer,
    prefix: &str,
    dir: &Path,
    now: u64,
    redactor: &Redactor,
) -> Result<(), String> {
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
            w.json(&format!("{prefix}/reports/{}", file.name), &value)?;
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
                &format!("{prefix}/reports/{}", file.name),
                redactor.text(&text).as_bytes(),
            )?;
        }
    }
    if let Ok(marker) = fs::read_to_string(dir.join(super::RUN_MARKER)) {
        w.add(&format!("{prefix}/reports/running.json"), marker.as_bytes())?;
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

/// Der Datenformat-Marker vom Datenträger, roh: welche Version diese Daten
/// schrieb und welche vorher lief. `null` heißt "nicht vorhanden" (Installation
/// von vor dem Marker); ein Lese- oder Formatfehler wird benannt, statt wie ein
/// fehlender Marker auszusehen — bei einem Fehlschlag nach einem Sprung ist
/// genau das die Information, die zählt.
fn format_marker() -> serde_json::Value {
    // Name und Ort wie in `justdns::upgrade` (eigenes Binary, keine gemeinsame
    // Konstante möglich); `tests/format_marker_name.rs` hält beide zusammen.
    let path = super::data_dir().join(".justdns-format");
    match fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(value) => value,
            Err(error) => json!({ "unreadable": error.to_string() }),
        },
        // Mit Pfad, nicht nur "nichts da": der Marker liegt neben den Daten, und
        // bei abweichend gesetztem Konfigurationspfad kann das ein anderer Ort
        // sein als der hier gelesene. Dann ist der Pfad die halbe Antwort.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            json!({ "missing": path.display().to_string() })
        }
        Err(error) => json!({ "unavailable": error.to_string() }),
    }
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
    fn peer_names_are_taken_out_of_the_part() {
        let mut part = json!({
            "aliases": { "hosts": ["nas-2"], "devices": ["Kinder-PC"], "users": ["anna"] },
            "systemLog": ""
        });
        let mut names = PeerNames::default();
        names.take_from(&mut part);
        assert_eq!(names.hosts, vec!["nas-2"]);
        assert_eq!(names.devices, vec!["Kinder-PC"]);
        assert_eq!(names.users, vec!["anna"]);
        assert!(part.get("aliases").is_none());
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
