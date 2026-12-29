// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! JustZone: local zones the resolver answers itself.
//!
//! A zone (for example `home.example`) holds entries by label: `@` for the zone
//! name, `nas`, `*` for every subdomain, `*.apps` for every name under
//! `apps.home.example`. An entry answers with addresses (IPs and address objects)
//! or a CNAME. Exact entry before wildcard, longer wildcard before shorter, the
//! longest matching zone owns the name. A name in a zone without an entry is
//! passed on or answered NXDOMAIN, per zone.
//!
//! [`Zones`] is the live table the DNS pipeline reads per query, swapped
//! atomically. Persistence lives in the web crate.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use arc_swap::ArcSwap;
pub use justdns_rewrite::CertLink;
use justdns_rewrite::{normalise, valid_alias_name, valid_host};
use serde::{Deserialize, Serialize};

/// Highest TTL an entry or zone may set (one day).
pub const MAX_TTL: u32 = 86_400;
/// TTL of a new zone.
pub const DEFAULT_TTL: u32 = 60;
/// Most zones.
pub const MAX_ZONES: usize = 50;
/// Most entries over all zones.
pub const MAX_RECORDS: usize = 2_000;
/// Longest note.
pub const MAX_NOTE: usize = 200;
/// Most addresses or objects on one entry.
pub const MAX_TARGETS: usize = 32;

/// What a name in the zone without an entry gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unknown {
    /// Normal path: Conditional Forwarding, filters, upstream.
    #[default]
    Forward,
    /// NXDOMAIN.
    Nxdomain,
}

/// Entry type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecordKind {
    #[default]
    Address,
    Cname,
    /// Not answered here: normal path to the upstreams, also below a wildcard.
    Forward,
}

/// One zone as stored and shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Zone {
    /// Zone name, normalised.
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "default_ttl")]
    pub default_ttl: u32,
    #[serde(default)]
    pub unknown: Unknown,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub records: Vec<ZoneRecord>,
}

/// One entry of a zone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneRecord {
    /// `@`, `nas`, `*`, `*.apps`, relative to the zone.
    pub label: String,
    #[serde(default)]
    pub kind: RecordKind,
    #[serde(default)]
    pub ips: Vec<IpAddr>,
    /// Address objects of the rewrites.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// CNAME target.
    #[serde(default)]
    pub target: String,
    /// Empty = zone default.
    #[serde(default)]
    pub ttl: Option<u32>,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub note: String,
    /// Linked certificate.
    #[serde(flatten)]
    pub cert: CertLink,
    /// Unix-ms when a query last matched this entry; `None` = never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<i64>,
}

fn yes() -> bool {
    true
}

fn default_ttl() -> u32 {
    DEFAULT_TTL
}

/// Why a zone set was refused. The text goes to the UI as is.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ZoneError {
    #[error("invalid zone name: {0}")]
    ZoneName(String),
    #[error("zone {0} is reserved")]
    Reserved(String),
    #[error("zone {0} exists twice")]
    DuplicateZone(String),
    #[error("too many zones (max {MAX_ZONES})")]
    TooManyZones,
    #[error("too many entries (max {MAX_RECORDS})")]
    TooManyRecords,
    #[error("TTL {0} out of range (0 to {MAX_TTL})")]
    Ttl(u32),
    #[error("note too long (max {MAX_NOTE} characters)")]
    Note,
    #[error("invalid name {label} in zone {zone}")]
    Label { zone: String, label: String },
    #[error("{0} exists twice")]
    DuplicateName(String),
    #[error("{0} needs at least one address or address object")]
    NoAddress(String),
    #[error("{0}: too many addresses (max {MAX_TARGETS})")]
    TooManyTargets(String),
    #[error("invalid address object {0}")]
    Alias(String),
    #[error("unknown address object {0}")]
    UnknownAlias(String),
    #[error("{0}: invalid CNAME target")]
    CnameTarget(String),
    #[error("{0}: a CNAME is not allowed on the zone name itself")]
    CnameApex(String),
    #[error("{0}: CNAME points at itself")]
    CnameSelf(String),
    #[error("CNAME loop at {0}")]
    CnameLoop(String),
    #[error("CNAME chain at {0} is longer than {MAX_CHAIN}")]
    ChainTooLong(String),
}

