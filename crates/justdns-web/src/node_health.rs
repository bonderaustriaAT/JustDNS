// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Zustand eines Nodes: Container-RAM, CPU, Festplatte unter /data, Laufzeit.
//! Werte nur aus der eigenen cgroup und dem eigenen Mount, nie vom Host.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};

use crate::{ACTIVE_CLIENT_WINDOW, AppState, ha, now_ms};

/// Werte über mehr als 1e18 Byte gelten als "kein Limit" (cgroup v1).
const NO_LIMIT: u64 = 1 << 60;
/// Mittelungsfenster für CPU und Anfragen.
const RATE_WINDOW: Duration = Duration::from_secs(300);
/// Mindestabstand zweier Messpunkte.
const MIN_SAMPLE_GAP: Duration = Duration::from_secs(5);
/// Größe von /data höchstens alle 5 min neu zählen.
const DATA_SIZE_TTL: Duration = Duration::from_secs(300);
/// Obergrenze beim Zählen von /data.
const DATA_SIZE_MAX_ENTRIES: usize = 20_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ram {
    /// Belegt ohne inaktiven Datei-Cache (wie `docker stats`).
    pub used: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak: Option<u64>,
    #[serde(default)]
    pub oom_kills: u64,
    /// RSS des JustDNS-Prozesses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<u64>,
    /// Sichtbarer RAM (MemTotal, im LXC per LXCFS der des LXC), Maßstab ohne Limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub total: u64,
    pub free: u64,
    /// Von JustDNS belegt (Inhalt von /data).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<u64>,
    /// `volume`, `bind`, `root` oder `layer` (Daten im Container-Image).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// Volume-Name oder Host-Pfad.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    pub path: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listeners {
    pub udp: bool,
    pub tcp: bool,
    pub dot: bool,
    pub doh: bool,
    #[serde(default)]
    pub ipv6: bool,
}

/// Zustand eines Nodes, reist mit dem HA-Snapshot. Alle Felder optional (Versionsmix).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeHealth {
    #[serde(default)]
    pub name: String,
    /// `docker`, `podman`, `lxc` oder `host`.
    #[serde(default)]
    pub runtime: String,
    /// Was den Prozess wieder hochbringt: `systemd`, der Container-Daemon, `none`.
    /// Leer bei Nodes, die das Feld noch nicht kennen.
    #[serde(default)]
    pub supervisor: String,
    /// Docker-Netz: `host`, `bridge` oder `own` (macvlan/ipvlan).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub net: String,
    /// DHCP ist an, kann im Bridge-Netz aber nicht vergeben.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dhcp_blocked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram: Option<Ram>,
    /// Anteil an den CPUs, die der Container nutzen darf, in Prozent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_pct: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<Disk>,
    #[serde(default)]
    pub listeners: Listeners,
    /// Upstream erreichbar; `None` = noch unbekannt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<bool>,
    /// Ausgefallene Teile laut Liveness.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failing: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qps: Option<f32>,
    #[serde(default)]
    pub active_clients: u64,
    #[serde(default)]
    pub cache_entries: u64,
    #[serde(default)]
    pub list_entries: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feeds_at: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub feeds_error: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub update_available: bool,
    #[serde(default)]
    pub channel: String,
}

impl NodeHealth {
    /// Texte eines Peers kürzen.
    pub(crate) fn clamped(mut self) -> Self {
        fn cut(text: &mut String, max: usize) {
            if let Some((at, _)) = text.char_indices().nth(max) {
                text.truncate(at);
            }
        }
        for text in [
            &mut self.name,
            &mut self.runtime,
            &mut self.supervisor,
            &mut self.net,
            &mut self.channel,
        ] {
            cut(text, 64);
        }
        for text in [&mut self.latest, &mut self.feeds_at].into_iter().flatten() {
            cut(text, 64);
        }
        if let Some(disk) = self.disk.as_mut() {
            cut(&mut disk.kind, 16);
            cut(&mut disk.source, 256);
            cut(&mut disk.path, 256);
        }
        self.failing.truncate(16);
        for text in &mut self.failing {
            cut(text, 64);
        }
        self
    }
}

