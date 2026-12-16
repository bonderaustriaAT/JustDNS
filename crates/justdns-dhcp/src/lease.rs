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
    /// Zeitpunkt der Vergabe (Unix-Sekunden)
    pub granted_at: u64,
    /// Dauer in Sekunden
    pub duration_secs: u32,
    /// true = statische Zuweisung, laeuft nie ab
    pub is_static: bool,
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

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// In-Memory Lease-Tabelle, thread-safe.
#[derive(Clone)]
pub struct LeaseStore {
    inner: Arc<RwLock<LeaseMap>>,
}

struct LeaseMap {
    by_mac: HashMap<MacAddr, Lease>,
    by_ip: HashMap<Ipv4Addr, MacAddr>,
}

impl LeaseStore {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(LeaseMap {
                by_mac: HashMap::new(),
                by_ip: HashMap::new(),
            })),
        }
    }

    /// Lease eintragen oder erneuern.
    pub fn upsert(&self, lease: Lease) {
        let mut map = self.inner.write().unwrap();
        // Alte IP-Zuordnung entfernen falls MAC vorher eine andere IP hatte
        let old_ip = map.by_mac.get(&lease.mac).map(|old| old.ip);
        if let Some(old_ip) = old_ip {
            if old_ip != lease.ip {
                map.by_ip.remove(&old_ip);
            }
        }
        map.by_ip.insert(lease.ip, lease.mac.clone());
        map.by_mac.insert(lease.mac.clone(), lease);
    }

    /// Lease per MAC suchen.
    pub fn get_by_mac(&self, mac: &MacAddr) -> Option<Lease> {
        self.inner.read().unwrap().by_mac.get(mac).cloned()
    }

    /// Lease per IP suchen.
    pub fn get_by_ip(&self, ip: Ipv4Addr) -> Option<Lease> {
        let map = self.inner.read().unwrap();
        map.by_ip
            .get(&ip)
            .and_then(|mac| map.by_mac.get(mac))
            .cloned()
    }

    /// Pruefen ob IP vergeben und nicht abgelaufen.
    pub fn is_ip_taken(&self, ip: Ipv4Addr) -> bool {
        self.get_by_ip(ip)
            .is_some_and(|lease| !lease.is_expired())
    }

    /// Lease per MAC entfernen.
    pub fn remove(&self, mac: &MacAddr) -> Option<Lease> {
        let mut map = self.inner.write().unwrap();
        if let Some(lease) = map.by_mac.remove(mac) {
            map.by_ip.remove(&lease.ip);
            Some(lease)
        } else {
            None
        }
    }

    /// Abgelaufene Leases entfernen, gibt Anzahl zurueck.
    pub fn cleanup_expired(&self) -> usize {
        let mut map = self.inner.write().unwrap();
        let expired: Vec<MacAddr> = map
            .by_mac
            .iter()
            .filter(|(_, lease)| lease.is_expired())
            .map(|(mac, _)| mac.clone())
            .collect();
        let count = expired.len();
        for mac in expired {
            if let Some(lease) = map.by_mac.remove(&mac) {
                map.by_ip.remove(&lease.ip);
            }
        }
        count
    }

    /// Alle aktiven Leases.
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

    /// Alle Leases (auch abgelaufene).
    pub fn all(&self) -> Vec<Lease> {
        self.inner.read().unwrap().by_mac.values().cloned().collect()
    }

    /// Statische Leases aus Config laden.
    pub fn load_static(&self, statics: &[crate::config::StaticLease]) {
        for s in statics {
            self.upsert(Lease {
                mac: s.mac.clone(),
                ip: s.ip,
                hostname: s.hostname.clone(),
                granted_at: now_secs(),
                duration_secs: 0,
                is_static: true,
            });
        }
    }
}
