// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Kompakter Textbericht und Textblöcke zum Kopieren.

use crate::bundle::{Bundle, Event, Level, Outcome};
use crate::rules::Finding;
use crate::util::{
    NOT_IN_BUNDLE, area_label, compact, fmt_bytes, fmt_duration_secs, fmt_ms, get, get_bool,
    get_i64, get_str, get_u64, yes_no,
};

/// Header als Schlüssel/Wert-Paare.
pub fn header_rows(b: &Bundle) -> Vec<(&'static str, String)> {
    let m = b.manifest.as_ref();
    let window = match (
        m.and_then(|m| get_i64(m, "sinceMs")),
        b.generated_ms(),
        m.and_then(|m| get_i64(m, "hours")),
    ) {
        (Some(s), Some(g), h) => format!(
            "{} bis {}{}",
            fmt_ms(s),
            fmt_ms(g),
            h.map(|h| format!(" ({h} Std)")).unwrap_or_default()
        ),
        (_, _, Some(h)) => format!("{h} Std"),
        _ => NOT_IN_BUNDLE.into(),
    };
    let uptime = b
        .summary
        .as_ref()
        .and_then(|s| get_u64(s, "uptimeSecs"))
        .map(fmt_duration_secs)
        .unwrap_or_else(|| NOT_IN_BUNDLE.into());
    vec![
        ("Node", b.node_name()),
        (
            "Version",
            b.version().unwrap_or_else(|| NOT_IN_BUNDLE.into()),
        ),
        ("Zeitfenster", window),
        (
            "Erstellt",
            b.generated_ms()
                .map(fmt_ms)
                .unwrap_or_else(|| NOT_IN_BUNDLE.into()),
        ),
        (
            "Anonymisiert",
            m.and_then(|m| get_bool(m, "anonymized"))
                .map(|v| yes_no(v).to_string())
                .unwrap_or_else(|| NOT_IN_BUNDLE.into()),
        ),
        ("Laufzeit", uptime),
    ]
}

pub fn area_light(events: &[Event]) -> Option<Outcome> {
    if events.is_empty() {
        return None;
    }
    if events.iter().any(|e| e.outcome == Outcome::Fail) {
        Some(Outcome::Fail)
    } else if events.iter().any(|e| e.outcome == Outcome::Warn) {
        Some(Outcome::Warn)
    } else {
        Some(Outcome::Ok)
    }
}

pub fn area_text(b: &Bundle, area: &str) -> String {
    let ev = b.events(area);
    let mut s = format!("{} ({area}): {} Ereignisse\n", area_label(area), ev.len());
    for e in ev {
        s.push_str(&e.line());
        s.push('\n');
    }
    s
}

/// Alle Areas: bekannte zuerst, dann unbekannte aus dem Paket.
pub fn area_keys(b: &Bundle) -> Vec<String> {
    let mut v: Vec<String> = crate::util::AREAS
        .iter()
        .map(|(k, _)| (*k).to_string())
        .collect();
    for k in b.journal.keys() {
        if !v.contains(k) {
            v.push(k.clone());
        }
    }
    v
}

pub fn system_text(b: &Bundle) -> String {
    let mut s = String::new();
    for (k, v) in system_rows(b) {
        s.push_str(&format!("{k}: {v}\n"));
    }
    s
}