/// Zustand dieses Nodes.
pub(crate) fn collect(state: &AppState) -> NodeHealth {
    let report = crate::liveness::global().report();
    let (udp, tcp, dot, doh) = state.status.listeners();
    let feed = state.status.feed();
    let check = state.update.snapshot();
    let total_queries = state.store.stats().total;
    let cgroup = Cgroup::own();
    let runtime = runtime_kind();
    let (cpu_pct, qps) = sample(
        cgroup.as_ref().and_then(Cgroup::cpu_usec),
        total_queries,
        cgroup.as_ref(),
    );
    let active_clients = state
        .store
        .recent(ACTIVE_CLIENT_WINDOW)
        .iter()
        .map(|event| event.client)
        .collect::<HashSet<_>>()
        .len() as u64;
    NodeHealth {
        name: state.config.get().instance_name,
        runtime: runtime.to_owned(),
        supervisor: supervisor_kind().to_owned(),
        net: net_mode().unwrap_or_default().to_owned(),
        dhcp_blocked: state.dhcp.config().enabled && dhcp_net_blocked(),
        ram: cgroup
            .as_ref()
            .and_then(|cg| cg.ram(runtime == "lxc"))
            .or_else(|| {
                process_rss().map(|rss| Ram {
                    used: rss,
                    process: Some(rss),
                    ..Ram::default()
                })
            })
            .map(|ram| Ram {
                visible: visible_ram(runtime),
                ..ram
            }),
        cpu_pct,
        disk: disk(state.update.data_dir()),
        listeners: Listeners { udp, tcp, dot, doh, ipv6: state.status.listen_ipv6() },
        upstream: report.upstream,
        failing: report.failing.iter().map(|s| (*s).to_owned()).collect(),
        qps,
        active_clients,
        cache_entries: state.cache.len(),
        list_entries: state.blocker.custom_len() as u64,
        feeds_at: feed.last_refresh,
        feeds_error: feed.last_error.is_some(),
        latest: check.latest,
        update_available: check.update_available,
        channel: check.channel.as_str().to_owned(),
    }
}

// Laufzeit

fn read_trim(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
}

pub(crate) fn runtime_kind() -> &'static str {
    if Path::new("/.dockerenv").exists() {
        return "docker";
    }
    if Path::new("/run/.containerenv").exists() {
        return "podman";
    }
    // systemd schreibt die Art des Containers hierher, fuer alle lesbar. Die
    // Pruefung muss vor /proc/1/environ stehen: das gehoert root, und als eigener
    // Dienstbenutzer sieht man es nicht, weshalb ein LXC sich sonst als host meldet.
    if let Some(kind) = read_trim("/run/systemd/container") {
        if let Some(name) = runtime_from_systemd(&kind) {
            return name;
        }
    }
    let lxc = read_trim("/proc/1/environ").is_some_and(|e| e.contains("container=lxc"))
        || read_trim("/proc/1/cgroup").is_some_and(|c| c.contains("lxc"));
    if lxc { "lxc" } else { "host" }
}

/// Was systemd in `/run/systemd/container` meldet, auf unsere Namen gebracht.
fn runtime_from_systemd(kind: &str) -> Option<&'static str> {
    match kind {
        "lxc" | "lxc-libvirt" => Some("lxc"),
        "docker" => Some("docker"),
        "podman" => Some("podman"),
        // systemd-nspawn, openvz und alles Weitere: ein Container ist es, aber
        // keiner, fuer den die Oberflaeche eigene Werte hat.
        "" => None,
        _ => Some("lxc"),
    }
}

/// Wer den Prozess nach einem Neustart wieder startet. `none`: niemand, ein
/// Neustart aus der Oberflaeche beendet ihn dann endgueltig.
pub(crate) fn supervisor_kind() -> &'static str {
    // systemd setzt INVOCATION_ID je Unit; nur dann beobachtet es diesen Prozess.
    supervisor_from(std::env::var_os("INVOCATION_ID").is_some(), runtime_kind())
}

/// Entscheidung ohne Umgebung, damit sie pruefbar ist. Ein nativer LXC meldet als
/// Laufzeit weiter `lxc` und hat trotzdem systemd: beides ist unabhaengig.
fn supervisor_from(under_systemd: bool, runtime: &str) -> &'static str {
    if under_systemd {
        return "systemd";
    }
    match runtime {
        "docker" => "docker",
        "podman" => "podman",
        _ => "none",
    }
}