/// Zone names other modules own.
fn reserved(name: &str) -> bool {
    name == "justdns" || name.ends_with(".justdns")
}

/// Clean a label: lowercase, `@` for the zone name, a full name typed into the
/// label field is cut back to its relative part.
fn clean_label(zone: &str, raw: &str) -> Option<String> {
    let label = normalise(raw);
    if label.is_empty() || label == "@" || label == zone {
        return Some("@".to_owned());
    }
    let label = label
        .strip_suffix(&format!(".{zone}"))
        .map(str::to_owned)
        .unwrap_or(label);
    let rest = match label.strip_prefix('*') {
        Some("") => return Some(label),
        Some(rest) => rest.strip_prefix('.')?,
        None => label.as_str(),
    };
    if rest.contains('*') || !valid_host(rest) {
        return None;
    }
    Some(label)
}

/// Full owner name of `label` in `zone`.
pub fn full_name(zone: &str, label: &str) -> String {
    if label == "@" {
        zone.to_owned()
    } else {
        format!("{label}.{zone}")
    }
}

fn check_ttl(ttl: u32) -> Result<(), ZoneError> {
    if ttl > MAX_TTL {
        return Err(ZoneError::Ttl(ttl));
    }
    Ok(())
}

fn check_note(note: &str) -> Result<String, ZoneError> {
    let note = note.trim();
    if note.chars().count() > MAX_NOTE {
        return Err(ZoneError::Note);
    }
    Ok(note.to_owned())
}

/// Validate and normalise one zone. `aliases` are the known address objects.
pub fn clean_zone(zone: Zone, aliases: &HashSet<String>) -> Result<Zone, ZoneError> {
    let name = normalise(&zone.name);
    if !valid_host(&name) {
        return Err(ZoneError::ZoneName(zone.name));
    }
    if reserved(&name) {
        return Err(ZoneError::Reserved(name));
    }
    check_ttl(zone.default_ttl)?;
    let note = check_note(&zone.note)?;
    let mut seen = HashSet::new();
    let mut records = Vec::with_capacity(zone.records.len());
    for record in zone.records {
        let label = clean_label(&name, &record.label).ok_or_else(|| ZoneError::Label {
            zone: name.clone(),
            label: record.label.clone(),
        })?;
        let owner = full_name(&name, &label);
        if owner.len() > 253 {
            return Err(ZoneError::Label {
                zone: name.clone(),
                label: record.label,
            });
        }
        if !seen.insert(label.clone()) {
            return Err(ZoneError::DuplicateName(owner));
        }
        if let Some(ttl) = record.ttl {
            check_ttl(ttl)?;
        }
        let note = check_note(&record.note)?;
        let cleaned = match record.kind {
            RecordKind::Address => {
                let mut ips: Vec<IpAddr> = Vec::new();
                for ip in record.ips {
                    if !ips.contains(&ip) {
                        ips.push(ip);
                    }
                }
                let mut refs: Vec<String> = Vec::new();
                for alias in record.aliases {
                    let alias = normalise(&alias);
                    if !valid_alias_name(&alias) {
                        return Err(ZoneError::Alias(alias));
                    }
                    if !aliases.contains(&alias) {
                        return Err(ZoneError::UnknownAlias(alias));
                    }
                    if !refs.contains(&alias) {
                        refs.push(alias);
                    }
                }
                if ips.is_empty() && refs.is_empty() {
                    return Err(ZoneError::NoAddress(owner));
                }
                if ips.len() + refs.len() > MAX_TARGETS {
                    return Err(ZoneError::TooManyTargets(owner));
                }
                ZoneRecord {
                    label,
                    kind: RecordKind::Address,
                    ips,
                    aliases: refs,
                    target: String::new(),
                    ttl: record.ttl,
                    enabled: record.enabled,
                    note,
                    cert: record.cert.cleaned().unwrap_or_default(),
                    last_seen: record.last_seen,
                }
            }
            RecordKind::Cname => {
                if label == "@" {
                    return Err(ZoneError::CnameApex(owner));
                }
                let target = normalise(&record.target);
                if !valid_host(&target) {
                    return Err(ZoneError::CnameTarget(owner));
                }
                if target == owner {
                    return Err(ZoneError::CnameSelf(owner));
                }
                ZoneRecord {
                    label,
                    kind: RecordKind::Cname,
                    ips: Vec::new(),
                    aliases: Vec::new(),
                    target,
                    ttl: record.ttl,
                    enabled: record.enabled,
                    note,
                    cert: record.cert.cleaned().unwrap_or_default(),
                    last_seen: record.last_seen,
                }
            }
            RecordKind::Forward => ZoneRecord {
                label,
                kind: RecordKind::Forward,
                ips: Vec::new(),
                aliases: Vec::new(),
                target: String::new(),
                ttl: None,
                enabled: record.enabled,
                note,
                cert: Default::default(),
                last_seen: record.last_seen,
            },
        };
        records.push(cleaned);
    }
    Ok(Zone {
        name,
        enabled: zone.enabled,
        default_ttl: zone.default_ttl,
        unknown: zone.unknown,
        note,
        records,
    })
}

