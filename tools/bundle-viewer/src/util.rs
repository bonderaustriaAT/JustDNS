// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Formatierung und JSON-Helfer.

use chrono::{Local, TimeZone};
use serde_json::Value;

pub const NOT_IN_BUNDLE: &str = "nicht im Paket";

/// Area-Schlüssel -> deutsches Label.
pub const AREAS: &[(&str, &str)] = &[
    ("dns", "DNS-Listener"),
    ("tls", "Zertifikate & TLS"),
    ("upstream", "Upstreams"),
    ("blockpage", "Block-Seite"),
    ("home", "JustHome"),
    ("lists", "Listen"),
    ("policy", "Regeln"),
    ("updater", "Updater"),
    ("ha", "Cluster"),
    ("backup", "Backup"),
    ("notify", "Benachrichtigungen"),
    ("auth", "Anmeldung"),
    ("settings", "Einstellungen"),
    ("devices", "Geräte"),
    ("schedules", "Zeitpläne"),
    ("reports", "Berichte"),
    ("querylog", "Abfragelog"),
    ("analysis", "Seitenanalyse"),
    ("metrics", "Metriken"),
    ("system", "System"),
    ("ui", "Oberfläche"),
];

pub fn area_label(area: &str) -> String {
    AREAS
        .iter()
        .find(|(k, _)| *k == area)
        .map(|(_, l)| (*l).to_string())
        .unwrap_or_else(|| area.to_string())
}

/// Lokale Zeit, volles Datum.
pub fn fmt_ms(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms).single() {
        Some(t) => t.format("%d.%m.%Y %H:%M:%S").to_string(),
        None => format!("{ms} ms"),
    }
}

/// Lokale Zeit, kurz.
pub fn fmt_ms_short(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms).single() {
        Some(t) => t.format("%d.%m. %H:%M:%S").to_string(),
        None => format!("{ms} ms"),
    }
}

pub fn fmt_duration_secs(secs: u64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if d > 0 {
        format!("{d} T {h} Std {m} Min")
    } else if h > 0 {
        format!("{h} Std {m} Min")
    } else if m > 0 {
        format!("{m} Min {s} s")
    } else {
        format!("{s} s")
    }
}

pub fn fmt_bytes(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

/// Pfad wie "a.b.c" in JSON.
pub fn get<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = v;
    for part in path.split('.') {
        cur = cur.as_object()?.get(part)?;
    }
    Some(cur)
}

pub fn get_str(v: &Value, path: &str) -> Option<String> {
    match get(v, path)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

pub fn get_i64(v: &Value, path: &str) -> Option<i64> {
    let x = get(v, path)?;
    x.as_i64()
        .or_else(|| x.as_u64().map(|u| u as i64))
        .or_else(|| x.as_f64().map(|f| f as i64))
        .or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))
}

pub fn get_u64(v: &Value, path: &str) -> Option<u64> {
    get_i64(v, path).and_then(|i| u64::try_from(i).ok())
}

pub fn get_bool(v: &Value, path: &str) -> Option<bool> {
    get(v, path)?.as_bool()
}

pub fn get_arr<'a>(v: &'a Value, path: &str) -> &'a [Value] {
    get(v, path)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Kurze, einzeilige Darstellung eines JSON-Werts.
pub fn compact(v: &Value) -> String {
    match v {
        Value::Null => "-".into(),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(compact).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

pub fn yes_no(b: bool) -> &'static str {
    if b { "ja" } else { "nein" }
}

/// Port aus Adresse wie "0.0.0.0:80" oder "[::]:443".
pub fn port_of(addr: &str) -> Option<u16> {
    addr.rsplit(':').next()?.trim_end_matches(')').parse().ok()
}

/// Zeitstempel in Millisekunden: Zahl (ms oder s) oder RFC 3339.
pub fn ts_to_ms(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_f64() {
        let n = n as i64;
        return Some(if n > 100_000_000_000 { n } else { n * 1000 });
    }
    let s = v.as_str()?;
    if let Ok(n) = s.trim().parse::<i64>() {
        return Some(if n > 100_000_000_000 { n } else { n * 1000 });
    }
    chrono::DateTime::parse_from_rfc3339(s.trim())
        .ok()
        .map(|t| t.timestamp_millis())
}

/// RFC-3339-Zeitstempel als lokale Zeit, sonst unverändert.
pub fn fmt_rfc3339_local(s: &str) -> String {
    match chrono::DateTime::parse_from_rfc3339(s.trim()) {
        Ok(t) => t
            .with_timezone(&Local)
            .format("%d.%m.%Y %H:%M:%S")
            .to_string(),
        Err(_) => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_and_bytes() {
        assert_eq!(port_of("0.0.0.0:80"), Some(80));
        assert_eq!(port_of("[::]:443"), Some(443));
        assert_eq!(port_of("x"), None);
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1536), "1.5 KiB");
    }

    #[test]
    fn ts_variants() {
        assert_eq!(
            ts_to_ms(&Value::from(1_700_000_000)),
            Some(1_700_000_000_000)
        );
        assert_eq!(
            ts_to_ms(&Value::from(1_700_000_000_123_i64)),
            Some(1_700_000_000_123)
        );
        assert!(ts_to_ms(&Value::from("2026-12-05T09:11:20Z")).is_some());
        assert!(ts_to_ms(&Value::from("kaputt")).is_none());
    }
}