/// Der Netzmodus aendert sich nur mit einem Neustart: einmal ermitteln.
fn dhcp_net_blocked() -> bool {
    static BLOCKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *BLOCKED.get_or_init(|| justdns_dhcp::netmode::check().blocked())
}

/// Docker-Netzmodus, sonst `None`.
fn net_mode() -> Option<&'static str> {
    if !Path::new("/.dockerenv").exists() {
        return None;
    }
    let host = fs::read_dir("/sys/class/net")
        .ok()?
        .filter_map(Result::ok)
        .any(|e| e.file_name() == "docker0");
    if host {
        return Some("host");
    }
    let bridge = crate::support::system::local_ipv4().iter().any(|ip| {
        ip.split('/')
            .next()
            .unwrap_or(ip)
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|a| a.octets()[0] == 172 && (16..=31).contains(&a.octets()[1]))
    });
    Some(if bridge { "bridge" } else { "own" })
}

// cgroup

/// Eigene cgroup (v2 einheitlich oder v1 je Controller).
struct Cgroup {
    v2: bool,
    mem: PathBuf,
    /// Wurzel der sichtbaren Memory-Hierarchie (LXC: ganzer Container).
    mem_root: PathBuf,
    cpu: PathBuf,
}

impl Cgroup {
    fn own() -> Option<Self> {
        let text = read_trim("/proc/self/cgroup")?;
        Self::from_proc(&text, Path::new("/sys/fs/cgroup"))
    }

    fn from_proc(text: &str, root: &Path) -> Option<Self> {
        let join = |base: PathBuf, rel: &str| {
            let rel = rel.trim_start_matches('/');
            let full = base.join(rel);
            // cgroup-Namespace: eigener Pfad nicht sichtbar, Wurzel ist die eigene
            if !rel.is_empty() && full.exists() {
                full
            } else {
                base
            }
        };
        let mut mem = None;
        let mut mem_root = None;
        let mut cpu = None;
        for line in text.lines() {
            let mut parts = line.splitn(3, ':');
            let (_, ctrls, path) = (parts.next()?, parts.next()?, parts.next()?);
            if ctrls.is_empty() {
                let dir = join(root.to_path_buf(), path);
                if dir.join("memory.current").exists() || dir.join("cpu.stat").exists() {
                    return Some(Self {
                        v2: true,
                        mem: dir.clone(),
                        mem_root: root.to_path_buf(),
                        cpu: dir,
                    });
                }
            }
            let list: Vec<&str> = ctrls.split(',').collect();
            if list.contains(&"memory") {
                mem = Some(join(root.join("memory"), path));
                mem_root = Some(root.join("memory"));
            }
            if list.contains(&"cpuacct") {
                let base = if root.join("cpuacct").exists() {
                    root.join("cpuacct")
                } else {
                    root.join("cpu,cpuacct")
                };
                cpu = Some(join(base, path));
            }
        }
        let mem = mem?;
        Some(Self {
            v2: false,
            cpu: cpu.unwrap_or_else(|| mem.clone()),
            mem_root: mem_root.unwrap_or_else(|| mem.clone()),
            mem,
        })
    }

    fn num(dir: &Path, file: &str) -> Option<u64> {
        let text = read_trim(dir.join(file))?;
        if text == "max" {
            return None;
        }
        text.parse::<u64>().ok().filter(|v| *v < NO_LIMIT)
    }

    /// Kleinstes Limit von der eigenen cgroup bis zur Wurzel.
    fn limit(&self, file: &str) -> Option<u64> {
        let mut best: Option<u64> = None;
        let mut dir = self.mem.as_path();
        loop {
            if let Some(v) = Self::num(dir, file) {
                best = Some(best.map_or(v, |b| b.min(v)));
            }
            if dir == self.mem_root {
                break;
            }
            match dir.parent() {
                Some(up) if up.starts_with(&self.mem_root) => dir = up,
                _ => break,
            }
        }
        best
    }

    fn stat(dir: &Path, file: &str, key: &str) -> Option<u64> {
        let text = fs::read_to_string(dir.join(file)).ok()?;
        text.lines().find_map(|line| {
            let (k, v) = line.split_once(' ')?;
            (k == key).then(|| v.trim().parse().ok()).flatten()
        })
    }

