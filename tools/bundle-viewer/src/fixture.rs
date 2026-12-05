// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Beispiel-Paket für Tests und `examples/make_fixture.rs`.
//! Szenario: Port 80 belegt (Block-Seite HTTP), HA-Beitritt mit 404, ein unsauberer Stopp, einige Logzeilen.

use std::io::{Cursor, Write};

use serde_json::{Value, json};

/// 2026-12-05T14:00:00Z
pub const GENERATED_MS: i64 = 1_796_479_200_000;
const MIN: i64 = 60_000;

fn ev(at: i64, area: &str, action: &str, outcome: &str, detail: Option<&str>) -> Value {
    let mut v = json!({"atMs": at, "area": area, "action": action, "outcome": outcome});
    if let Some(d) = detail {
        v["detail"] = json!(d);
    }
    v
}

fn jsonl(events: &[Value]) -> String {
    events.iter().map(|e| format!("{e}\n")).collect()
}

fn system() -> Value {
    json!({
        "os": "linux", "arch": "x86_64", "pid": 1,
        "user": {"uid": 0, "gid": 0},
        "hostname": "justdns",
        "container": {"docker": true, "podman": false, "lxc": false},
        "memory": {
            "processRssBytes": 92_274_688u64,
            "cgroupLimit": 268_435_456u64,
            "cgroupCurrent": 120_000_000u64,
            "cgroupPeak": 262_144_000u64,
            "cgroupOomKills": 1,
            "hostTotalBytes": 8_589_934_592u64,
            "hostAvailableBytes": 2_147_483_648u64
        },
        "load": [0.42, 0.37, 0.30],
        "hostUptimeSecs": 864_000,
        "network": {
            "modeGuess": "bridge",
            "interfaces": [{"name": "eth0", "state": "up", "mtu": 1500, "mac": "02:42:ac:11:00:02"}],
            "ipv4": ["172.17.0.2"],
            "ipv6": [],
            "detectedLanIpv4": "192.168.20.5",
            "defaultGateway": "172.17.0.1",
            "resolvConf": "nameserver 127.0.0.11"
        },
        "env": {"TZ": "Europe/Vienna", "JUSTDNS_DATA": "/data", "FUTURE_FIELD": "x"}
    })
}

