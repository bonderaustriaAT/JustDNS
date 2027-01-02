// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::MacAddr;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Lease {
    pub mac: MacAddr,
    pub ip: Ipv4Addr,
    pub hostname: Option<String>,
    pub granted_at: u64,
    pub duration_secs: u32,
    pub is_static: bool,
    #[serde(default)]
    pub hostname_pinned: bool,
    #[serde(default)]
    pub pool_id: String,
}

impl Lease {
    pub fn expires_at(&self) -> u64 {
        if self.is_static {
            return u64::MAX;
        }
        self.granted_at + self.duration_secs as u64
    }

    pub fn is_expired(&self) -> bool {
        if self.is_static {
            return false;
        }
        now_secs() >= self.expires_at()
    }

    pub fn remaining_secs(&self) -> u64 {
        if self.is_static {
            return u64::MAX;
        }
        self.expires_at().saturating_sub(now_secs())
    }
}

/// Hostname fuer einen DNS-Eintrag: nur das erste Label, Kleinbuchstaben,
/// nur a-z 0-9 und Bindestrich. Alles andere ergaebe eine Zone, die der
/// Resolver nicht beantworten kann.
pub fn normalize_hostname(raw: &str) -> Option<String> {
    let label = raw.trim().trim_matches('.').split('.').next()?.to_ascii_lowercase();
    if label.is_empty() || label.len() > 63 {
        return None;
    }
    if label.starts_with('-') || label.ends_with('-') {
        return None;
    }
    if !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    Some(label)
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

// --- Event-Log ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DhcpEvent {
    pub timestamp: u64,
    pub event_type: DhcpEventType,
    pub mac: String,
    pub ip: String,
    pub hostname: Option<String>,
    pub pool_id: String,
    pub details: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DhcpEventType {
    Discover,
    Offer,
    Request,
    Ack,
    Nak,
    Release,
    Decline,
    Expired,
    StaticAssign,
    Conflict,
}

impl std::fmt::Display for DhcpEventType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Discover => "discover",
            Self::Offer => "offer",
            Self::Request => "request",
            Self::Ack => "ack",
            Self::Nak => "nak",
            Self::Release => "release",
            Self::Decline => "decline",
            Self::Expired => "expired",
            Self::StaticAssign => "static_assign",
            Self::Conflict => "conflict",
        };
        f.write_str(s)
    }
}

const MAX_EVENTS: usize = 10_000;

#[derive(Clone)]
pub struct EventLog {
    inner: Arc<RwLock<Vec<DhcpEvent>>>,
}

impl Default for EventLog {
    fn default() -> Self {
        Self {
            inner: Arc::new(RwLock::new(Vec::new())),
        }
    }
}

impl EventLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_vec(events: Vec<DhcpEvent>) -> Self {
        let log = Self::new();
        *log.inner.write().unwrap() = events;
        log
    }

    pub fn push(&self, event: DhcpEvent) {
        let mut events = self.inner.write().unwrap();
        events.push(event);
        if events.len() > MAX_EVENTS {
            let drain = events.len() - MAX_EVENTS;
            events.drain(..drain);
        }
    }

    pub fn all(&self) -> Vec<DhcpEvent> {
        self.inner.read().unwrap().clone()
    }

    pub fn query(&self, pool_id: Option<&str>, limit: usize, offset: usize) -> Vec<DhcpEvent> {
        let events = self.inner.read().unwrap();
        let iter = events.iter().rev();
        let filtered: Vec<DhcpEvent> = if let Some(pid) = pool_id {
            iter.filter(|e| e.pool_id == pid).cloned().collect()
        } else {
            iter.cloned().collect()
        };
        filtered.into_iter().skip(offset).take(limit).collect()
    }

    pub fn len(&self) -> usize {
        self.inner.read().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.read().unwrap().is_empty()
    }
}

// --- Declined IPs (temp. gesperrt) ---

#[derive(Clone)]
pub struct DeclinedIps {
    inner: Arc<RwLock<HashMap<Ipv4Addr, u64>>>,
}

impl Default for DeclinedIps {
    fn default() -> Self {
        Self {
            inner: Arc::new(RwLock::new(HashMap::new())),
        }
    }
}

impl DeclinedIps {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&self, ip: Ipv4Addr, until: u64) {
        self.inner.write().unwrap().insert(ip, until);
    }

    pub fn is_declined(&self, ip: Ipv4Addr) -> bool {
        let map = self.inner.read().unwrap();
        map.get(&ip).is_some_and(|&until| now_secs() < until)
    }

    pub fn cleanup(&self) {
        let now = now_secs();
        self.inner.write().unwrap().retain(|_, until| *until > now);
    }
}

// --- LeaseStore ---