    /// `whole`: Verbrauch der ganzen sichtbaren Hierarchie (LXC), sonst eigene cgroup.
    fn ram(&self, whole: bool) -> Option<Ram> {
        let usage_file = if self.v2 {
            "memory.current"
        } else {
            "memory.usage_in_bytes"
        };
        let dir = if whole && Self::num(&self.mem_root, usage_file).is_some() {
            self.mem_root.as_path()
        } else {
            self.mem.as_path()
        };
        let (usage, limit, peak, inactive, oom) = if self.v2 {
            (
                Self::num(dir, "memory.current")?,
                self.limit("memory.max"),
                Self::num(dir, "memory.peak"),
                Self::stat(dir, "memory.stat", "inactive_file"),
                Self::stat(dir, "memory.events", "oom_kill"),
            )
        } else {
            (
                Self::num(dir, "memory.usage_in_bytes")?,
                self.limit("memory.limit_in_bytes"),
                Self::num(dir, "memory.max_usage_in_bytes"),
                Self::stat(dir, "memory.stat", "total_inactive_file"),
                Self::stat(dir, "memory.oom_control", "oom_kill"),
            )
        };
        Some(Ram {
            used: usage.saturating_sub(inactive.unwrap_or(0)),
            limit,
            peak,
            oom_kills: oom.unwrap_or(0),
            process: process_rss(),
            visible: None,
        })
    }

    /// Verbrauchte CPU-Zeit in µs.
    fn cpu_usec(&self) -> Option<u64> {
        if self.v2 {
            Self::stat(&self.cpu, "cpu.stat", "usage_usec")
        } else {
            read_trim(self.cpu.join("cpuacct.usage"))?
                .parse::<u64>()
                .ok()
                .map(|ns| ns / 1000)
        }
    }

    /// Nutzbare CPUs: Quote der cgroup, sonst sichtbare Kerne.
    fn cpus(&self) -> f64 {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        let quota = if self.v2 {
            read_trim(self.cpu.join("cpu.max")).and_then(|t| {
                let (q, p) = t.split_once(' ')?;
                Some((q.parse::<f64>().ok()?, p.parse::<f64>().ok()?))
            })
        } else {
            let q =
                read_trim(self.cpu.join("cpu.cfs_quota_us")).and_then(|t| t.parse::<f64>().ok());
            let p =
                read_trim(self.cpu.join("cpu.cfs_period_us")).and_then(|t| t.parse::<f64>().ok());
            q.zip(p)
        };
        match quota {
            Some((q, p)) if q > 0.0 && p > 0.0 => (q / p).min(cores),
            _ => cores,
        }
    }
}

/// MemTotal, nur wenn es der RAM dieser Umgebung ist: am Host, direkt im LXC oder
/// per LXCFS eingehängt. Im Container zeigt /proc/meminfo sonst den Host.
fn visible_ram(runtime: &str) -> Option<u64> {
    let trusted = matches!(runtime, "host" | "lxc")
        || fs::read_to_string("/proc/self/mountinfo").is_ok_and(|m| meminfo_from_lxcfs(&m));
    if !trusted {
        return None;
    }
    meminfo_total(&fs::read_to_string("/proc/meminfo").ok()?)
}

/// /proc/meminfo kommt aus LXCFS (auch als Bind-Mount in Docker).
fn meminfo_from_lxcfs(mountinfo: &str) -> bool {
    mountinfo.lines().any(|line| {
        let Some((head, tail)) = line.split_once(" - ") else {
            return false;
        };
        head.split(' ').nth(4) == Some("/proc/meminfo")
            && (tail.starts_with("fuse.lxcfs ") || tail.split(' ').nth(1) == Some("lxcfs"))
    })
}

fn meminfo_total(info: &str) -> Option<u64> {
    info.lines()
        .find(|l| l.starts_with("MemTotal:"))?
        .split_whitespace()
        .nth(1)?
        .parse::<u64>()
        .ok()
        .map(|kb| kb * 1024)
}

fn process_rss() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find(|l| l.starts_with("VmRSS:"))?
        .split_whitespace()
        .nth(1)?
        .parse::<u64>()
        .ok()
        .map(|kb| kb * 1024)
}

