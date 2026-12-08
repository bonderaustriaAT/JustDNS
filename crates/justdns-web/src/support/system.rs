// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Host, container and network facts (Linux /proc and /sys, best effort).

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

/// Env names whose values are never shown.
const SECRET_ENV: &[&str] = &["KEY", "TOKEN", "PASS", "SECRET"];

pub fn info() -> Value {
    json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "pid": std::process::id(),
        "user": user(),
        "hostname": hostname(),
        "container": container(),
        "memory": memory(),
        "load": read_trim("/proc/loadavg"),
        "hostUptimeSecs": read_trim("/proc/uptime")
            .and_then(|t| t.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()))
            .map(|s| s as u64),
        "network": network(),
        "env": env(),
    })
}

fn read_trim(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

fn user() -> Value {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        status
            .lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
    };
    json!({ "uid": field("Uid:"), "gid": field("Gid:") })
}

fn container() -> Value {
    let cgroup = read_trim("/proc/1/cgroup").unwrap_or_default();
    json!({
        "docker": Path::new("/.dockerenv").exists(),
        "podman": Path::new("/run/.containerenv").exists(),
        "lxc": cgroup.contains("lxc") || read_trim("/proc/1/environ").is_some_and(|e| e.contains("container=lxc")),
    })
}

fn memory() -> Value {
    let limit = read_trim("/sys/fs/cgroup/memory.max")
        .or_else(|| read_trim("/sys/fs/cgroup/memory/memory.limit_in_bytes"));
    let current = read_trim("/sys/fs/cgroup/memory.current")
        .or_else(|| read_trim("/sys/fs/cgroup/memory/memory.usage_in_bytes"));
    let peak = read_trim("/sys/fs/cgroup/memory.peak");
    let oom_kills = read_trim("/sys/fs/cgroup/memory.events").and_then(|t| {
        t.lines()
            .find(|l| l.starts_with("oom_kill "))
            .and_then(|l| l.split_whitespace().nth(1).map(str::to_string))
    });
    let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let field = |name: &str| {
        meminfo
            .lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .map(|kb| kb * 1024)
    };
    let rss = fs::read_to_string("/proc/self/status").ok().and_then(|s| {
        s.lines()
            .find(|l| l.starts_with("VmRSS:"))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .map(|kb| kb * 1024)
    });
    json!({
        "processRssBytes": rss,
        "cgroupLimit": limit,
        "cgroupCurrent": current,
        "cgroupPeak": peak,
        "cgroupOomKills": oom_kills,
        "hostTotalBytes": field("MemTotal:"),
        "hostAvailableBytes": field("MemAvailable:"),
    })
}

fn network() -> Value {
    let mut interfaces = Vec::new();
    if let Ok(read) = fs::read_dir("/sys/class/net") {
        for entry in read.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let base = entry.path();
            interfaces.push(json!({
                "name": name,
                "state": read_trim(base.join("operstate")),
                "mtu": read_trim(base.join("mtu")),
                "mac": read_trim(base.join("address")),
            }));
        }
    }
    let ipv4 = local_ipv4();
    let ipv6: Vec<String> = fs::read_to_string("/proc/net/if_inet6")
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            let hex = parts.next()?;
            let dev = parts.nth(4)?;
            if hex.len() != 32 {
                return None;
            }
            let groups: Vec<&str> = (0..8).map(|i| &hex[i * 4..i * 4 + 4]).collect();
            let addr: std::net::Ipv6Addr = groups.join(":").parse().ok()?;
            Some(format!("{addr} ({dev})"))
        })
        .collect();
    let detected = crate::home::detect_lan_ipv4().map(|ip| ip.to_string());
    let gateway = default_gateway();
    let in_docker = Path::new("/.dockerenv").exists();
    let names: Vec<String> = interfaces
        .iter()
        .filter_map(|i| i["name"].as_str().map(str::to_string))
        .collect();
    let bridge_ip = ipv4.iter().any(|ip| {
        ip.split('/')
            .next()
            .and_then(|a| a.parse::<std::net::Ipv4Addr>().ok())
            .is_some_and(|a| a.octets()[0] == 172 && (16..=31).contains(&a.octets()[1]))
    });
    let mode = if !in_docker {
        "not in docker"
    } else if names.iter().any(|n| n == "docker0") {
        "host network"
    } else if bridge_ip {
        "bridge (ports published by docker)"
    } else {
        "macvlan/ipvlan or custom network (own address)"
    };
    json!({
        "modeGuess": mode,
        "interfaces": interfaces,
        "ipv4": ipv4,
        "ipv6": ipv6,
        "detectedLanIpv4": detected,
        "defaultGateway": gateway,
        "resolvConf": read_trim("/etc/resolv.conf"),
    })
}

/// Local IPv4 addresses from /proc/net/fib_trie.
pub(crate) fn local_ipv4() -> Vec<String> {
    let text = fs::read_to_string("/proc/net/fib_trie").unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    let mut last: Option<&str> = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(addr) = t.strip_prefix("|-- ") {
            last = Some(addr);
        } else if t.contains("/32 host LOCAL")
            && let Some(addr) = last
            && !addr.starts_with("127.")
            && !out.iter().any(|a| a == addr)
        {
            out.push(addr.to_string());
        }
    }
    out
}

fn default_gateway() -> Option<String> {
    let text = fs::read_to_string("/proc/net/route").ok()?;
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() > 2 && cols[1] == "00000000" {
            let raw = u32::from_str_radix(cols[2], 16).ok()?;
            let ip = std::net::Ipv4Addr::from(raw.to_le_bytes());
            return Some(format!("{ip} via {}", cols[0]));
        }
    }
    None
}

fn env() -> Value {
    let mut map = serde_json::Map::new();
    let mut vars: Vec<(String, String)> = std::env::vars()
        .filter(|(k, _)| {
            k.starts_with("JUSTDNS_") || matches!(k.as_str(), "APP_VERSION" | "TZ" | "RUST_LOG")
        })
        .collect();
    vars.sort();
    for (key, value) in vars {
        let secret = SECRET_ENV
            .iter()
            .any(|s| key.to_ascii_uppercase().contains(s))
            && !key.ends_with("_PATH");
        let shown = if secret {
            if value.is_empty() {
                String::new()
            } else {
                super::redact::MASK.into()
            }
        } else {
            value
        };
        map.insert(key, Value::String(shown));
    }
    Value::Object(map)
}

/// Host name of the node (container id in Docker).
pub fn hostname() -> Option<String> {
    read_trim("/etc/hostname").or_else(|| std::env::var("HOSTNAME").ok())
}
