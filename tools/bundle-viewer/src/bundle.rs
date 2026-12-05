// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Support-Paket (ZIP) einlesen. Jede Datei ist optional, Fehler werden gesammelt statt abgebrochen.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use serde_json::Value;

use crate::util::{get, get_i64, get_str};

/// Max. entpackte Größe pro Datei (Schutz gegen ZIP-Bomben).
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Ok,
    Info,
    Warn,
    Fail,
}

impl Outcome {
    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "fail" | "failed" | "error" => Outcome::Fail,
            "warn" | "warning" => Outcome::Warn,
            "ok" | "success" => Outcome::Ok,
            _ => Outcome::Info,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::Info => "info",
            Outcome::Warn => "warn",
            Outcome::Fail => "fail",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Event {
    pub at_ms: i64,
    pub area: String,
    pub action: String,
    pub outcome: Outcome,
    pub duration_ms: Option<u64>,
    pub detail: Option<String>,
    pub count: u64,
    pub last_ms: Option<i64>,
    /// Gruppierschlüssel, z. B. Feed-ID, `sync:<nodeId>`, `check:<entryId>`, Listener-Name.
    pub key: Option<String>,
}

impl Event {
    pub fn from_value(v: &Value, default_area: &str) -> Option<Self> {
        v.as_object()?;
        Some(Event {
            at_ms: get_i64(v, "atMs").unwrap_or(0),
            area: get_str(v, "area").unwrap_or_else(|| default_area.to_string()),
            action: get_str(v, "action").unwrap_or_else(|| "?".into()),
            outcome: Outcome::parse(&get_str(v, "outcome").unwrap_or_default()),
            duration_ms: get_i64(v, "durationMs").and_then(|d| u64::try_from(d).ok()),
            detail: get_str(v, "detail").filter(|s| !s.is_empty()),
            count: get_i64(v, "count")
                .and_then(|c| u64::try_from(c).ok())
                .unwrap_or(1)
                .max(1),
            last_ms: get_i64(v, "lastMs"),
            key: get_str(v, "key").filter(|s| !s.is_empty()),
        })
    }

    pub fn detail_str(&self) -> &str {
        self.detail.as_deref().unwrap_or("")
    }