#[derive(Clone)]
pub struct LeaseStore {
    inner: Arc<RwLock<LeaseMap>>,
    pub events: EventLog,
    pub declined: DeclinedIps,
    /// Gesetzt bei jeder Lease-Aenderung, geleert beim Schreiben.
    dirty: Arc<std::sync::atomic::AtomicBool>,
    /// Gesetzt bei jedem Ereignis: die Ereignisdatei ist viel groesser und
    /// wird deshalb seltener geschrieben.
    events_dirty: Arc<std::sync::atomic::AtomicBool>,
}

struct LeaseMap {
    by_mac: HashMap<MacAddr, Lease>,
    by_ip: HashMap<Ipv4Addr, MacAddr>,
}

impl Default for LeaseStore {
    fn default() -> Self {
        Self {
            inner: Arc::new(RwLock::new(LeaseMap {
                by_mac: HashMap::new(),
                by_ip: HashMap::new(),
            })),
            events: EventLog::new(),
            declined: DeclinedIps::new(),
            dirty: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            events_dirty: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
}

impl LeaseStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// True und zurueckgesetzt, wenn seit dem letzten Aufruf etwas geschah.
    pub fn take_dirty(&self) -> bool {
        self.dirty
            .swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    pub fn mark_dirty(&self) {
        self.dirty
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn take_events_dirty(&self) -> bool {
        self.events_dirty
            .swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    pub fn upsert(&self, lease: Lease) {
        self.mark_dirty();
        let mut map = self.inner.write().unwrap();
        let old_ip = map.by_mac.get(&lease.mac).map(|old| old.ip);
        if let Some(old_ip) = old_ip {
            if old_ip != lease.ip {
                map.by_ip.remove(&old_ip);
            }
        }
        map.by_ip.insert(lease.ip, lease.mac.clone());
        map.by_mac.insert(lease.mac.clone(), lease);
    }

    pub fn get_by_mac(&self, mac: &MacAddr) -> Option<Lease> {
        self.inner.read().unwrap().by_mac.get(mac).cloned()
    }

    pub fn get_by_ip(&self, ip: Ipv4Addr) -> Option<Lease> {
        let map = self.inner.read().unwrap();
        map.by_ip
            .get(&ip)
            .and_then(|mac| map.by_mac.get(mac))
            .cloned()
    }

    pub fn is_ip_taken(&self, ip: Ipv4Addr) -> bool {
        if self.declined.is_declined(ip) {
            return true;
        }
        self.get_by_ip(ip).is_some_and(|lease| !lease.is_expired())
    }

    pub fn remove(&self, mac: &MacAddr) -> Option<Lease> {
        self.mark_dirty();
        let mut map = self.inner.write().unwrap();
        if let Some(lease) = map.by_mac.remove(mac) {
            map.by_ip.remove(&lease.ip);
            Some(lease)
        } else {
            None
        }
    }

    /// Entfernt abgelaufene Leases und gibt sie zurueck: der Aufrufer muss
    /// ihre DNS-Eintraege wieder abraeumen.
    pub fn cleanup_expired(&self) -> Vec<Lease> {
        self.mark_dirty();
        let mut map = self.inner.write().unwrap();
        let expired: Vec<MacAddr> = map
            .by_mac
            .iter()
            .filter(|(_, lease)| lease.is_expired())
            .map(|(mac, _)| mac.clone())
            .collect();
        let mut removed = Vec::with_capacity(expired.len());
        for mac in &expired {
            if let Some(lease) = map.by_mac.remove(mac) {
                map.by_ip.remove(&lease.ip);
                removed.push(lease);
            }
        }
        removed
    }

    pub fn all_active(&self) -> Vec<Lease> {
        self.inner
            .read()
            .unwrap()
            .by_mac
            .values()
            .filter(|l| !l.is_expired())
            .cloned()
            .collect()
    }

    pub fn all(&self) -> Vec<Lease> {
        self.inner.read().unwrap().by_mac.values().cloned().collect()
    }

    pub fn load_static(&self, statics: &[crate::config::StaticLease]) {
        for s in statics {
            self.upsert(Lease {
                mac: s.mac.clone(),
                ip: s.ip,
                hostname: s.hostname.clone(),
                granted_at: now_secs(),
                duration_secs: 0,
                is_static: true,
                hostname_pinned: s.hostname_pinned,
                pool_id: s.pool_id.clone().unwrap_or_default(),
            });
        }
    }

    /// Dynamischen Lease in statisch konvertieren. Gibt StaticLease zurueck.
    pub fn convert_to_static(&self, mac: &MacAddr) -> Option<crate::config::StaticLease> {
        self.mark_dirty();
        let mut map = self.inner.write().unwrap();
        if let Some(lease) = map.by_mac.get_mut(mac) {
            if lease.is_static {
                return None;
            }
            lease.is_static = true;
            lease.duration_secs = 0;
            Some(crate::config::StaticLease {
                mac: lease.mac.clone(),
                ip: lease.ip,
                hostname: lease.hostname.clone(),
                hostname_pinned: lease.hostname_pinned,
                pool_id: Some(lease.pool_id.clone()),
            })
        } else {
            None
        }
    }

    pub fn log_event(
        &self,
        event_type: DhcpEventType,
        mac: &MacAddr,
        ip: Ipv4Addr,
        hostname: Option<&str>,
        pool_id: &str,
        details: Option<String>,
    ) {
        self.events_dirty
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.events.push(DhcpEvent {
            timestamp: now_secs(),
            event_type,
            mac: mac.to_string(),
            ip: ip.to_string(),
            hostname: hostname.map(|s| s.to_owned()),
            pool_id: pool_id.to_owned(),
            details,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MacAddr;

    #[test]
    fn convert_lease_to_static() {
        let store = LeaseStore::new();
        let mac: MacAddr = "aa:bb:cc:dd:ee:01".parse().unwrap();
        store.upsert(Lease {
            mac: mac.clone(),
            ip: Ipv4Addr::new(10, 0, 0, 5),
            hostname: Some("test-host".into()),
            granted_at: now_secs(),
            duration_secs: 3600,
            is_static: false,
            hostname_pinned: false,
            pool_id: "p1".into(),
        });
        let sl = store.convert_to_static(&mac).unwrap();
        assert_eq!(sl.ip, Ipv4Addr::new(10, 0, 0, 5));
        assert_eq!(sl.pool_id, Some("p1".into()));
        // Nochmal konvertieren => None
        assert!(store.convert_to_static(&mac).is_none());
    }

    #[test]
    fn event_log_ring_buffer() {
        let log = EventLog::new();
        for i in 0..10_050u64 {
            log.push(DhcpEvent {
                timestamp: i,
                event_type: DhcpEventType::Ack,
                mac: "aa:bb:cc:dd:ee:01".into(),
                ip: "10.0.0.1".into(),
                hostname: None,
                pool_id: "p1".into(),
                details: None,
            });
        }
        assert_eq!(log.len(), 10_000);
    }

    fn lease_for(last: u8) -> Lease {
        Lease {
            mac: MacAddr([0xaa, 0xbb, 0xcc, 0, 0, last]),
            ip: Ipv4Addr::new(10, 0, 0, last),
            hostname: None,
            granted_at: now_secs(),
            duration_secs: 3600,
            is_static: false,
            hostname_pinned: false,
            pool_id: "p1".into(),
        }
    }

    #[test]
    fn fresh_store_is_clean() {
        assert!(!LeaseStore::new().take_dirty());
    }

    #[test]
    fn upsert_marks_dirty_once() {
        let store = LeaseStore::new();
        store.upsert(lease_for(7));
        assert!(store.take_dirty());
        assert!(!store.take_dirty());
    }

    #[test]
    fn remove_marks_dirty() {
        let store = LeaseStore::new();
        store.upsert(lease_for(8));
        store.take_dirty();
        store.remove(&MacAddr([0xaa, 0xbb, 0xcc, 0, 0, 8]));
        assert!(store.take_dirty());
    }

    #[test]
    fn conflict_event_has_its_own_name() {
        assert_eq!(DhcpEventType::Conflict.to_string(), "conflict");
    }

    #[test]
    fn expired_leases_are_returned() {
        let store = LeaseStore::new();
        let mut old = lease_for(9);
        old.granted_at = now_secs() - 7200;
        old.duration_secs = 3600;
        store.upsert(old);
        store.upsert(lease_for(10));
        let removed = store.cleanup_expired();
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].ip, Ipv4Addr::new(10, 0, 0, 9));
        assert_eq!(store.all().len(), 1);
    }

    #[test]
    fn hostname_normalisierung() {
        assert_eq!(normalize_hostname(" Laptop.fritz.box. "), Some("laptop".into()));
        assert_eq!(normalize_hostname("NAS-01"), Some("nas-01".into()));
        assert_eq!(normalize_hostname(""), None);
        assert_eq!(normalize_hostname("  "), None);
        assert_eq!(normalize_hostname("-weg"), None);
        assert_eq!(normalize_hostname("weg-"), None);
        assert_eq!(normalize_hostname("mein_host"), None);
        assert_eq!(normalize_hostname("ho st"), None);
        assert_eq!(normalize_hostname(&"a".repeat(64)), None);
        assert_eq!(normalize_hostname(&"a".repeat(63)), Some("a".repeat(63)));
    }

    #[test]
    fn declined_ip_blocks_allocation() {
        let store = LeaseStore::new();
        store.declined.add(Ipv4Addr::new(10, 0, 0, 5), now_secs() + 3600);
        assert!(store.is_ip_taken(Ipv4Addr::new(10, 0, 0, 5)));
        assert!(!store.is_ip_taken(Ipv4Addr::new(10, 0, 0, 6)));
    }
}
