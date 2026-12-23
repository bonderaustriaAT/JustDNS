//! Download des Abfrage-Protokolls als TXT, CSV oder JSON Lines, optional gzip.
//! Liest seitenweise aus DuckDB und streamt, nie der ganze Zeitraum im RAM.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, TimeZone as _, Utc};
use chrono_tz::Tz;
use flate2::Compression;
use flate2::write::GzEncoder;
use justdns_audit::AuditEntry;
use justdns_clients::ClientResolver;
use justdns_lists::ListStore;
use justdns_store::{
    PhishingFilter, QueryEvent, QueryFilter, QuerySource, QueryTransport, ReasonCategory, Store,
};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tracing::warn;

use crate::{
    AppState, Identity, parse_exclude_domains, parse_phishing, parse_sources, parse_transports,
    ptr_name_for, record, resolve_client_filter,
};

/// Laengster Zeitraum in Minuten (24 h).
pub(crate) const MAX_MINUTES: u32 = 24 * 60;
/// Hoechstzahl Zeilen je Download.
pub(crate) const MAX_ROWS: usize = 1_000_000;
const DEFAULT_MINUTES: u32 = 60;
const PAGE_ROWS: usize = 5_000;
/// Erstes Lesefenster je Seite, waechst bei duennen Daten.
const FIRST_SPAN_MS: i64 = 5 * 60_000;
/// Liest der Client so lange nicht weiter, wird abgebrochen.
const SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
/// Gesamtdauer eines Exports.
const MAX_DURATION: std::time::Duration = std::time::Duration::from_secs(30 * 60);
/// Exporte je Benutzer im Fenster.
pub(crate) const RATE_MAX: usize = 20;
const RATE_WINDOW: std::time::Duration = std::time::Duration::from_secs(10 * 60);
const CHUNK_BYTES: usize = 64 * 1024;
const QUEUED_CHUNKS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Txt,
    Csv,
    Jsonl,
}

impl Format {
    fn parse(raw: Option<&str>) -> Option<Self> {
        match raw.map(str::trim).unwrap_or("txt") {
            "txt" => Some(Self::Txt),
            "csv" => Some(Self::Csv),
            "jsonl" => Some(Self::Jsonl),
            _ => None,
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Txt => "txt",
            Self::Csv => "csv",
            Self::Jsonl => "jsonl",
        }
    }

    fn content_type(self) -> &'static str {
        match self {
            Self::Txt => "text/plain; charset=utf-8",
            Self::Csv => "text/csv; charset=utf-8",
            Self::Jsonl => "application/x-ndjson",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lang {
    De,
    En,
}

impl Lang {
    fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("en") => Self::En,
            _ => Self::De,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExportParams {
    minutes: Option<u32>,
    format: Option<String>,
    gzip: Option<bool>,
    lang: Option<String>,
    /// CSV: `semicolon` oder `comma`; Standard je Sprache.
    delimiter: Option<String>,
    source: Option<String>,
    /// Comma-separated transport labels (`plain`, `dot`, `doh`), OR-matched.
    transport: Option<String>,
    q: Option<String>,
    device: Option<String>,
    group: Option<String>,
    origin: Option<String>,
    record_type: Option<u16>,
    response_code: Option<u16>,
    resolver: Option<String>,
    phishing: Option<String>,
    block_list: Option<String>,
    /// Comma-separated domains to hide from results (suffix match).
    exclude_domains: Option<String>,
}

/// Belegt den einen Export-Platz, frei bei Drop.
struct BusyGuard(Arc<AtomicBool>);

impl BusyGuard {
    fn acquire(flag: &Arc<AtomicBool>) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self(flag.clone()))
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Zeilenformat: Sprache, Zeitzone, Trennzeichen.
pub(crate) struct Formatter {
    pub format: Format,
    pub lang: Lang,
    pub tz: Tz,
    pub delimiter: char,
}

/// Eine Zeile mit allem, was aus Geraeteliste und Roster aufgeloest wurde.
pub(crate) struct Line<'a> {
    pub event: &'a QueryEvent,
    pub device: Option<&'a str>,
    pub node: &'a str,
    pub origin: &'a str,
    pub list_label: Option<&'a str>,
}

/// Kopfangaben fuer TXT.
pub(crate) struct Meta {
    pub start_ms: i64,
    pub end_ms: i64,
    pub minutes: u32,
    pub filters: Vec<String>,
}

fn record_type_name(code: u16) -> Cow<'static, str> {
    let name = match code {
        1 => "A",
        2 => "NS",
        5 => "CNAME",
        6 => "SOA",
        12 => "PTR",
        15 => "MX",
        16 => "TXT",
        28 => "AAAA",
        33 => "SRV",
        64 => "SVCB",
        65 => "HTTPS",
        _ => return Cow::Owned(format!("TYPE{code}")),
    };
    Cow::Borrowed(name)
}

fn response_code_name(code: u16) -> Cow<'static, str> {
    let name = match code {
        0 => "NOERROR",
        1 => "FORMERR",
        2 => "SERVFAIL",
        3 => "NXDOMAIN",
        4 => "NOTIMP",
        5 => "REFUSED",
        _ => return Cow::Owned(format!("RCODE{code}")),
    };
    Cow::Borrowed(name)
}