    /// Einzeilige Textform für Kopieren und Belege.
    pub fn line(&self) -> String {
        let mut s = format!(
            "{}  {}/{}  {}",
            crate::util::fmt_ms_short(self.at_ms),
            self.area,
            self.action,
            self.outcome.as_str()
        );
        if self.count > 1 {
            s.push_str(&format!("  x{}", self.count));
            if let Some(l) = self.last_ms {
                s.push_str(&format!(" (zuletzt {})", crate::util::fmt_ms_short(l)));
            }
        }
        if let Some(d) = self.duration_ms {
            s.push_str(&format!("  {d} ms"));
        }
        if let Some(d) = &self.detail {
            s.push_str("  ");
            s.push_str(d);
        }
        s
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "TRACE" => Some(Level::Trace),
            "DEBUG" => Some(Level::Debug),
            "INFO" => Some(Level::Info),
            "WARN" => Some(Level::Warn),
            "ERROR" => Some(Level::Error),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Trace => "TRACE",
            Level::Debug => "DEBUG",
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

#[derive(Debug, Clone)]
pub struct LogLine {
    pub ts: String,
    pub level: Option<Level>,
    pub target: String,
    pub message: String,
}

impl LogLine {
    pub fn text(&self) -> String {
        match self.level {
            Some(l) => format!(
                "{} {:>5} {}: {}",
                self.ts,
                l.as_str(),
                self.target,
                self.message
            ),
            None => self.message.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AuditEntry {
    pub time: String,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub success: bool,
    pub detail: String,
}

impl AuditEntry {
    pub fn line(&self) -> String {
        format!(
            "{}  {}  {}  {}  {}  {}",
            crate::util::fmt_rfc3339_local(&self.time),
            self.actor,
            self.action,
            self.target,
            if self.success {
                "erfolgreich"
            } else {
                "fehlgeschlagen"
            },
            self.detail
        )
    }
}

#[derive(Debug, Clone)]
pub struct RawFile {
    pub path: String,
    pub size: u64,
    /// UTF-8 Inhalt, falls Text.
    pub text: Option<String>,
}

#[derive(Debug, Default)]
pub struct Bundle {
    pub source: String,
    pub files: Vec<RawFile>,
    pub manifest: Option<Value>,
    pub summary: Option<Value>,
    /// Area -> Events, älteste zuerst.
    pub journal: BTreeMap<String, Vec<Event>>,
    pub log: Vec<LogLine>,
    /// Neueste zuerst.
    pub startup_reports: Vec<(String, Value)>,
    pub crash_reports: Vec<(String, String)>,
    pub running: Option<Value>,
    /// "settings", "ha", ... aus state/*.json.
    pub state: BTreeMap<String, Value>,
    pub audit: Vec<AuditEntry>,
    pub updater_log: Vec<String>,
    pub readme: Option<String>,
    pub problems: Vec<String>,
}

impl Bundle {
    pub fn from_zip_bytes(source: &str, bytes: &[u8]) -> Result<Bundle, String> {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| format!("Keine gültige ZIP-Datei: {e}"))?;
        let mut b = Bundle {
            source: source.to_string(),
            ..Default::default()
        };
        for i in 0..zip.len() {
            let mut f = match zip.by_index(i) {
                Ok(f) => f,
                Err(e) => {
                    b.problems.push(format!("Eintrag {i} nicht lesbar: {e}"));
                    continue;
                }
            };
            if f.is_dir() {
                continue;
            }
            let path = match f.name() {
                Ok(n) => n.replace('\\', "/"),
                Err(e) => {
                    b.problems
                        .push(format!("Eintrag {i}: ungültiger Name: {e}"));
                    continue;
                }
            };
            let size = f.size();
            let mut data = Vec::new();
            if let Err(e) = (&mut f).take(MAX_FILE_BYTES).read_to_end(&mut data) {
                b.problems.push(format!("{path}: nicht entpackbar: {e}"));
                b.files.push(RawFile {
                    path,
                    size,
                    text: None,
                });
                continue;
            }
            let text = String::from_utf8(data).ok();
            b.files.push(RawFile { path, size, text });
        }
        b.files.sort_by(|a, b| a.path.cmp(&b.path));
        b.parse_all();
        Ok(b)
    }

    fn text(&self, path: &str) -> Option<&str> {
        self.files
            .iter()
            .find(|f| f.path == path)
            .and_then(|f| f.text.as_deref())
    }

    fn json(&mut self, path: &str) -> Option<Value> {
        let t = self.text(path)?.to_string();
        match serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')) {
            Ok(v) => Some(v),
            Err(e) => {
                self.problems.push(format!("{path}: ungültiges JSON: {e}"));
                None
            }
        }
    }

    fn parse_all(&mut self) {
        self.manifest = self.json("manifest.json");
        self.summary = self.json("summary.json");
        self.running = self.json("reports/running.json");
        self.readme = self.text("README.txt").map(str::to_string);

        let paths: Vec<String> = self.files.iter().map(|f| f.path.clone()).collect();
        for p in &paths {
            if let Some(name) = p
                .strip_prefix("journal/")
                .and_then(|n| n.strip_suffix(".jsonl"))
            {
                // nach Area im Event einsortieren, Dateiname nur als Vorgabe
                for e in self.parse_jsonl_events(p, name) {
                    self.journal.entry(e.area.clone()).or_default().push(e);
                }
            } else if let Some(name) = p
                .strip_prefix("state/")
                .and_then(|n| n.strip_suffix(".json"))
            {
                if let Some(v) = self.json(p) {
                    self.state.insert(name.to_string(), v);
                }
            } else if let Some(stamp) = p
                .strip_prefix("reports/startup-")
                .and_then(|n| n.strip_suffix(".json"))
            {
                if let Some(v) = self.json(p) {
                    self.startup_reports.push((stamp.to_string(), v));
                }
            } else if p.starts_with("reports/crash-") {
                let t = self.text(p).unwrap_or("(kein Text)").to_string();
                self.crash_reports.push((p.clone(), t));
            }
        }
        for ev in self.journal.values_mut() {
            ev.sort_by_key(|e| e.at_ms);
        }
        // Neueste zuerst: generatedMs, sonst Stempel im Namen.
        self.startup_reports.sort_by(|(sa, a), (sb, b)| {
            let ka = (get_i64(a, "generatedMs").unwrap_or(0), sa.clone());
            let kb = (get_i64(b, "generatedMs").unwrap_or(0), sb.clone());
            kb.cmp(&ka)
        });
        self.crash_reports.sort_by(|a, b| b.0.cmp(&a.0));

        if let Some(t) = self.text("logs/system.log") {
            self.log = parse_log(t);
        }
        if let Some(t) = self.text("audit.jsonl") {
            self.audit = parse_audit(t);
        }
        if let Some(t) = self.text("updater/updater.log") {
            self.updater_log = t
                .lines()
                .map(str::to_string)
                .filter(|l| !l.is_empty())
                .collect();
        }
    }

    fn parse_jsonl_events(&mut self, path: &str, area: &str) -> Vec<Event> {
        let Some(t) = self.text(path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut bad = 0usize;
        for line in t.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(line)
                .ok()
                .and_then(|v| Event::from_value(&v, area))
            {
                Some(e) => out.push(e),
                None => bad += 1,
            }
        }
        if bad > 0 {
            self.problems
                .push(format!("{path}: {bad} Zeilen nicht lesbar"));
        }
        out
    }

    pub fn all_events(&self) -> impl Iterator<Item = &Event> {
        self.journal.values().flatten()
    }

    pub fn events(&self, area: &str) -> &[Event] {
        self.journal.get(area).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn system(&self) -> Option<&Value> {
        self.summary.as_ref().and_then(|s| get(s, "system"))
    }

    pub fn generated_ms(&self) -> Option<i64> {
        self.manifest
            .as_ref()
            .and_then(|m| get_i64(m, "generatedMs"))
    }

    pub fn node_name(&self) -> String {
        let from = |v: &Option<Value>| v.as_ref().and_then(|v| get_str(v, "nodeName"));
        from(&self.manifest)
            .or_else(|| from(&self.summary))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "(unbenannte Node)".into())
    }

    pub fn version(&self) -> Option<String> {
        let from = |v: &Option<Value>| v.as_ref().and_then(|v| get_str(v, "version"));
        from(&self.manifest).or_else(|| from(&self.summary))
    }

    pub fn file_text(&self, path: &str) -> Option<&str> {
        self.text(path)
    }
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c2 in chars.by_ref() {
                    if c2.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Eine tracing-fmt-Zeile zerlegen, None = Fortsetzungszeile.
fn parse_log_head(line: &str) -> Option<LogLine> {
    let mut parts = line.split_whitespace();
    let ts = parts.next()?;
    if !(ts.len() >= 19 && ts.as_bytes()[0].is_ascii_digit() && ts.contains('T')) {
        return None;
    }
    let lvl = Level::parse(parts.next()?)?;
    let after_lvl = line
        .find(lvl.as_str())
        .map(|i| &line[i + lvl.as_str().len()..])?
        .trim_start();
    let (target, message) = match after_lvl.find(": ") {
        Some(i) if !after_lvl[..i].contains(' ') => {
            (after_lvl[..i].to_string(), after_lvl[i + 2..].to_string())
        }
        _ => match after_lvl.strip_suffix(':') {
            Some(t) if !t.contains(' ') => (t.to_string(), String::new()),
            _ => (String::new(), after_lvl.to_string()),
        },
    };
    Some(LogLine {
        ts: ts.to_string(),
        level: Some(lvl),
        target,
        message,
    })
}

pub fn parse_log(text: &str) -> Vec<LogLine> {
    let mut out: Vec<LogLine> = Vec::new();
    for raw in text.lines() {
        let line = strip_ansi(raw);
        if line.trim().is_empty() {
            continue;
        }
        match parse_log_head(&line) {
            Some(l) => out.push(l),
            None => match out.last_mut() {
                Some(prev) if prev.level.is_some() => {
                    prev.message.push('\n');
                    prev.message.push_str(&line);
                }
                _ => out.push(LogLine {
                    ts: String::new(),
                    level: None,
                    target: String::new(),
                    message: line,
                }),
            },
        }
    }
    out
}

fn parse_audit(text: &str) -> Vec<AuditEntry> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .filter(Value::is_object)
        .map(|v| AuditEntry {
            time: get_str(&v, "time").unwrap_or_default(),
            actor: get_str(&v, "actor").unwrap_or_default(),
            action: get_str(&v, "action").unwrap_or_default(),
            target: get_str(&v, "target").unwrap_or_default(),
            success: get_str(&v, "outcome").as_deref() != Some("failure"),
            detail: get_str(&v, "detail").unwrap_or_default(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_parsing() {
        let t = "2026-12-05T14:03:11.123456Z  INFO justdns_web::ha: hallo key=1\n\
                 2026-12-05T14:03:12.000000Z ERROR justdns_dns::server: kaputt\n\
                 Fortsetzung hier\n\
                 \u{1b}[2m2026-12-05T14:03:13.000000Z\u{1b}[0m  WARN x: y";
        let l = parse_log(t);
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].target, "justdns_web::ha");
        assert_eq!(l[0].message, "hallo key=1");
        assert_eq!(l[1].level, Some(Level::Error));
        assert!(l[1].message.contains("Fortsetzung"));
        assert_eq!(l[2].level, Some(Level::Warn));
    }

    #[test]
    fn garbage_zip_is_error_not_panic() {
        assert!(Bundle::from_zip_bytes("x", b"not a zip").is_err());
    }

    #[test]
    fn event_defaults() {
        let v: Value =
            serde_json::from_str(r#"{"atMs":5,"action":"x","outcome":"weird","future":1}"#)
                .unwrap();
        let e = Event::from_value(&v, "dns").unwrap();
        assert_eq!(e.area, "dns");
        assert_eq!(e.count, 1);
        assert_eq!(e.outcome, Outcome::Info);
    }
}