/// Validate a whole set: each zone, the limits, unique names, no CNAME loop.
/// Zones come back sorted by name.
pub fn clean_zones(zones: Vec<Zone>, aliases: &HashSet<String>) -> Result<Vec<Zone>, ZoneError> {
    if zones.len() > MAX_ZONES {
        return Err(ZoneError::TooManyZones);
    }
    let mut out = Vec::with_capacity(zones.len());
    let mut names = HashSet::new();
    let mut total = 0usize;
    for zone in zones {
        let zone = clean_zone(zone, aliases)?;
        if !names.insert(zone.name.clone()) {
            return Err(ZoneError::DuplicateZone(zone.name));
        }
        total += zone.records.len();
        if total > MAX_RECORDS {
            return Err(ZoneError::TooManyRecords);
        }
        out.push(zone);
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    check_loops(&out)?;
    Ok(out)
}

/// Follow every CNAME through the compiled set; a chain that comes back to a
/// name it passed is a loop. Disabled zones and entries count too, so switching
/// one on never creates a loop.
fn check_loops(zones: &[Zone]) -> Result<(), ZoneError> {
    // Both views: with everything on, and as live now (a disabled entry can
    // uncover a wildcard that closes a loop).
    for table in [Table::build(zones, true), Table::build(zones, false)] {
        for zone in zones {
            for record in &zone.records {
                if record.kind != RecordKind::Cname {
                    continue;
                }
                let start = full_name(&zone.name, &record.label);
                let mut seen: HashSet<String> = HashSet::from([start.clone()]);
                let mut target = record.target.clone();
                let mut steps = 1;
                while let Some(Lookup::Entry(hit)) = table.lookup(&target) {
                    let Answer::Cname(next) = &hit.answer else {
                        break;
                    };
                    if !seen.insert(target.clone()) {
                        return Err(ZoneError::CnameLoop(start));
                    }
                    steps += 1;
                    if steps > MAX_CHAIN {
                        return Err(ZoneError::ChainTooLong(start));
                    }
                    target = next.clone();
                }
            }
        }
    }
    Ok(())
}

/// Longest CNAME chain the resolver follows.
pub const MAX_CHAIN: usize = 8;

/// What an entry answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Address {
        ips: Vec<IpAddr>,
        aliases: Vec<String>,
    },
    Cname(String),
    /// Pass on: the normal path answers, the zone stays out.
    Forward,
}

/// A matched entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// The zone that owns the name.
    pub zone: Arc<str>,
    /// The entry's owner name, `*.apps.home.example` for a wildcard.
    pub owner: Arc<str>,
    /// The record label (`@`, `nas`, `*`, `*.apps`).
    pub label: Arc<str>,
    pub ttl: u32,
    pub answer: Answer,
}

/// Result of a lookup for a name inside a zone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Entry(Arc<Hit>),
    /// No entry, the zone answers NXDOMAIN.
    NxDomain(Arc<str>),
    /// The zone name or a name between it and an entry: exists, no data.
    NoData(Arc<str>),
}