// Mittelwerte

struct Sample {
    at: Instant,
    cpu_usec: Option<u64>,
    queries: u64,
}

static SAMPLES: Mutex<VecDeque<Sample>> = Mutex::new(VecDeque::new());

/// Neuen Messpunkt merken, Mittel über bis zu 5 min liefern.
fn sample(
    cpu_usec: Option<u64>,
    queries: u64,
    cgroup: Option<&Cgroup>,
) -> (Option<f32>, Option<f32>) {
    let now = Instant::now();
    let mut samples = SAMPLES.lock().unwrap_or_else(|e| e.into_inner());
    if samples
        .back()
        .is_none_or(|last| now.duration_since(last.at) >= MIN_SAMPLE_GAP)
    {
        samples.push_back(Sample {
            at: now,
            cpu_usec,
            queries,
        });
    }
    while samples.len() > 2
        && samples
            .front()
            .is_some_and(|s| now.duration_since(s.at) > RATE_WINDOW)
    {
        samples.pop_front();
    }
    // Seltene Abrufe: ältester Punkt weit außerhalb, kein 5-min-Mittel möglich
    if samples
        .front()
        .is_some_and(|s| now.duration_since(s.at) > RATE_WINDOW * 2)
    {
        let keep = samples.pop_back();
        samples.clear();
        samples.extend(keep);
        return (None, None);
    }
    let Some(first) = samples.front() else {
        return (None, None);
    };
    let secs = now.duration_since(first.at).as_secs_f64();
    if secs < MIN_SAMPLE_GAP.as_secs_f64() {
        return (None, None);
    }
    let cpu = match (cpu_usec, first.cpu_usec, cgroup) {
        (Some(now_u), Some(then_u), Some(cg)) if now_u >= then_u => {
            let used = (now_u - then_u) as f64 / 1e6;
            Some((used / (secs * cg.cpus()) * 100.0).clamp(0.0, 100.0) as f32)
        }
        _ => None,
    };
    let qps = queries
        .checked_sub(first.queries)
        .map(|d| (d as f64 / secs) as f32);
    (cpu, qps)
}

// Festplatte

static DATA_SIZE: Mutex<Option<(Instant, u64)>> = Mutex::new(None);

fn disk(data_dir: &Path) -> Option<Disk> {
    let (total, free) = space(data_dir)?;
    let (kind, source) = mount_of(data_dir).unwrap_or_default();
    Some(Disk {
        total,
        free,
        data: data_size(data_dir),
        kind,
        source,
        path: data_dir.display().to_string(),
    })
}

#[cfg(unix)]
fn space(path: &Path) -> Option<(u64, u64)> {
    let st = rustix::fs::statvfs(path).ok()?;
    let unit = st.f_frsize.max(1);
    Some((
        st.f_blocks.saturating_mul(unit),
        st.f_bavail.saturating_mul(unit),
    ))
}

#[cfg(not(unix))]
fn space(_path: &Path) -> Option<(u64, u64)> {
    None
}

fn data_size(dir: &Path) -> Option<u64> {
    let mut cached = DATA_SIZE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, size)) = *cached
        && at.elapsed() < DATA_SIZE_TTL
    {
        return Some(size);
    }
    let size = dir_size(dir)?;
    *cached = Some((Instant::now(), size));
    Some(size)
}