fn decision_label(source: QuerySource, lang: Lang) -> &'static str {
    match (source, lang) {
        (QuerySource::Blocked, Lang::De) => "Geblockt",
        (QuerySource::Blocked, Lang::En) => "Blocked",
        (QuerySource::Upstream, Lang::De) => "Erlaubt",
        (QuerySource::Upstream, Lang::En) => "Allowed",
        (QuerySource::Local, Lang::De) => "Lokal",
        (QuerySource::Local, Lang::En) => "Local",
        (QuerySource::Cache, _) => "Cache",
        (QuerySource::Rewrite, _) => "Rewrite",
    }
}

fn reason_label(reason: ReasonCategory, lang: Lang) -> &'static str {
    match (reason, lang) {
        (ReasonCategory::Blocklist, Lang::De) => "Blockliste",
        (ReasonCategory::Blocklist, Lang::En) => "Block list",
        (ReasonCategory::Phishing, _) => "Phishing",
        (ReasonCategory::ThreatIp, Lang::De) => "Threat-IP",
        (ReasonCategory::ThreatIp, Lang::En) => "Threat IP",
        (ReasonCategory::Warning, Lang::De) => "Warnung",
        (ReasonCategory::Warning, Lang::En) => "Warning",
        (ReasonCategory::GeoBlock, _) => "JustGeo",
    }
}