#[derive(Debug, Default)]
struct CompiledZone {
    name: Arc<str>,
    unknown: Unknown,
    exact: HashMap<String, Arc<Hit>>,
    /// Base of the wildcard (`apps.home.example` for `*.apps`) to entry.
    wild: HashMap<String, Arc<Hit>>,
    /// Zone name and every name above an entry (empty non-terminals).
    between: HashSet<String>,
}

#[derive(Debug, Default)]
struct Table {
    zones: HashMap<String, CompiledZone>,
}

impl Table {
    /// `all` compiles disabled zones and entries too (loop check).
    fn build(zones: &[Zone], all: bool) -> Self {
        let mut table = Table::default();
        for zone in zones.iter().filter(|zone| all || zone.enabled) {
            let name: Arc<str> = Arc::from(zone.name.as_str());
            let mut compiled = CompiledZone {
                name: name.clone(),
                unknown: zone.unknown,
                ..CompiledZone::default()
            };
            for record in zone.records.iter().filter(|r| all || r.enabled) {
                let owner = full_name(&zone.name, &record.label);
                let answer = match record.kind {
                    RecordKind::Address => Answer::Address {
                        ips: record.ips.clone(),
                        aliases: record.aliases.clone(),
                    },
                    RecordKind::Cname => Answer::Cname(record.target.clone()),
                    RecordKind::Forward => Answer::Forward,
                };
                let hit = Arc::new(Hit {
                    zone: name.clone(),
                    owner: Arc::from(owner.as_str()),
                    label: Arc::from(record.label.as_str()),
                    ttl: record.ttl.unwrap_or(zone.default_ttl),
                    answer,
                });
                // Names above the entry exist (RFC 8020: no NXDOMAIN there).
                let mut up = owner.as_str();
                while up.len() > zone.name.len() {
                    let Some(dot) = up.find('.') else { break };
                    up = &up[dot + 1..];
                    compiled.between.insert(up.to_owned());
                }
                match owner.strip_prefix("*.") {
                    Some(base) => compiled.wild.insert(base.to_owned(), hit),
                    None => compiled.exact.insert(owner, hit),
                };
            }
            table.zones.insert(zone.name.clone(), compiled);
        }
        table
    }

    fn lookup(&self, name: &str) -> Option<Lookup> {
        if self.zones.is_empty() {
            return None;
        }
        let mut suffix = name;
        loop {
            if let Some(zone) = self.zones.get(suffix) {
                return zone.lookup(name);
            }
            let dot = suffix.find('.')?;
            suffix = &suffix[dot + 1..];
        }
    }
}

impl CompiledZone {
    fn lookup(&self, name: &str) -> Option<Lookup> {
        if let Some(hit) = self.exact.get(name) {
            return Some(Lookup::Entry(hit.clone()));
        }
        let mut rest = name;
        while rest.len() > self.name.len() {
            let dot = rest.find('.')?;
            rest = &rest[dot + 1..];
            if let Some(hit) = self.wild.get(rest) {
                return Some(Lookup::Entry(hit.clone()));
            }
        }
        match self.unknown {
            Unknown::Forward => None,
            Unknown::Nxdomain if name == &*self.name || self.between.contains(name) => {
                Some(Lookup::NoData(self.name.clone()))
            }
            Unknown::Nxdomain => Some(Lookup::NxDomain(self.name.clone())),
        }
    }
}

/// Key for the last-seen tracker: `(zone_name, label)`.
pub type SeenKey = (Arc<str>, Arc<str>);

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// The live zone table. Lock-free for readers.
#[derive(Debug, Default)]
pub struct Zones {
    table: ArcSwap<Table>,
    last_seen: Mutex<HashMap<SeenKey, i64>>,
}

impl Zones {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace the table with the enabled zones and entries of `zones`.
    pub fn set(&self, zones: &[Zone]) {
        self.table.store(Arc::new(Table::build(zones, false)));
    }

    /// Module off: answer nothing.
    pub fn clear(&self) {
        self.table.store(Arc::new(Table::default()));
    }