pub fn system_rows(b: &Bundle) -> Vec<(String, String)> {
    let Some(sys) = b.system() else {
        return vec![("System".into(), NOT_IN_BUNDLE.into())];
    };
    let st = |p: &str| {
        get(sys, p)
            .map(compact)
            .unwrap_or_else(|| NOT_IN_BUNDLE.into())
    };
    let by = |p: &str| get_u64(sys, p).map(fmt_bytes).unwrap_or_else(|| "-".into());
    let container = ["docker", "podman", "lxc"]
        .iter()
        .filter(|k| get_bool(sys, &format!("container.{k}")).unwrap_or(false))
        .map(|k| (*k).to_string())
        .collect::<Vec<_>>();
    let mut rows = vec![
        (
            "Netzwerkmodus (vermutet)".to_string(),
            st("network.modeGuess"),
        ),
        ("IPv4".into(), st("network.ipv4")),
        ("IPv6".into(), st("network.ipv6")),
        ("LAN-IPv4 erkannt".into(), st("network.detectedLanIpv4")),
        ("Gateway".into(), st("network.defaultGateway")),
        ("resolv.conf".into(), st("network.resolvConf")),
        ("Hostname".into(), st("hostname")),
        ("OS / Arch".into(), format!("{} / {}", st("os"), st("arch"))),
        (
            "Container".into(),
            if container.is_empty() {
                "keiner erkannt".into()
            } else {
                container.join(", ")
            },
        ),
        (
            "Benutzer".into(),
            format!("uid {} / gid {}", st("user.uid"), st("user.gid")),
        ),
        ("PID".into(), st("pid")),
        ("Load".into(), st("load")),
        (
            "Host-Laufzeit".into(),
            get_u64(sys, "hostUptimeSecs")
                .map(fmt_duration_secs)
                .unwrap_or_else(|| "-".into()),
        ),
        (
            "Speicher Prozess (RSS)".into(),
            by("memory.processRssBytes"),
        ),
        ("Speicher cgroup Limit".into(), by("memory.cgroupLimit")),
        ("Speicher cgroup aktuell".into(), by("memory.cgroupCurrent")),
        ("Speicher cgroup Spitze".into(), by("memory.cgroupPeak")),
        ("OOM-Kills".into(), st("memory.cgroupOomKills")),
        (
            "Host-Speicher".into(),
            format!(
                "{} gesamt, {} frei",
                by("memory.hostTotalBytes"),
                by("memory.hostAvailableBytes")
            ),
        ),
    ];
    for i in crate::util::get_arr(sys, "network.interfaces") {
        rows.push((
            format!("Interface {}", get_str(i, "name").unwrap_or_default()),
            format!(
                "{}, MTU {}, MAC {}",
                get_str(i, "state").unwrap_or_else(|| "?".into()),
                get_str(i, "mtu").unwrap_or_else(|| "?".into()),
                get_str(i, "mac").unwrap_or_else(|| "?".into())
            ),
        ));
    }
    rows
}

pub fn startup_rows(b: &Bundle) -> Vec<(String, String)> {
    let Some((stamp, r)) = b.startup_reports.first() else {
        return vec![("Startbericht".into(), NOT_IN_BUNDLE.into())];
    };
    let mut rows = vec![("Startbericht".to_string(), stamp.clone())];
    for (sect, label) in [
        ("startup.listen", "Listen"),
        ("startup.listeners", "Listener"),
        ("startup.modules", "Modul"),
    ] {
        if let Some(obj) = get(r, sect).and_then(|v| v.as_object()) {
            for (k, v) in obj {
                rows.push((format!("{label} {k}"), compact(v)));
            }
        }
    }
    rows.push((
        "Datenverzeichnis".into(),
        get_str(r, "startup.dataDir").unwrap_or_else(|| "-".into()),
    ));
    rows.push((
        "Freier Platz".into(),
        get_u64(r, "startup.dataFreeBytes")
            .map(fmt_bytes)
            .unwrap_or_else(|| "-".into()),
    ));
    rows
}

/// Gesamtbericht zum Einfügen in einen Chat.
pub fn full_report(b: &Bundle, findings: &[Finding]) -> String {
    let mut s =
        String::from("JustDNS Support-Paket Auswertung\n================================\n");
    for (k, v) in header_rows(b) {
        s.push_str(&format!("{k}: {v}\n"));
    }
    s.push_str(&format!("Datei: {}\n\n", b.source));

    s.push_str(&format!(
        "Diagnose ({} Funde)\n------------------\n",
        findings.len()
    ));
    if findings.is_empty() {
        s.push_str("Keine Auffälligkeiten erkannt.\n");
    }
    for f in findings {
        s.push_str(&f.to_text());
        s.push('\n');
    }

    s.push_str("Probleme je Bereich\n-------------------\n");
    let mut any = false;
    for area in area_keys(b) {
        let probs: Vec<&Event> = b
            .events(&area)
            .iter()
            .filter(|e| matches!(e.outcome, Outcome::Fail | Outcome::Warn))
            .collect();
        if probs.is_empty() {
            continue;
        }
        any = true;
        s.push_str(&format!(
            "{} ({} Probleme)\n",
            area_label(&area),
            probs.len()
        ));
        let skip = probs.len().saturating_sub(10);
        for e in probs.into_iter().skip(skip) {
            s.push_str(&format!("  {}\n", e.line()));
        }
    }
    if !any {
        s.push_str("Keine.\n");
    }

    s.push_str(
        "\nLetzte 30 ERROR/WARN-Zeilen im Systemlog\n----------------------------------------\n",
    );
    let lines: Vec<_> = b
        .log
        .iter()
        .filter(|l| l.level.is_some_and(|lv| lv >= Level::Warn))
        .collect();
    if lines.is_empty() {
        s.push_str(if b.file_text("logs/system.log").is_some() {
            "Keine.\n"
        } else {
            "nicht im Paket\n"
        });
    }
    for l in lines.iter().skip(lines.len().saturating_sub(30)) {
        let t = l.text();
        s.push_str(t.lines().next().unwrap_or(""));
        s.push('\n');
    }
    s
}