/// Dateigrößen summieren, ohne Symlinks zu folgen, gedeckelt.
fn dir_size(dir: &Path) -> Option<u64> {
    let mut total = 0u64;
    let mut seen = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            seen += 1;
            if seen > DATA_SIZE_MAX_ENTRIES {
                return Some(total);
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    Some(total)
}

fn mount_of(path: &Path) -> Option<(String, String)> {
    let text = fs::read_to_string("/proc/self/mountinfo").ok()?;
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    parse_mount(&text, &path.display().to_string())
}

/// Passenden Mount aus mountinfo: Art und Quelle.
fn parse_mount(mountinfo: &str, path: &str) -> Option<(String, String)> {
    let mut best: Option<(usize, &str, String, &str)> = None;
    for line in mountinfo.lines() {
        let Some((head, tail)) = line.split_once(" - ") else {
            continue;
        };
        let fields: Vec<&str> = head.split(' ').collect();
        let (Some(root), Some(point)) =
            (fields.get(3).copied(), fields.get(4).map(|p| unescape(p)))
        else {
            continue;
        };
        let fstype = tail.split(' ').next().unwrap_or("");
        let inside = path == point
            || point == "/"
            || path.starts_with(&format!("{}/", point.trim_end_matches('/')));
        if inside && best.as_ref().is_none_or(|(len, ..)| point.len() >= *len) {
            best = Some((point.len(), root, point, fstype));
        }
    }
    let (_, root, point, fstype) = best?;
    let root = unescape(root);
    // /var/lib/docker eigenes Dateisystem (Unraid docker.img, Podman): /volumes/NAME/_data
    if let Some(rest) = root
        .strip_prefix("/var/lib/docker/volumes/")
        .or_else(|| root.split_once("/docker/volumes/").map(|(_, r)| r))
        .or_else(|| {
            root.split_once("/containers/storage/volumes/")
                .map(|(_, r)| r)
        })
        .or_else(|| {
            root.strip_prefix("/volumes/")
                .filter(|r| r.ends_with("/_data") || r.contains("/_data/"))
        })
    {
        let name = rest.split('/').next().unwrap_or(rest);
        return Some(("volume".into(), name.into()));
    }
    if point == "/" {
        let kind = if fstype == "overlay" && Path::new("/.dockerenv").exists() {
            "layer"
        } else {
            "root"
        };
        return Some((kind.into(), String::new()));
    }
    Some(("bind".into(), root))
}

/// mountinfo kodiert Leerzeichen als \040.
fn unescape(text: &str) -> String {
    text.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\134", "\\")
}

// API

/// Ein Knoten in `/api/cluster/health`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HealthNode {
    node_id: String,
    is_self: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    started_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_sync_ms: Option<u64>,
    /// Seit wann der Abgleich scheitert.
    #[serde(skip_serializing_if = "Option::is_none")]
    failing_since_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    updater: Option<ha::HelloUpdater>,
    /// Fehlt bei Nodes, die das noch nicht melden.
    #[serde(skip_serializing_if = "Option::is_none")]
    health: Option<NodeHealth>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClusterHealth {
    ha_enabled: bool,
    now_ms: u64,
    nodes: Vec<HealthNode>,
}

/// `GET /api/cluster/health`: Zustand dieses Nodes und, mit HA, der Peers aus dem
/// letzten Abgleich. Admin.
pub(crate) async fn cluster_health(State(state): State<AppState>) -> Json<ClusterHealth> {
    let own_state = state.clone();
    let own = tokio::task::spawn_blocking(move || collect(&own_state))
        .await
        .unwrap_or_default();
    let status = state.ha.status();
    let primary = state.config.primary_node_id().trim().to_owned();
    let role = |id: &str| {
        (status.enabled && !primary.is_empty())
            .then(|| if id == primary { "primary" } else { "follower" })
    };
    let now = now_ms();
    let mut nodes = vec![HealthNode {
        node_id: status.node_id.clone(),
        is_self: true,
        role: role(&status.node_id),
        url: status.self_url.clone(),
        version: Some(status.version.clone()),
        started_ms: Some(now.saturating_sub(state.status.uptime_secs() * 1000)),
        last_sync_ms: None,
        failing_since_ms: None,
        updater: Some(crate::own_updater(&state)),
        health: Some(own),
    }];
    if status.enabled {
        let live = state.ha.diag().live();
        for peer in &status.peers {
            let Some(id) = peer.peer_node_id.clone() else {
                continue;
            };
            if id == status.node_id || nodes.iter().any(|n| n.node_id == id) {
                continue;
            }
            let peer_live = live.get(&id).cloned().unwrap_or_default();
            nodes.push(HealthNode {
                role: role(&id),
                is_self: false,
                url: Some(peer.url.clone()),
                version: peer.peer_version.clone(),
                started_ms: peer_live.started_ms,
                last_sync_ms: peer.last_sync_ms,
                failing_since_ms: peer_live.failing_since_ms,
                updater: peer_live.updater,
                health: peer_live.health,
                node_id: id,
            });
        }
    }
    Json(ClusterHealth {
        ha_enabled: status.enabled,
        now_ms: now,
        nodes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cgroup_v2_namespace_falls_back_to_root() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("memory.current"), "1000").unwrap();
        let cg = Cgroup::from_proc("0::/system.slice/docker-abc.scope", dir.path()).unwrap();
        assert!(cg.v2);
        assert_eq!(cg.mem, dir.path());
    }

    #[test]
    fn cgroup_v2_reads_ram_without_inactive_cache() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("memory.current"), "500000000\n").unwrap();
        fs::write(dir.path().join("memory.max"), "1073741824\n").unwrap();
        fs::write(dir.path().join("memory.peak"), "600000000\n").unwrap();
        fs::write(
            dir.path().join("memory.stat"),
            "anon 1\ninactive_file 100000000\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("memory.events"),
            "low 0\noom 2\noom_kill 1\n",
        )
        .unwrap();
        let cg = Cgroup::from_proc("0::/", dir.path()).unwrap();
        let ram = cg.ram(false).unwrap();
        assert_eq!(ram.used, 400_000_000);
        assert_eq!(ram.limit, Some(1_073_741_824));
        assert_eq!(ram.peak, Some(600_000_000));
        assert_eq!(ram.oom_kills, 1);
    }

    #[test]
    fn cgroup_v2_max_means_no_limit() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("memory.current"), "10").unwrap();
        fs::write(dir.path().join("memory.max"), "max").unwrap();
        let ram = Cgroup::from_proc("0::/", dir.path())
            .unwrap()
            .ram(false)
            .unwrap();
        assert_eq!(ram.limit, None);
    }

    #[test]
    fn cgroup_v1_huge_limit_means_no_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mem = dir.path().join("memory");
        fs::create_dir_all(&mem).unwrap();
        fs::write(mem.join("memory.usage_in_bytes"), "2000").unwrap();
        fs::write(mem.join("memory.limit_in_bytes"), "9223372036854771712").unwrap();
        fs::write(mem.join("memory.stat"), "total_inactive_file 500\n").unwrap();
        let cg = Cgroup::from_proc(
            "12:memory:/docker/abc\n4:cpu,cpuacct:/docker/abc",
            dir.path(),
        )
        .unwrap();
        assert!(!cg.v2);
        let ram = cg.ram(false).unwrap();
        assert_eq!(ram.used, 1500);
        assert_eq!(ram.limit, None);
    }

    #[test]
    fn cgroup_limit_comes_from_parent() {
        let dir = tempfile::tempdir().unwrap();
        let leaf = dir.path().join("system.slice/justdns.service");
        fs::create_dir_all(&leaf).unwrap();
        fs::write(dir.path().join("memory.current"), "800").unwrap();
        fs::write(dir.path().join("memory.max"), "2000").unwrap();
        fs::write(dir.path().join("system.slice/memory.max"), "max").unwrap();
        fs::write(leaf.join("memory.current"), "300").unwrap();
        fs::write(leaf.join("memory.max"), "max").unwrap();
        let cg = Cgroup::from_proc("0::/system.slice/justdns.service", dir.path()).unwrap();
        assert_eq!(cg.mem, leaf);
        let own = cg.ram(false).unwrap();
        assert_eq!((own.used, own.limit), (300, Some(2000)));
        let whole = cg.ram(true).unwrap();
        assert_eq!((whole.used, whole.limit), (800, Some(2000)));
    }

    #[test]
    fn meminfo_trusted_only_from_lxcfs() {
        let lxcfs = "1 0 0:1 / / rw - overlay overlay rw\n\
                     7 1 0:50 /proc/meminfo /proc/meminfo ro,relatime - fuse.lxcfs lxcfs rw";
        assert!(meminfo_from_lxcfs(lxcfs));
        let docker = "1 0 0:1 / / rw - overlay overlay rw\n\
                      5 1 0:20 / /proc rw - proc proc rw";
        assert!(!meminfo_from_lxcfs(docker));
    }

    #[test]
    fn meminfo_total_in_bytes() {
        let info = "MemTotal:        4194304 kB
MemFree:  100 kB
";
        assert_eq!(meminfo_total(info), Some(4_294_967_296));
        assert_eq!(meminfo_total("MemFree: 1 kB"), None);
    }

    #[test]
    fn mount_detects_volume_in_own_docker_fs() {
        let info = "1 0 0:1 / / rw - overlay overlay rw\n\
                    2 1 7:0 /volumes/jd/_data /data rw - btrfs /dev/loop2 rw";
        assert_eq!(
            parse_mount(info, "/data"),
            Some(("volume".into(), "jd".into()))
        );
    }

    #[test]
    fn mount_point_with_space_matches() {
        let info = "1 0 0:1 / / rw - overlay overlay rw\n\
                    2 1 8:1 /srv/x /mnt/my\\040data rw - ext4 /dev/sda1 rw";
        assert_eq!(
            parse_mount(info, "/mnt/my data/db"),
            Some(("bind".into(), "/srv/x".into()))
        );
    }

    #[test]
    fn mount_detects_named_volume() {
        let info = "1 0 0:1 / / rw - overlay overlay rw\n\
                    2 1 8:1 /var/lib/docker/volumes/justdns-data/_data /data rw - ext4 /dev/sda1 rw";
        assert_eq!(
            parse_mount(info, "/data"),
            Some(("volume".into(), "justdns-data".into()))
        );
        assert_eq!(
            parse_mount(info, "/data/sub"),
            Some(("volume".into(), "justdns-data".into()))
        );
    }

    #[test]
    fn mount_detects_bind_mount_with_space() {
        let info = "1 0 0:1 / / rw - overlay overlay rw\n\
                    2 1 8:1 /srv/just\\040dns /data rw - ext4 /dev/sda1 rw";
        assert_eq!(
            parse_mount(info, "/data"),
            Some(("bind".into(), "/srv/just dns".into()))
        );
    }

    #[test]
    fn mount_without_own_mount_is_root() {
        let info = "1 0 0:1 / / rw - ext4 /dev/sda1 rw\n2 1 0:2 / /proc rw - proc proc rw";
        assert_eq!(
            parse_mount(info, "/data"),
            Some(("root".into(), String::new()))
        );
        assert_eq!(
            parse_mount(info, "/database"),
            Some(("root".into(), String::new()))
        );
    }

    #[test]
    fn the_runtime_comes_from_what_systemd_reports() {
        // Im LXC ist /proc/1/environ fuer den Dienstbenutzer gesperrt, diese Datei
        // nicht; ohne sie meldet sich ein Container faelschlich als host.
        assert_eq!(runtime_from_systemd("lxc"), Some("lxc"));
        assert_eq!(runtime_from_systemd("lxc-libvirt"), Some("lxc"));
        assert_eq!(runtime_from_systemd("docker"), Some("docker"));
        assert_eq!(runtime_from_systemd("podman"), Some("podman"));
        // Unbekannte Art: immer noch ein Container, nur kein eigener Zweig.
        assert_eq!(runtime_from_systemd("systemd-nspawn"), Some("lxc"));
        assert_eq!(runtime_from_systemd(""), None);
    }

    #[test]
    fn supervisor_follows_systemd_before_the_container() {
        // Nativ im LXC: Laufzeit bleibt lxc, der Supervisor ist systemd.
        assert_eq!(supervisor_from(true, "lxc"), "systemd");
        assert_eq!(supervisor_from(true, "host"), "systemd");
        // Im Container haelt der Daemon den Dienst am Leben.
        assert_eq!(supervisor_from(false, "docker"), "docker");
        assert_eq!(supervisor_from(false, "podman"), "podman");
        // Von Hand gestartet beobachtet ihn niemand, danach warnt die Oberflaeche.
        assert_eq!(supervisor_from(false, "host"), "none");
        assert_eq!(supervisor_from(false, "lxc"), "none");
    }

    #[test]
    fn health_survives_unknown_and_missing_fields() {
        let old: NodeHealth = serde_json::from_str(r#"{"name":"a","future":1}"#).unwrap();
        assert_eq!(old.name, "a");
        assert!(old.ram.is_none());
        let back: NodeHealth =
            serde_json::from_str(&serde_json::to_string(&NodeHealth::default()).unwrap()).unwrap();
        assert_eq!(back, NodeHealth::default());
    }

    #[test]
    fn dir_size_counts_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a"), vec![0u8; 100]).unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub").join("b"), vec![0u8; 50]).unwrap();
        assert_eq!(dir_size(dir.path()), Some(150));
    }
}