    /// The entry or NXDOMAIN for `name`; `None` when no zone owns it or the
    /// zone passes unknown names on. A pass-on entry comes back as `Answer::Forward`.
    pub fn lookup(&self, name: &str) -> Option<Lookup> {
        let table = self.table.load();
        if table.zones.is_empty() {
            return None;
        }
        let trimmed = name.strip_suffix('.').unwrap_or(name);
        let result = if trimmed
            .bytes()
            .any(|b| b.is_ascii_uppercase() || b.is_ascii_whitespace())
        {
            table.lookup(&normalise(name))
        } else {
            table.lookup(trimmed)
        };
        if let Some(Lookup::Entry(hit)) = &result {
            if hit.answer != Answer::Forward {
                let key = (hit.zone.clone(), hit.label.clone());
                if let Ok(mut map) = self.last_seen.lock() {
                    map.insert(key, now_ms());
                }
            }
        }
        result
    }

    /// Take all accumulated last-seen timestamps and clear the internal map.
    pub fn drain_last_seen(&self) -> HashMap<SeenKey, i64> {
        let mut map = self.last_seen.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *map)
    }

    /// Read current timestamps without clearing (for API responses).
    pub fn peek_last_seen(&self) -> HashMap<SeenKey, i64> {
        self.last_seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn is_empty(&self) -> bool {
        self.table.load().zones.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn ip(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(192, 168, 20, last))
    }

    fn addr(label: &str, last: u8) -> ZoneRecord {
        ZoneRecord {
            label: label.to_owned(),
            kind: RecordKind::Address,
            ips: vec![ip(last)],
            aliases: Vec::new(),
            target: String::new(),
            ttl: None,
            enabled: true,
            note: String::new(),
            cert: Default::default(),
            last_seen: None,
        }
    }

    fn cname(label: &str, target: &str) -> ZoneRecord {
        ZoneRecord {
            kind: RecordKind::Cname,
            ips: Vec::new(),
            target: target.to_owned(),
            ..addr(label, 0)
        }
    }

    fn zone(name: &str, records: Vec<ZoneRecord>) -> Zone {
        Zone {
            name: name.to_owned(),
            enabled: true,
            default_ttl: DEFAULT_TTL,
            unknown: Unknown::Forward,
            note: String::new(),
            records,
        }
    }

    fn owner(zones: &Zones, name: &str) -> Option<String> {
        match zones.lookup(name)? {
            Lookup::Entry(hit) => Some(hit.owner.to_string()),
            Lookup::NxDomain(zone) => Some(format!("nx:{zone}")),
            Lookup::NoData(zone) => Some(format!("nodata:{zone}")),
        }
    }

    #[test]
    fn bad_cert_link_is_dropped_not_the_entry() {
        let mut bad = addr("nas", 5);
        bad.cert = CertLink {
            cert_id: Some("../x".to_owned()),
            acme_order_id: None,
        };
        let mut good = addr("web", 6);
        good.cert = CertLink {
            cert_id: None,
            acme_order_id: Some("abc123".to_owned()),
        };
        let cleaned = clean_zone(zone("home.example", vec![bad, good]), &HashSet::new()).unwrap();
        assert_eq!(cleaned.records.len(), 2);
        assert!(cleaned.records[0].cert.is_empty());
        assert_eq!(
            cleaned.records[1].cert.acme_order_id.as_deref(),
            Some("abc123")
        );
    }

    fn forward(label: &str) -> ZoneRecord {
        ZoneRecord {
            kind: RecordKind::Forward,
            ips: Vec::new(),
            ..addr(label, 0)
        }
    }

    #[test]
    fn forward_entry_beats_the_wildcard() {
        let zones = Zones::new();
        let mut nx = zone("example.at", vec![addr("*", 5), forward("mail"), forward("*.cdn")]);
        nx.unknown = Unknown::Nxdomain;
        let set = clean_zones(vec![nx], &HashSet::new()).unwrap();
        assert!(set[0].records.iter().all(|r| r.kind != RecordKind::Forward || r.ips.is_empty()));
        zones.set(&set);
        let is_forward = |name: &str| {
            matches!(zones.lookup(name), Some(Lookup::Entry(hit)) if hit.answer == Answer::Forward)
        };
        assert!(is_forward("mail.example.at"));
        assert!(is_forward("a.cdn.example.at"));
        // Wildcard still answers everything else, also below the forward name.
        assert_eq!(owner(&zones, "web.example.at").as_deref(), Some("*.example.at"));
        assert_eq!(owner(&zones, "x.mail.example.at").as_deref(), Some("*.example.at"));
        // A CNAME onto a forward name is no loop and no chain.
        let set = clean_zones(
            vec![zone("lan", vec![forward("up"), cname("a", "up.lan")])],
            &HashSet::new(),
        );
        assert!(set.is_ok());
    }

    #[test]
    fn exact_before_wildcard_and_longer_wildcard_first() {
        let zones = Zones::new();
        let set = clean_zones(
            vec![zone(
                "home.example",
                vec![
                    addr("@", 1),
                    addr("nas", 2),
                    addr("*", 3),
                    addr("*.apps", 4),
                ],
            )],
            &HashSet::new(),
        )
        .unwrap();
        zones.set(&set);
        assert_eq!(owner(&zones, "home.example").unwrap(), "home.example");
        assert_eq!(
            owner(&zones, "NAS.home.example.").unwrap(),
            "nas.home.example"
        );
        assert_eq!(owner(&zones, "tv.home.example").unwrap(), "*.home.example");
        assert_eq!(
            owner(&zones, "grafana.apps.home.example").unwrap(),
            "*.apps.home.example"
        );
        // `*.apps` covers subdomains only, `apps` itself falls to `*`.
        assert_eq!(
            owner(&zones, "apps.home.example").unwrap(),
            "*.home.example"
        );
        assert!(zones.lookup("example").is_none());
        assert!(zones.lookup("otherhome.example").is_none());
    }

    #[test]
    fn unknown_names_forward_or_nxdomain() {
        let zones = Zones::new();
        let mut nx = zone("lan", vec![addr("nas", 2)]);
        nx.unknown = Unknown::Nxdomain;
        zones.set(&[zone("home.example", vec![addr("nas", 2)]), nx]);
        assert!(zones.lookup("tv.home.example").is_none());
        assert_eq!(owner(&zones, "tv.lan").unwrap(), "nx:lan");
    }

    #[test]
    fn apex_and_names_above_entries_are_nodata() {
        let zones = Zones::new();
        let mut nx = zone("lan", vec![addr("srv.office", 2), addr("*.apps", 3)]);
        nx.unknown = Unknown::Nxdomain;
        zones.set(&[nx]);
        for name in ["lan", "office.lan", "apps.lan"] {
            assert!(
                matches!(zones.lookup(name), Some(Lookup::NoData(_))),
                "{name}"
            );
        }
        assert!(matches!(zones.lookup("x.lan"), Some(Lookup::NxDomain(_))));
    }

    #[test]
    fn longest_zone_owns_the_name() {
        let zones = Zones::new();
        let mut inner = zone("lab.home.example", vec![addr("box", 9)]);
        inner.unknown = Unknown::Nxdomain;
        zones.set(&[zone("home.example", vec![addr("*", 3)]), inner]);
        assert_eq!(
            owner(&zones, "x.lab.home.example").unwrap(),
            "nx:lab.home.example"
        );
        assert_eq!(owner(&zones, "x.home.example").unwrap(), "*.home.example");
    }

    #[test]
    fn disabled_parts_are_skipped() {
        let zones = Zones::new();
        let mut off = addr("nas", 2);
        off.enabled = false;
        let mut z = zone("lan", vec![off]);
        zones.set(std::slice::from_ref(&z));
        assert!(zones.lookup("nas.lan").is_none());
        z.records[0].enabled = true;
        z.enabled = false;
        zones.set(&[z]);
        assert!(zones.lookup("nas.lan").is_none());
    }

    #[test]
    fn ttl_falls_back_to_zone_default() {
        let zones = Zones::new();
        let mut custom = addr("tv", 4);
        custom.ttl = Some(5);
        let mut z = zone("lan", vec![addr("nas", 2), custom]);
        z.default_ttl = 120;
        zones.set(&[z]);
        let ttl = |name| match zones.lookup(name) {
            Some(Lookup::Entry(hit)) => hit.ttl,
            _ => 0,
        };
        assert_eq!(ttl("nas.lan"), 120);
        assert_eq!(ttl("tv.lan"), 5);
    }

    #[test]
    fn labels_are_cleaned() {
        let none = HashSet::new();
        let z = clean_zone(
            zone(
                "Home.Example.",
                vec![addr("NAS.home.example", 1), addr("", 2), addr("*.Apps", 3)],
            ),
            &none,
        )
        .unwrap();
        assert_eq!(z.name, "home.example");
        let labels: Vec<_> = z.records.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["nas", "@", "*.apps"]);
        for bad in ["a*b", "x.*", "*x", "bad_label", "-x"] {
            assert!(
                clean_zone(zone("lan", vec![addr(bad, 1)]), &none).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn invalid_sets_are_refused() {
        let none = HashSet::new();
        let err = |zones| clean_zones(zones, &none).unwrap_err();
        assert_eq!(
            err(vec![zone("justdns", vec![])]),
            ZoneError::Reserved("justdns".into())
        );
        assert_eq!(
            err(vec![zone("lan", vec![]), zone("LAN", vec![])]),
            ZoneError::DuplicateZone("lan".into())
        );
        assert_eq!(
            err(vec![zone("lan", vec![addr("a", 1), addr("A", 2)])]),
            ZoneError::DuplicateName("a.lan".into())
        );
        assert_eq!(
            err(vec![zone("lan", vec![cname("@", "x.example")])]),
            ZoneError::CnameApex("lan".into())
        );
        assert_eq!(
            err(vec![zone("lan", vec![cname("a", "a.lan")])]),
            ZoneError::CnameSelf("a.lan".into())
        );
        let mut empty = addr("a", 1);
        empty.ips.clear();
        assert_eq!(
            err(vec![zone("lan", vec![empty])]),
            ZoneError::NoAddress("a.lan".into())
        );
        let mut alias = addr("a", 1);
        alias.aliases = vec!["nas".into()];
        assert_eq!(
            err(vec![zone("lan", vec![alias.clone()])]),
            ZoneError::UnknownAlias("nas".into())
        );
        assert!(
            clean_zones(
                vec![zone("lan", vec![alias])],
                &HashSet::from(["nas".to_owned()])
            )
            .is_ok()
        );
        let mut ttl = addr("a", 1);
        ttl.ttl = Some(MAX_TTL + 1);
        assert_eq!(
            err(vec![zone("lan", vec![ttl])]),
            ZoneError::Ttl(MAX_TTL + 1)
        );
    }

    #[test]
    fn cname_loops_are_refused() {
        let none = HashSet::new();
        let looped = clean_zones(
            vec![
                zone("lan", vec![cname("a", "b.lan"), cname("b", "x.home")]),
                zone("home", vec![cname("*", "a.lan")]),
            ],
            &none,
        );
        assert!(matches!(looped, Err(ZoneError::CnameLoop(_))));
        let chain = clean_zones(
            vec![
                zone("lan", vec![cname("a", "b.lan"), addr("b", 1)]),
                zone("home", vec![cname("www", "example.com")]),
            ],
            &none,
        );
        assert!(chain.is_ok());
    }

    #[test]
    fn loop_through_a_disabled_entry_is_refused() {
        let mut off = addr("a", 1);
        off.enabled = false;
        let looped = clean_zones(
            vec![zone("lan", vec![cname("*", "a.lan"), off])],
            &HashSet::new(),
        );
        assert!(matches!(looped, Err(ZoneError::CnameLoop(_))));
    }

    #[test]
    fn long_chain_is_not_called_a_loop() {
        let records: Vec<ZoneRecord> = (0..MAX_CHAIN + 1)
            .map(|i| cname(&format!("c{i}"), &format!("c{}.lan", i + 1)))
            .collect();
        let long = clean_zones(vec![zone("lan", records)], &HashSet::new());
        assert!(matches!(long, Err(ZoneError::ChainTooLong(_))));
    }
}