/// Alle Dateien des Beispielpakets (Pfad, Inhalt).
pub fn files() -> Vec<(String, String)> {
    let g = GENERATED_MS;
    let since = g - 24 * 60 * MIN;
    let bind_err = "bind failed: Address in use (os error 98) (address 0.0.0.0:80)";
    let mut f: Vec<(String, String)> = Vec::new();
    let mut add = |p: &str, c: String| f.push((p.to_string(), c));

    add(
        "manifest.json",
        serde_json::to_string_pretty(&json!({
            "kind": "justdns-support-bundle", "bundleFormat": 1,
            "generatedMs": g, "sinceMs": since, "hours": 24,
            "version": "0.56.0-rc11", "nodeId": "n-abc123", "nodeName": "dns-keller",
            "anonymized": true, "redactions": 12, "fileLog": true,
            "files": [{"path": "summary.json", "bytes": 1000}],
            "someFutureField": {"x": 1}
        }))
        .unwrap_or_default(),
    );
    add(
        "summary.json",
        serde_json::to_string_pretty(&json!({
            "version": "0.56.0-rc11", "uptimeSecs": 5400, "nodeId": "n-abc123", "nodeName": "dns-keller",
            "logLevel": "info",
            "listeners": {"udp": true, "tcp": true, "dot": false, "doh": false},
            "feeds": {"lastRefresh": g - 30 * MIN, "lastError": null},
            "liveness": {
                "failing": ["blockpage-http"],
                "errors": [{"component": "blockpage-http", "error": bind_err}],
                "loops": [
                    {"name": "lists-refresh", "secsSinceTick": 40, "criticalGapSecs": 900, "overdue": false, "panics": 0},
                    {"name": "ha-sync", "secsSinceTick": 30, "criticalGapSecs": 300, "overdue": false, "panics": 0}
                ]
            },
            "problems": [],
            "areas": [],
            "ha": {"enabled": true, "peers": 1},
            "system": system()
        }))
        .unwrap_or_default(),
    );
    add(
        "journal/system.jsonl",
        jsonl(&[
            ev(g - 300 * MIN, "system", "start", "ok", Some("v0.56.0-rc10")),
            ev(
                g - 92 * MIN,
                "system",
                "unclean-stop",
                "fail",
                Some("previous run ended without stop record"),
            ),
            ev(g - 90 * MIN, "system", "start", "ok", Some("v0.56.0-rc11")),
            ev(g - 89 * MIN, "system", "startup-report", "ok", None),
        ]),
    );
    add(
        "journal/blockpage.jsonl",
        jsonl(&[
            ev(g - 90 * MIN, "blockpage", "apply", "ok", Some("http+https")),
            json!({"atMs": g - 89 * MIN, "area": "blockpage", "action": "blockpage-http", "outcome": "fail",
                   "detail": bind_err, "count": 18, "lastMs": g - 2 * MIN}),
        ]),
    );
    add(
        "journal/home.jsonl",
        jsonl(&[
            ev(
                g - 88 * MIN,
                "home",
                "refresh",
                "ok",
                Some("JustHome active: module on, 3 portals, names point to [192.168.20.5]"),
            ),
            json!({"atMs": g - 60 * MIN, "area": "home", "action": "check", "outcome": "warn", "key": "check:e1",
                   "detail": "proxmox.lan:8006 not reachable from this node", "count": 6, "lastMs": g - 5 * MIN, "durationMs": 1200}),
            json!({"atMs": g - 58 * MIN, "area": "home", "action": "check", "outcome": "warn", "key": "check:e2",
                   "detail": "nas.lan:5001 not reachable from this node"}),
            json!({"atMs": g - 50 * MIN, "area": "home", "action": "check", "outcome": "warn", "key": "check:e3",
                   "detail": "router.lan:443 not reachable from this node"}),
            json!({"atMs": g - 40 * MIN, "area": "home", "action": "check", "outcome": "ok", "key": "check:e3",
                   "detail": "router.lan:443 reachable again"}),
        ]),
    );
    add(
        "journal/ha.jsonl",
        jsonl(&[
            ev(g - 70 * MIN, "ha", "enable", "ok", None),
            ev(
                g - 69 * MIN,
                "ha",
                "join",
                "fail",
                Some("join http://192.168.20.10:8080 failed: HTTP 404 Not Found"),
            ),
        ]),
    );
    add(
        "journal/dns.jsonl",
        jsonl(&[
            ev(
                g - 90 * MIN,
                "dns",
                "listen-up",
                "ok",
                Some("dns udp on 0.0.0.0:53"),
            ),
            ev(
                g - 90 * MIN,
                "dns",
                "listen-up",
                "ok",
                Some("dns tcp on 0.0.0.0:53"),
            ),
        ]),
    );
    add(
        "journal/upstream.jsonl",
        jsonl(&[ev(
            g - 10 * MIN,
            "upstream",
            "health",
            "ok",
            Some("quad9 tls://9.9.9.9 12 ms"),
        )]),
    );
    add(
        "journal/lists.jsonl",
        format!(
            "{}not json at all\n",
            jsonl(&[
                ev(
                    g - 30 * MIN,
                    "lists",
                    "refresh",
                    "ok",
                    Some("5 feeds, 812345 domains")
                ),
                json!({"atMs": g - 30 * MIN, "area": "lists", "action": "feed", "outcome": "ok", "key": "hagezi-pro", "detail": "hagezi-pro: 41000 entries"}),
            ])
        ),
    );
    add(
        "logs/system.log",
        [
            "2026-12-05T12:30:01.000001Z  INFO justdns: starting version=0.56.0-rc11",
            "2026-12-05T12:30:02.120000Z  WARN justdns_web::blockpage: listener failed addr=0.0.0.0:80 error=Address in use (os error 98)",
            "2026-12-05T12:31:00.000000Z ERROR justdns_web::ha: join failed peer=http://192.168.20.10:8080 status=404",
            "2026-12-05T12:35:00.000000Z  WARN justdns_web::home: portal unreachable url=http://192.168.20.2:5000",
            "2026-12-05T12:40:00.000000Z  WARN justdns_web::home: portal unreachable url=http://192.168.20.3:8006",
            "2026-12-05T13:10:00.000000Z ERROR justdns_web::blockpage: listener failed addr=0.0.0.0:80 error=Address in use (os error 98)",
            "    at crates/justdns-web/src/blockpage.rs:120",
            "2026-12-05T13:50:00.000000Z DEBUG justdns_dns::server: query served",
        ]
        .join("\n"),
    );
    let startup = |stamp_ms: i64, ver: &str, mode: &str, ipv4: &str| {
        let mut sys = system();
        sys["network"]["modeGuess"] = json!(mode);
        sys["network"]["ipv4"] = json!([ipv4]);
        serde_json::to_string_pretty(&json!({
            "generatedMs": stamp_ms, "version": ver, "system": sys,
            "liveness": [{"component": "blockpage-http", "error": bind_err}],
            "startup": {
                "listen": {"dns": "0.0.0.0:53", "web": "0.0.0.0:8080", "dot": null, "doh": null,
                           "blockpageHttp": "0.0.0.0:80", "blockpageHttps": "0.0.0.0:443"},
                "listeners": {"udp": true, "tcp": true, "dot": false, "doh": false},
                "dataDir": "/data", "dataFreeBytes": 10_737_418_240u64,
                "modules": {"blockPage": true, "dot": false, "doh": false}
            }
        }))
        .unwrap_or_default()
    };
    add(
        "reports/startup-20261205T123000Z.json",
        startup(g - 90 * MIN, "0.56.0-rc11", "bridge", "172.17.0.2"),
    );
    add(
        "reports/startup-20261205T090000Z.json",
        startup(g - 300 * MIN, "0.56.0-rc10", "macvlan", "192.168.20.5"),
    );
    add(
        "state/ha.json",
        serde_json::to_string_pretty(&json!({
            "nodeId": "n-abc123", "name": "dns-keller", "version": "0.56.0-rc11",
            "ha": {"enabled": true, "keySet": true, "selfUrl": "http://192.168.20.5:8080",
                   "peers": [{"url": "http://192.168.20.10:8080", "peerNodeId": null,
                              "lastError": "HTTP 404 Not Found", "lastSyncMs": null}],
                   "isPrimary": false},
            "live": {}, "slots": [], "events": []
        }))
        .unwrap_or_default(),
    );
    add(
        "state/updater.json",
        serde_json::to_string_pretty(&json!({
            "view": {"available": false},
            "files": {
                "status.json": {"phase": "idle", "message": "", "targetVersion": null, "updatedAtMs": g - 300 * MIN},
                "updater.json": {"ts": (g - 30_000) / 1000, "features": ["rollback"]}
            }
        }))
        .unwrap_or_default(),
    );
    add("state/devices.json", "{ kaputt".to_string());
    add(
        "audit.jsonl",
        [
            json!({"time": "2026-12-05T12:20:00Z", "actor": "admin", "action": "ha.enable", "outcome": "success"}),
            json!({"time": "2026-12-05T12:21:00Z", "actor": "admin", "action": "ha.join", "target": "http://192.168.20.10:8080", "outcome": "failure", "detail": "404"}),
        ]
        .iter()
        .map(|v| format!("{v}\n"))
        .collect(),
    );
    add(
        "updater/updater.log",
        "2026-12-05T09:11:20Z updater started\n2026-12-05T13:59:30Z heartbeat\n".to_string(),
    );
    add("README.txt", "JustDNS Support-Paket\n".to_string());
    f
}

/// ZIP im Speicher.
pub fn zip_bytes() -> Vec<u8> {
    zip_from(&files())
}

/// ZIP aus beliebigen Dateien.
pub fn zip_from(files: &[(String, String)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (path, content) in files {
        if w.start_file(path, opts).is_ok() {
            let _ = w.write_all(content.as_bytes());
        }
    }
    w.finish().map(Cursor::into_inner).unwrap_or_default()
}