/// Steuerzeichen als `\xNN`, damit kein Name eine Zeile bricht oder faelscht.
fn clean(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_unsafe) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        if is_unsafe(c) {
            let _ = write!(out, "\\x{:02x}", u32::from(c));
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

/// Steuer- und Richtungszeichen.
fn is_unsafe(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

/// Name ohne Schlusspunkt, wie in der Tabelle.
fn display_name(name: &str) -> &str {
    name.strip_suffix('.').unwrap_or(name)
}

impl Formatter {
    pub(crate) fn time(&self, at_ms: i64) -> String {
        match Utc.timestamp_millis_opt(at_ms).single() {
            Some(at) => at
                .with_timezone(&self.tz)
                .format("%Y-%m-%dT%H:%M:%S%.3f%:z")
                .to_string(),
            None => at_ms.to_string(),
        }
    }

    fn time_short(&self, at_ms: i64) -> String {
        match Utc.timestamp_millis_opt(at_ms).single() {
            Some(at) => at
                .with_timezone(&self.tz)
                .format("%Y-%m-%dT%H:%M:%S%:z")
                .to_string(),
            None => at_ms.to_string(),
        }
    }

    /// Kopf: CSV Spaltenzeile mit BOM, TXT Kommentarzeilen, JSONL nichts.
    pub(crate) fn header(&self, out: &mut String, meta: &Meta) {
        match self.format {
            Format::Jsonl => {}
            Format::Csv => {
                out.push('\u{FEFF}');
                let columns: &[&str] = match self.lang {
                    Lang::De => &[
                        "Zeit",
                        "Gerät",
                        "IP",
                        "Domain",
                        "Typ",
                        "Transport",
                        "Entscheidung",
                        "Grund",
                        "Liste",
                        "Antwort",
                        "Antwort-IPs",
                        "Upstream",
                        "Node",
                        "Dauer (ms)",
                    ],
                    Lang::En => &[
                        "Time",
                        "Device",
                        "IP",
                        "Domain",
                        "Type",
                        "Transport",
                        "Decision",
                        "Reason",
                        "List",
                        "Response",
                        "Answer IPs",
                        "Upstream",
                        "Node",
                        "Duration (ms)",
                    ],
                };
                for (index, column) in columns.iter().enumerate() {
                    if index > 0 {
                        out.push(self.delimiter);
                    }
                    self.csv_field(out, column);
                }
                out.push_str("\r\n");
            }
            Format::Txt => {
                let start = self.time_short(meta.start_ms);
                let end = self.time_short(meta.end_ms);
                let filters = if meta.filters.is_empty() {
                    match self.lang {
                        Lang::De => "keine".to_owned(),
                        Lang::En => "none".to_owned(),
                    }
                } else {
                    meta.filters
                        .iter()
                        .map(|filter| clean(filter).into_owned())
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                match self.lang {
                    Lang::De => {
                        out.push_str("# JustDNS Protokoll\n");
                        let _ = writeln!(
                            out,
                            "# Zeitraum: {start} bis {end} ({} Minuten)",
                            meta.minutes
                        );
                        let _ = writeln!(out, "# Filter: {filters}");
                        out.push_str("# Reihenfolge: neueste zuerst\n");
                    }
                    Lang::En => {
                        out.push_str("# JustDNS query log\n");
                        let _ =
                            writeln!(out, "# Period: {start} to {end} ({} minutes)", meta.minutes);
                        let _ = writeln!(out, "# Filters: {filters}");
                        out.push_str("# Order: newest first\n");
                    }
                }
                out.push('\n');
            }
        }
    }

    /// Fuss: nur TXT, mit Anzahl und Hinweis auf die Obergrenze.
    pub(crate) fn footer(&self, out: &mut String, rows: usize, truncated: bool) {
        if self.format != Format::Txt {
            return;
        }
        out.push('\n');
        match self.lang {
            Lang::De => {
                let _ = writeln!(out, "# {rows} Anfragen");
                if truncated {
                    let _ = writeln!(
                        out,
                        "# Obergrenze von {MAX_ROWS} Zeilen erreicht, ältere Anfragen fehlen"
                    );
                }
            }
            Lang::En => {
                let _ = writeln!(out, "# {rows} queries");
                if truncated {
                    let _ = writeln!(
                        out,
                        "# Limit of {MAX_ROWS} rows reached, older queries are missing"
                    );
                }
            }
        }
    }

    /// Ein CSV-Feld: Anfuehrungszeichen bei Bedarf, Formel-Start entschaerft.
    fn csv_field(&self, out: &mut String, text: &str) {
        let text = clean(text);
        let formula = text.starts_with(['=', '+', '-', '@']);
        let quote = formula
            || text.contains(self.delimiter)
            || text.contains('"')
            || text.starts_with(' ')
            || text.ends_with(' ');
        if !quote {
            out.push_str(&text);
            return;
        }
        out.push('"');
        if formula {
            out.push('\'');
        }
        for c in text.chars() {
            if c == '"' {
                out.push_str("\"\"");
            } else {
                out.push(c);
            }
        }
        out.push('"');
    }

    pub(crate) fn row(&self, out: &mut String, line: &Line<'_>) {
        match self.format {
            Format::Txt => self.row_txt(out, line),
            Format::Csv => self.row_csv(out, line),
            Format::Jsonl => self.row_jsonl(out, line),
        }
    }

    fn row_txt(&self, out: &mut String, line: &Line<'_>) {
        let event = line.event;
        let time = self.time(event.at_ms);
        let decision = decision_label(event.source, self.lang);
        let rtype = record_type_name(event.record_type);
        let domain = clean(display_name(&event.name));
        let _ = write!(out, "{time}  {decision:<8}  {rtype:<6} {domain}  ");
        match line.device {
            Some(name) => {
                let _ = write!(out, "{} ({})", clean(name), event.client);
            }
            None => {
                let _ = write!(out, "{}", event.client);
            }
        }
        let _ = write!(
            out,
            "  {}  {} ms",
            response_code_name(event.response_code),
            event.duration_ms
        );
        // Nur verschluesselte Wege, wie das Tag in der Zeile.
        if matches!(
            event.transport,
            Some(QueryTransport::Dot | QueryTransport::Doh)
        ) {
            let _ = write!(out, "  {}", transport_label(event.transport));
        }
        if !line.node.is_empty() {
            let _ = write!(out, "  Node {}", clean(line.node));
        }
        let (reason_word, list_word, ips_word) = match self.lang {
            Lang::De => ("Grund", "Liste", "Antwort"),
            Lang::En => ("Reason", "List", "Answer"),
        };
        if let Some(reason) = event.reason {
            let _ = write!(out, "  {reason_word}: {}", reason_label(reason, self.lang));
        }
        if let Some(label) = line.list_label {
            let _ = write!(out, "  {list_word}: {}", clean(label));
        }
        if !event.addresses.is_empty() {
            let _ = write!(out, "  {ips_word}: ");
            for (index, address) in event.addresses.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                let _ = write!(out, "{address}");
            }
        }
        out.push('\n');
    }

    fn row_csv(&self, out: &mut String, line: &Line<'_>) {
        let event = line.event;
        let ips = event
            .addresses
            .iter()
            .map(IpAddr::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        let fields: [Cow<'_, str>; 14] = [
            Cow::Owned(self.time(event.at_ms)),
            Cow::Borrowed(line.device.unwrap_or("")),
            Cow::Owned(event.client.to_string()),
            Cow::Borrowed(display_name(&event.name)),
            record_type_name(event.record_type),
            Cow::Borrowed(transport_label(event.transport)),
            Cow::Borrowed(decision_label(event.source, self.lang)),
            Cow::Borrowed(event.reason.map_or("", |r| reason_label(r, self.lang))),
            Cow::Borrowed(line.list_label.unwrap_or("")),
            response_code_name(event.response_code),
            Cow::Owned(ips),
            Cow::Borrowed(event.resolver.as_deref().unwrap_or("")),
            Cow::Borrowed(line.node),
            Cow::Owned(event.duration_ms.to_string()),
        ];
        for (index, field) in fields.iter().enumerate() {
            if index > 0 {
                out.push(self.delimiter);
            }
            self.csv_field(out, field);
        }
        out.push_str("\r\n");
    }

    fn row_jsonl(&self, out: &mut String, line: &Line<'_>) {
        let event = line.event;
        let phishing = event.phishing.as_ref().map(|flag| flag.label());
        let row = JsonRow {
            time: self.time(event.at_ms),
            at_ms: event.at_ms,
            client: event.client,
            device: line.device,
            domain: display_name(&event.name),
            record_type: record_type_name(event.record_type),
            type_num: event.record_type,
            transport: event.transport.map(QueryTransport::label),
            decision: event.source.label(),
            reason: event.reason.map(ReasonCategory::label),
            list: line.list_label,
            list_id: event.block_list.as_deref(),
            block_reason: event.block_reason.as_deref(),
            phishing: phishing.as_deref(),
            rcode: response_code_name(event.response_code),
            rcode_num: event.response_code,
            answers: &event.addresses,
            resolver: event.resolver.as_deref(),
            dnssec: event.dnssec.map(|status| status.label()),
            node: line.node,
            origin: line.origin,
            duration_ms: event.duration_ms,
        };
        if let Ok(json) = serde_json::to_string(&row) {
            out.push_str(&json);
            out.push('\n');
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JsonRow<'a> {
    time: String,
    at_ms: i64,
    client: IpAddr,
    #[serde(skip_serializing_if = "Option::is_none")]
    device: Option<&'a str>,
    domain: &'a str,
    #[serde(rename = "type")]
    record_type: Cow<'static, str>,
    type_num: u16,
    decision: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    list: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    list_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    block_reason: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    phishing: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transport: Option<&'static str>,
    rcode: Cow<'static, str>,
    rcode_num: u16,
    answers: &'a [IpAddr],
    #[serde(skip_serializing_if = "Option::is_none")]
    resolver: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dnssec: Option<&'static str>,
    node: &'a str,
    origin: &'a str,
    duration_ms: u32,
}

/// Wire label for the transport a query came in on; empty for an older row that
/// carries none. Not translated: DoT and DoH are the protocol names.
fn transport_label(transport: Option<QueryTransport>) -> &'static str {
    match transport {
        Some(QueryTransport::Plain) => "DNS",
        Some(QueryTransport::Dot) => "DoT",
        Some(QueryTransport::Doh) => "DoH",
        None => "",
    }
}

/// Ausgabe, roh oder gzip; liefert fertige Bytes stueckweise ab.
enum Sink {
    Plain(Vec<u8>),
    Gzip(Box<GzEncoder<Vec<u8>>>),
}

impl Sink {
    fn new(gzip: bool) -> Self {
        if gzip {
            Self::Gzip(Box::new(GzEncoder::new(Vec::new(), Compression::fast())))
        } else {
            Self::Plain(Vec::new())
        }
    }

    fn write(&mut self, data: &[u8]) {
        match self {
            Self::Plain(buf) => buf.extend_from_slice(data),
            // Vec als Ziel scheitert nicht.
            Self::Gzip(encoder) => {
                let _ = encoder.write_all(data);
            }
        }
    }

    fn take(&mut self) -> Option<Bytes> {
        let buf = match self {
            Self::Plain(buf) => buf,
            Self::Gzip(encoder) => encoder.get_mut(),
        };
        (!buf.is_empty()).then(|| Bytes::from(std::mem::take(buf)))
    }

    fn finish(self) -> Bytes {
        match self {
            Self::Plain(buf) => Bytes::from(buf),
            Self::Gzip(encoder) => Bytes::from(encoder.finish().unwrap_or_default()),
        }
    }
}

type Chunk = Result<Bytes, std::io::Error>;

/// Empfaenger als Body-Stream.
struct ChunkStream(mpsc::Receiver<Chunk>);

impl futures_core::Stream for ChunkStream {
    type Item = Chunk;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Chunk>> {
        self.get_mut().0.poll_recv(cx)
    }
}

/// Alles fuer den Lauf auf dem Blocking-Thread.
pub(crate) struct Job {
    pub store: Store,
    pub filter: QueryFilter,
    pub formatter: Formatter,
    pub meta: Meta,
    pub gzip: bool,
    pub max_rows: usize,
    pub page_rows: usize,
    pub first_span_ms: i64,
    pub resolver: ClientResolver,
    pub forwarder: Option<Arc<justdns_dns::forward::Forwarder>>,
    pub nodes: HashMap<String, String>,
    /// Listen-ID → Anzeigename (Subscription-Name oder URL).
    pub list_names: HashMap<String, String>,
}

impl Job {
    fn node_label<'a>(&'a self, origin: &'a str) -> &'a str {
        match self.nodes.get(origin) {
            Some(label) => label,
            None => origin.get(..8).unwrap_or(origin),
        }
    }

    fn list_label<'a>(&'a self, key: &'a str) -> &'a str {
        match self.list_names.get(key) {
            Some(name) => name,
            None => key,
        }
    }
}

/// Senden mit Zeitlimit; `false` wenn der Client weg ist, nicht liest oder
/// die Gesamtdauer um ist.
fn send(tx: &mpsc::Sender<Chunk>, chunk: Chunk, deadline: std::time::Instant) -> bool {
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    if left.is_zero() {
        return false;
    }
    let handle = tokio::runtime::Handle::current();
    matches!(
        handle.block_on(tokio::time::timeout(SEND_TIMEOUT.min(left), tx.send(chunk))),
        Ok(Ok(()))
    )
}

/// Seitenweise lesen, formatieren, in Stuecken senden. Jede Seite liest nur
/// ein gleitendes Fenster unter dem Cursor, das bei zu wenig Zeilen waechst.
/// Bricht ab, sobald der Empfaenger weg ist oder zu lange nicht liest.
pub(crate) fn run(mut job: Job, tx: &mpsc::Sender<Chunk>) {
    let mut sink = Sink::new(job.gzip);
    let mut text = String::with_capacity(CHUNK_BYTES + 4096);
    job.formatter.header(&mut text, &job.meta);
    let mut written = 0usize;
    let mut truncated = false;
    let mut filter = std::mem::take(&mut job.filter);
    let floor = filter.start_ms.unwrap_or(i64::MIN);
    let mut upper = filter.end_ms.unwrap_or(i64::MAX);
    let mut span = job.first_span_ms.max(1);
    let deadline = std::time::Instant::now() + MAX_DURATION;
    loop {
        let limit = job.page_rows.min(job.max_rows + 1 - written);
        filter.limit = limit;
        let window_start = upper.saturating_sub(span).max(floor);
        filter.start_ms = Some(window_start);
        let (rows, _) = match job.store.history(&filter) {
            Ok(page) => page,
            Err(error) => {
                warn!(%error, "query log export read failed");
                let _ = send(
                    tx,
                    Err(std::io::Error::other("query log read failed")),
                    deadline,
                );
                return;
            }
        };
        for row in &rows {
            if written == job.max_rows {
                truncated = true;
                break;
            }
            let device_owned;
            let device = match job.resolver.name_for(row.event.client) {
                Some(name) => Some(name),
                None => {
                    device_owned = job
                        .forwarder
                        .as_deref()
                        .and_then(|fwd| ptr_name_for(fwd, &None, row.event.client));
                    device_owned.as_deref()
                }
            };
            let resolved_list = row
                .event
                .block_list
                .as_deref()
                .map(|key| job.list_label(key));
            let line = Line {
                event: &row.event,
                device,
                node: job.node_label(&row.origin),
                origin: &row.origin,
                list_label: resolved_list,
            };
            job.formatter.row(&mut text, &line);
            written += 1;
            if text.len() >= CHUNK_BYTES {
                sink.write(text.as_bytes());
                text.clear();
                if let Some(bytes) = sink.take()
                    && !send(tx, Ok(bytes), deadline)
                {
                    return;
                }
            }
        }
        if truncated {
            break;
        }
        if let Some(last) = rows.last() {
            filter.before = Some((last.event.at_ms, last.rowid));
            upper = last.event.at_ms;
        }
        if rows.len() == limit {
            continue;
        }
        // Fenster nicht voll: am Boden fertig, sonst Fenster vergroessern.
        if window_start <= floor {
            break;
        }
        if rows.is_empty() {
            upper = window_start;
            filter.before = Some((window_start, i64::MAX));
        }
        span = span.saturating_mul(4);
    }
    job.formatter.footer(&mut text, written, truncated);
    sink.write(text.as_bytes());
    let rest = sink.finish();
    if !rest.is_empty() {
        let _ = send(tx, Ok(rest), deadline);
    }
}

fn filename(formatter: &Formatter, start_ms: i64, end_ms: i64, gzip: bool) -> String {
    let stamp = |ms: i64| -> String {
        Utc.timestamp_millis_opt(ms)
            .single()
            .map(|at: DateTime<Utc>| {
                at.with_timezone(&formatter.tz)
                    .format("%Y%m%d-%H%M")
                    .to_string()
            })
            .unwrap_or_else(|| ms.to_string())
    };
    format!(
        "justdns-log_{}_{}.{}{}",
        stamp(start_ms),
        stamp(end_ms),
        formatter.format.extension(),
        if gzip { ".gz" } else { "" }
    )
}

fn trimmed(value: Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// Drosselung je Benutzer: zaehlt den Start, `false` ueber dem Limit.
fn allow_start(state: &AppState, username: &str) -> bool {
    let now = std::time::Instant::now();
    let mut starts = state
        .export_starts
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    starts.retain(|_, times| {
        times.retain(|at| now.duration_since(*at) < RATE_WINDOW);
        !times.is_empty()
    });
    let times = starts.entry(username.to_owned()).or_default();
    if times.len() >= RATE_MAX {
        return false;
    }
    times.push(now);
    true
}

fn bad_request(message: &str) -> Response {
    (StatusCode::BAD_REQUEST, message.to_owned()).into_response()
}

/// `GET /api/queries/export`: Protokoll eines Zeitraums als Download.
pub(crate) async fn export(
    State(state): State<AppState>,
    State(forwarder): State<Arc<justdns_dns::forward::Forwarder>>,
    State(list_store): State<ListStore>,
    identity: Identity,
    via_token: Option<axum::Extension<crate::ViaToken>>,
    Query(params): Query<ExportParams>,
) -> Response {
    let minutes = params.minutes.unwrap_or(DEFAULT_MINUTES);
    if minutes == 0 || minutes > MAX_MINUTES {
        return bad_request("minutes must be between 1 and 1440");
    }
    let Some(format) = Format::parse(params.format.as_deref()) else {
        return bad_request("format must be txt, csv or jsonl");
    };
    let lang = Lang::parse(params.lang.as_deref());
    let delimiter = match params.delimiter.as_deref().map(str::trim) {
        Some("comma") => ',',
        Some("semicolon") => ';',
        Some(_) => return bad_request("delimiter must be semicolon or comma"),
        None if lang == Lang::En => ',',
        None => ';',
    };
    let gzip = params.gzip.unwrap_or(false);

    if !allow_start(&state, &identity.username) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            format!("at most {RATE_MAX} log exports per 10 minutes"),
        )
            .into_response();
    }
    let Some(guard) = BusyGuard::acquire(&state.export_busy) else {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "another log export is running".to_owned(),
        )
            .into_response();
    };

    let end_ms = Utc::now().timestamp_millis();
    let start_ms = end_ms - i64::from(minutes) * 60_000;

    let mut filters = Vec::new();
    let q = trimmed(params.q);
    if let Some(q) = &q {
        filters.push(format!("q=\"{q}\""));
    }
    let sources = parse_sources(params.source.as_deref());
    if !sources.is_empty() {
        let labels = sources
            .iter()
            .map(|source| source.label())
            .collect::<Vec<_>>()
            .join("|");
        filters.push(format!("source={labels}"));
    }
    let transports = parse_transports(params.transport.as_deref());
    if !transports.is_empty() {
        let labels = transports
            .iter()
            .map(|transport| transport.label())
            .collect::<Vec<_>>()
            .join("|");
        filters.push(format!("transport={labels}"));
    }
    let device = trimmed(params.device);
    let group = trimmed(params.group);
    if let Some(device) = &device {
        filters.push(format!("device={device}"));
    } else if let Some(group) = &group {
        filters.push(format!("group={group}"));
    }
    let origin = params.origin.map(|origin| origin.trim().to_owned());
    if let Some(origin) = &origin {
        filters.push(format!("node={origin}"));
    }
    if let Some(code) = params.record_type {
        filters.push(format!("type={}", record_type_name(code)));
    }
    if let Some(code) = params.response_code {
        filters.push(format!("rcode={}", response_code_name(code)));
    }
    let resolver = trimmed(params.resolver);
    if let Some(resolver) = &resolver {
        filters.push(format!("upstream={resolver}"));
    }
    let phishing = parse_phishing(params.phishing.as_deref());
    if let Some(phishing) = phishing {
        filters.push(format!(
            "phishing={}",
            match phishing {
                PhishingFilter::Any => "any",
                PhishingFilter::Warn => "warn",
                PhishingFilter::Block => "block",
            }
        ));
    }
    let block_list = trimmed(params.block_list);
    if let Some(key) = &block_list {
        filters.push(format!("list={key}"));
    }
    let exclude_domains = parse_exclude_domains(params.exclude_domains.as_deref());
    if !exclude_domains.is_empty() {
        filters.push(format!("exclude={}", exclude_domains.join(",")));
    }

    let clients = resolve_client_filter(&state.store, &state.clients, device, group).await;
    let filter = QueryFilter {
        before: None,
        start_ms: Some(start_ms),
        end_ms: Some(end_ms),
        sources,
        transports,
        record_type: params.record_type,
        response_code: params.response_code,
        resolver,
        origin,
        clients,
        needle: q,
        phishing,
        block_list,
        exclude_domains,
        limit: PAGE_ROWS,
    };

    let self_id = state.ha.node_id();
    let mut nodes: HashMap<String, String> = state
        .ha
        .roster()
        .into_iter()
        .map(|(id, member)| (id, crate::ha::host_label(&member.url)))
        .collect();
    let self_label = nodes.get(&self_id).cloned().unwrap_or_default();
    nodes.insert(String::new(), self_label);

    let formatter = Formatter {
        format,
        lang,
        tz: justdns_schedule::parse_tz(&state.config.get().timezone),
        delimiter,
    };
    let name = filename(&formatter, start_ms, end_ms, gzip);

    let detail = format!(
        "{minutes} min, {}{}{}{}",
        format.extension(),
        if gzip { ", gzip" } else { "" },
        via_token
            .map(|axum::Extension(crate::ViaToken(name))| format!(", API token \"{name}\""))
            .unwrap_or_default(),
        if filters.is_empty() {
            String::new()
        } else {
            format!(", {}", filters.join(" "))
        }
    );
    record(
        &state,
        AuditEntry::success(&identity.username, "queries.export").detail(detail),
    );

    let list_names = {
        let view = list_store.view();
        let own_label = match lang {
            Lang::De => "Eigene Blockliste",
            Lang::En => "Your block list",
        };
        let mut map = HashMap::with_capacity(view.subscriptions.len() + 1);
        map.insert("own".to_owned(), own_label.to_owned());
        for sub in &view.subscriptions {
            map.insert(sub.id.clone(), sub.name.clone());
        }
        map
    };

    let job = Job {
        store: state.store.clone(),
        filter,
        formatter,
        meta: Meta {
            start_ms,
            end_ms,
            minutes,
            filters,
        },
        gzip,
        max_rows: MAX_ROWS,
        page_rows: PAGE_ROWS,
        first_span_ms: FIRST_SPAN_MS,
        resolver: ClientResolver::new(state.clients.view()),
        forwarder: Some(forwarder),
        nodes,
        list_names,
    };
    let (tx, rx) = mpsc::channel(QUEUED_CHUNKS);
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        run(job, &tx);
    });

    let content_type = if gzip {
        "application/gzip"
    } else {
        format.content_type()
    };
    (
        [
            (header::CONTENT_TYPE, content_type.to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        ],
        Body::from_stream(ChunkStream(rx)),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(name: &str) -> QueryEvent {
        QueryEvent {
            transport: None,
            at_ms: 1_765_100_852_123,
            client: "192.168.20.21".parse().unwrap(),
            name: name.to_owned(),
            record_type: 28,
            response_code: 0,
            source: QuerySource::Blocked,
            duration_ms: 3,
            answers: 0,
            addresses: vec!["1.2.3.4".parse().unwrap(), "5.6.7.8".parse().unwrap()],
            resolver: None,
            dnssec: None,
            phishing: None,
            block_reason: None,
            block_list: Some("ads".to_owned()),
            reason: Some(ReasonCategory::Blocklist),
            trace: None,
        }
    }

    fn fmt(format: Format, lang: Lang) -> Formatter {
        Formatter {
            format,
            lang,
            tz: "Europe/Vienna".parse().unwrap(),
            delimiter: ';',
        }
    }

    fn line<'a>(event: &'a QueryEvent, device: Option<&'a str>) -> Line<'a> {
        Line {
            event,
            device,
            node: "192.168.20.5",
            origin: "",
            list_label: event.block_list.as_deref(),
        }
    }

    #[test]
    fn time_is_iso_8601_with_offset() {
        let f = fmt(Format::Txt, Lang::De);
        assert_eq!(f.time(1_765_100_852_123), "2025-12-07T10:47:32.123+01:00");
    }

    #[test]
    fn txt_row_is_one_readable_line() {
        let f = fmt(Format::Txt, Lang::De);
        let e = event("api.example.com.");
        let mut out = String::new();
        f.row(&mut out, &line(&e, Some("Laptop")));
        assert_eq!(
            out,
            "2025-12-07T10:47:32.123+01:00  Geblockt  AAAA   api.example.com  Laptop (192.168.20.21)  NOERROR  3 ms  Node 192.168.20.5  Grund: Blockliste  Liste: ads  Antwort: 1.2.3.4, 5.6.7.8\n"
        );
    }

    #[test]
    fn txt_escapes_control_characters() {
        let f = fmt(Format::Txt, Lang::En);
        let e = event("evil\nfake.line.");
        let mut out = String::new();
        f.row(&mut out, &line(&e, None));
        assert_eq!(out.matches('\n').count(), 1);
        assert!(out.contains("evil\\x0afake.line"));
        assert!(out.contains("Blocked"));
    }

    #[test]
    fn csv_quotes_and_neutralises_formulas() {
        let f = fmt(Format::Csv, Lang::De);
        let e = event("=cmd|calc.");
        let mut out = String::new();
        f.row(&mut out, &line(&e, Some("Küche; \"alt\"")));
        assert!(out.ends_with("\r\n"));
        assert!(out.contains(";\"Küche; \"\"alt\"\"\";"), "{out}");
        assert!(out.contains(";\"'=cmd|calc\";"), "{out}");
        assert!(out.contains(";1.2.3.4 5.6.7.8;"));
        assert!(out.ends_with(";192.168.20.5;3\r\n"));
    }

    #[test]
    fn csv_comma_delimiter_and_bom_header() {
        let mut f = fmt(Format::Csv, Lang::En);
        f.delimiter = ',';
        let mut out = String::new();
        let meta = Meta {
            start_ms: 0,
            end_ms: 0,
            minutes: 5,
            filters: Vec::new(),
        };
        f.header(&mut out, &meta);
        assert!(out.starts_with("\u{FEFF}Time,Device,IP,Domain,Type,Transport,Decision,"));
        let e = event("a,b.example.");
        let mut row = String::new();
        f.row(&mut row, &line(&e, None));
        assert!(row.contains(",\"a,b.example\","), "{row}");
    }

    #[test]
    fn jsonl_is_one_object_per_line() {
        let f = fmt(Format::Jsonl, Lang::De);
        let e = event("x\"y.example.");
        let mut out = String::new();
        f.row(&mut out, &line(&e, Some("Laptop")));
        assert_eq!(out.matches('\n').count(), 1);
        let value: serde_json::Value = serde_json::from_str(out.trim_end()).unwrap();
        assert_eq!(value["domain"], "x\"y.example");
        assert_eq!(value["decision"], "blocked");
        assert_eq!(value["type"], "AAAA");
        assert_eq!(value["reason"], "blocklist");
        assert_eq!(value["list"], "ads");
        assert_eq!(value["listId"], "ads");
        assert_eq!(value["device"], "Laptop");
        assert_eq!(value["node"], "192.168.20.5");
        assert_eq!(value["answers"][1], "5.6.7.8");
        assert_eq!(value["time"], "2025-12-07T10:47:32.123+01:00");
    }

    #[test]
    fn txt_header_and_footer() {
        let f = fmt(Format::Txt, Lang::De);
        let mut out = String::new();
        let meta = Meta {
            start_ms: 1_765_100_852_000 - 300_000,
            end_ms: 1_765_100_852_000,
            minutes: 5,
            filters: vec!["q=\"x\"".to_owned()],
        };
        f.header(&mut out, &meta);
        assert!(out.contains(
            "# Zeitraum: 2025-12-07T10:42:32+01:00 bis 2025-12-07T10:47:32+01:00 (5 Minuten)"
        ));
        assert!(out.contains("# Filter: q=\"x\""));
        let mut foot = String::new();
        f.footer(&mut foot, 7, true);
        assert!(foot.contains("# 7 Anfragen"));
        assert!(foot.contains("Obergrenze"));
        let mut none = String::new();
        fmt(Format::Csv, Lang::De).footer(&mut none, 7, true);
        assert!(none.is_empty());
    }

    #[test]
    fn filename_names_the_period() {
        let f = fmt(Format::Csv, Lang::De);
        assert_eq!(
            filename(&f, 1_765_100_852_000 - 3_600_000, 1_765_100_852_000, true),
            "justdns-log_20251207-0947_20251207-1047.csv.gz"
        );
    }

    #[tokio::test]
    async fn run_pages_and_stops_at_the_row_limit() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "justdns-export-run-{}-{nanos}.duckdb",
            std::process::id()
        ));
        let wal = path.with_extension("duckdb.wal");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&wal);
        {
            let (store, writer) = Store::open(&path, 100).unwrap();
            // Luecke zwischen n1 und n2: das Fenster muss wachsen.
            for (index, at_ms) in [1_000, 1_001, 5_000, 5_001, 5_002].into_iter().enumerate() {
                let mut e = event(&format!("n{index}.example."));
                e.at_ms = at_ms;
                store.record(e);
            }
            drop(store);
            writer.await.unwrap();
        }
        let (store, _writer) = Store::open(&path, 100).unwrap();
        let collect = |max_rows: usize, page_rows: usize| {
            let store = store.clone();
            async move {
                let job = Job {
                    store,
                    filter: QueryFilter {
                        start_ms: Some(0),
                        end_ms: Some(10_000),
                        ..QueryFilter::default()
                    },
                    formatter: fmt(Format::Txt, Lang::De),
                    meta: Meta {
                        start_ms: 0,
                        end_ms: 10_000,
                        minutes: 1,
                        filters: Vec::new(),
                    },
                    gzip: false,
                    max_rows,
                    page_rows,
                    first_span_ms: 1,
                    resolver: ClientResolver::new(Vec::new()),
                    forwarder: None,
                    nodes: HashMap::new(),
                    list_names: HashMap::new(),
                };
                let (tx, mut rx) = mpsc::channel(64);
                tokio::task::spawn_blocking(move || run(job, &tx))
                    .await
                    .unwrap();
                let mut text = String::new();
                while let Some(chunk) = rx.recv().await {
                    text.push_str(std::str::from_utf8(&chunk.unwrap()).unwrap());
                }
                text
            }
        };
        let limited = collect(2, 5_000).await;
        assert!(limited.contains("n4.example") && limited.contains("n3.example"));
        assert!(!limited.contains("n2.example"));
        assert!(limited.contains("# 2 Anfragen"));
        assert!(limited.contains("Obergrenze"));
        // Seiten zu 2 Zeilen, kleines Fenster: jede Zeile genau einmal, neueste zuerst.
        let all = collect(5, 2).await;
        assert!(all.contains("# 5 Anfragen"));
        assert!(!all.contains("Obergrenze"));
        let order: Vec<usize> = (0..5)
            .map(|index| all.find(&format!("n{index}.example")).unwrap())
            .collect();
        assert!(order.windows(2).all(|pair| pair[0] > pair[1]), "{all}");
        for index in 0..5 {
            assert_eq!(
                all.matches(&format!("n{index}.example")).count(),
                1,
                "{all}"
            );
        }
        let exact = collect(5, 5_000).await;
        assert!(exact.contains("# 5 Anfragen") && !exact.contains("Obergrenze"));
        drop(store);
        drop(_writer);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&wal);
    }

    #[test]
    fn bidi_controls_are_escaped() {
        assert_eq!(clean("a\u{202E}b\u{2028}c"), "a\\x202eb\\x2028c");
        assert_eq!(clean("plain.example"), "plain.example");
    }

    #[test]
    fn parse_rejects_unknown_format() {
        assert_eq!(Format::parse(None), Some(Format::Txt));
        assert_eq!(Format::parse(Some("jsonl")), Some(Format::Jsonl));
        assert_eq!(Format::parse(Some("xlsx")), None);
    }
}
