// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};

// --- Multi-Pool Datenmodell ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DhcpPool {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub range_start: Ipv4Addr,
    pub range_end: Ipv4Addr,
    #[serde(default)]
    pub exclude_ranges: Vec<ExcludeRange>,
    pub subnet_mask: Ipv4Addr,
    pub gateway: Option<Ipv4Addr>,
    #[serde(default)]
    pub dns_servers: Vec<Ipv4Addr>,
    pub domain: Option<String>,
    #[serde(default = "default_lease_duration")]
    pub lease_duration_secs: u32,
    pub next_server: Option<Ipv4Addr>,
    pub boot_filename: Option<String>,
    #[serde(default)]
    pub ntp_servers: Vec<Ipv4Addr>,
    #[serde(default)]
    pub custom_options: Vec<CustomDhcpOption>,
    pub vendor_class_match: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExcludeRange {
    pub start: Ipv4Addr,
    pub end: Ipv4Addr,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomDhcpOption {
    pub code: u8,
    pub value: Vec<u8>,
}

fn default_true() -> bool {
    true
}

fn default_lease_duration() -> u32 {
    86400
}

impl DhcpPool {
    pub fn contains(&self, ip: Ipv4Addr) -> bool {
        let ip_u = u32::from(ip);
        let start = u32::from(self.range_start);
        let end = u32::from(self.range_end);
        if ip_u < start || ip_u > end {
            return false;
        }
        !self.is_excluded(ip)
    }

    pub fn is_excluded(&self, ip: Ipv4Addr) -> bool {
        let ip_u = u32::from(ip);
        self.exclude_ranges.iter().any(|r| {
            let s = u32::from(r.start);
            let e = u32::from(r.end);
            ip_u >= s && ip_u <= e
        })
    }

    pub fn iter_available(&self) -> impl Iterator<Item = Ipv4Addr> + '_ {
        let start = u32::from(self.range_start);
        let end = u32::from(self.range_end);
        (start..=end)
            .map(Ipv4Addr::from)
            .filter(|ip| !self.is_excluded(*ip))
    }

    pub fn size(&self) -> u32 {
        let total = u32::from(self.range_end).saturating_sub(u32::from(self.range_start)) + 1;
        let excluded: u32 = self
            .exclude_ranges
            .iter()
            .map(|r| u32::from(r.end).saturating_sub(u32::from(r.start)) + 1)
            .sum();
        total.saturating_sub(excluded)
    }

    pub fn overlaps_range(&self, other_start: Ipv4Addr, other_end: Ipv4Addr) -> bool {
        let s1 = u32::from(self.range_start);
        let e1 = u32::from(self.range_end);
        let s2 = u32::from(other_start);
        let e2 = u32::from(other_end);
        s1 <= e2 && s2 <= e1
    }
}

// --- StaticLease ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticLease {
    pub mac: MacAddr,
    pub ip: Ipv4Addr,
    pub hostname: Option<String>,
    #[serde(default)]
    pub pool_id: Option<String>,
}

// --- MacAddr ---

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MacAddr(pub [u8; 6]);

impl MacAddr {
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() >= 6 {
            let mut arr = [0u8; 6];
            arr.copy_from_slice(&bytes[..6]);
            Some(Self(arr))
        } else {
            None
        }
    }
}

impl std::fmt::Display for MacAddr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            self.0[0], self.0[1], self.0[2], self.0[3], self.0[4], self.0[5]
        )
    }
}

impl std::str::FromStr for MacAddr {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = s.split([':',  '-']).collect();
        if parts.len() != 6 {
            return Err(format!("ungueltige MAC: {s}"));
        }
        let mut arr = [0u8; 6];
        for (i, part) in parts.iter().enumerate() {
            arr[i] = u8::from_str_radix(part, 16)
                .map_err(|_| format!("ungueltige MAC-Stelle: {part}"))?;
        }
        Ok(Self(arr))
    }
}

// --- DhcpConfig ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DhcpConfig {
    pub enabled: bool,
    pub interface: String,
    pub pools: Vec<DhcpPool>,
    pub static_leases: Vec<StaticLease>,
    #[serde(default)]
    pub conflict_detection: bool,
    #[serde(default)]
    pub dns_registration: bool,

    #[serde(skip_serializing, default)]
    pub(crate) pool: Option<LegacyPoolRange>,
    #[serde(skip_serializing, default)]
    pub(crate) subnet_mask: Option<Ipv4Addr>,
    #[serde(skip_serializing, default)]
    pub(crate) gateway: Option<Ipv4Addr>,
    #[serde(skip_serializing, default)]
    pub(crate) dns_servers: Option<Vec<Ipv4Addr>>,
    #[serde(skip_serializing, default)]
    pub(crate) domain: Option<String>,
    #[serde(skip_serializing, default)]
    pub(crate) lease_duration_secs: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct LegacyPoolRange {
    start: Ipv4Addr,
    end: Ipv4Addr,
}

impl DhcpConfig {
    /// Alte Single-Pool-Config in Multi-Pool migrieren.
    pub fn migrate_legacy(&mut self) {
        if let Some(pool) = self.pool.take() {
            let mask = self.subnet_mask.take().unwrap_or(Ipv4Addr::new(255, 255, 255, 0));
            let gw = self.gateway.take();
            let dns = self.dns_servers.take().unwrap_or_default();
            let domain = self.domain.take();
            let dur = self.lease_duration_secs.take().unwrap_or(86400);

            if self.pools.is_empty() {
                self.pools.push(DhcpPool {
                    id: uuid_v4(),
                    name: "Standard".to_owned(),
                    enabled: true,
                    range_start: pool.start,
                    range_end: pool.end,
                    exclude_ranges: Vec::new(),
                    subnet_mask: mask,
                    gateway: gw,
                    dns_servers: dns,
                    domain,
                    lease_duration_secs: dur,
                    next_server: None,
                    boot_filename: None,
                    ntp_servers: Vec::new(),
                    custom_options: Vec::new(),
                    vendor_class_match: None,
                });
            }
        }
    }
}

#[allow(clippy::derivable_impls)]
impl Default for DhcpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interface: String::new(),
            pools: Vec::new(),
            static_leases: Vec::new(),
            conflict_detection: false,
            dns_registration: false,
            pool: None,
            subnet_mask: None,
            gateway: None,
            dns_servers: None,
            domain: None,
            lease_duration_secs: None,
        }
    }
}

/// Simple UUID v4 ohne externe Dep
pub fn uuid_v4() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    // Pseudo-random basierend auf Zeitstempel + Thread-ID
    let t = std::thread::current().id();
    let hash = seed.wrapping_mul(6364136223846793005).wrapping_add(format!("{t:?}").len() as u128);
    let bytes = hash.to_le_bytes();
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-4{:01x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5],
        bytes[6] & 0x0f, bytes[7],
        (bytes[8] & 0x3f) | 0x80, bytes[9],
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

// --- Validierung ---

pub fn validate_pools(pools: &[DhcpPool]) -> Result<(), String> {
    for (i, p) in pools.iter().enumerate() {
        if u32::from(p.range_start) > u32::from(p.range_end) {
            return Err(format!("Pool '{}': Start > Ende", p.name));
        }
        for ex in &p.exclude_ranges {
            if u32::from(ex.start) > u32::from(ex.end) {
                return Err(format!("Pool '{}': Exclude Start > Ende", p.name));
            }
            if !p.contains(ex.start) && !p.is_excluded(ex.start) {
                // Exclude muss innerhalb des Pool-Bereichs liegen (Bereich, nicht contains wegen Rekursion)
                let s = u32::from(ex.start);
                let ps = u32::from(p.range_start);
                let pe = u32::from(p.range_end);
                if s < ps || s > pe {
                    return Err(format!("Pool '{}': Exclude ausserhalb des Bereichs", p.name));
                }
            }
        }
        // Ueberlappung mit anderen Pools
        for (j, other) in pools.iter().enumerate() {
            if i != j && p.overlaps_range(other.range_start, other.range_end) {
                return Err(format!(
                    "Pool '{}' und '{}' ueberlappen sich",
                    p.name, other.name
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_contains_excludes() {
        let pool = DhcpPool {
            id: "t1".into(),
            name: "Test".into(),
            enabled: true,
            range_start: Ipv4Addr::new(10, 0, 0, 10),
            range_end: Ipv4Addr::new(10, 0, 0, 50),
            exclude_ranges: vec![ExcludeRange {
                start: Ipv4Addr::new(10, 0, 0, 20),
                end: Ipv4Addr::new(10, 0, 0, 25),
            }],
            subnet_mask: Ipv4Addr::new(255, 255, 255, 0),
            gateway: None,
            dns_servers: vec![],
            domain: None,
            lease_duration_secs: 3600,
            next_server: None,
            boot_filename: None,
            ntp_servers: vec![],
            custom_options: vec![],
            vendor_class_match: None,
        };
        assert!(pool.contains(Ipv4Addr::new(10, 0, 0, 10)));
        assert!(pool.contains(Ipv4Addr::new(10, 0, 0, 30)));
        assert!(!pool.contains(Ipv4Addr::new(10, 0, 0, 22)));
        assert!(!pool.contains(Ipv4Addr::new(10, 0, 0, 5)));
    }

    #[test]
    fn pool_overlap_detection() {
        let p1 = DhcpPool {
            id: "a".into(),
            name: "A".into(),
            enabled: true,
            range_start: Ipv4Addr::new(10, 0, 0, 10),
            range_end: Ipv4Addr::new(10, 0, 0, 50),
            exclude_ranges: vec![],
            subnet_mask: Ipv4Addr::new(255, 255, 255, 0),
            gateway: None,
            dns_servers: vec![],
            domain: None,
            lease_duration_secs: 3600,
            next_server: None,
            boot_filename: None,
            ntp_servers: vec![],
            custom_options: vec![],
            vendor_class_match: None,
        };
        assert!(p1.overlaps_range(Ipv4Addr::new(10, 0, 0, 40), Ipv4Addr::new(10, 0, 0, 60)));
        assert!(!p1.overlaps_range(Ipv4Addr::new(10, 0, 0, 51), Ipv4Addr::new(10, 0, 0, 60)));
    }

    #[test]
    fn migration_legacy_config() {
        let json = r#"{
            "enabled": true,
            "interface": "eth0",
            "pool": {"start": "192.168.1.100", "end": "192.168.1.200"},
            "subnet_mask": "255.255.255.0",
            "gateway": "192.168.1.1",
            "dns_servers": ["8.8.8.8"],
            "lease_duration_secs": 7200,
            "static_leases": [],
            "pools": []
        }"#;
        let mut cfg: DhcpConfig = serde_json::from_str(json).unwrap();
        cfg.migrate_legacy();
        assert_eq!(cfg.pools.len(), 1);
        assert_eq!(cfg.pools[0].range_start, Ipv4Addr::new(192, 168, 1, 100));
        assert_eq!(cfg.pools[0].gateway, Some(Ipv4Addr::new(192, 168, 1, 1)));
        assert_eq!(cfg.pools[0].lease_duration_secs, 7200);
    }

    #[test]
    fn validate_overlap_error() {
        let pools = vec![
            DhcpPool {
                id: "a".into(), name: "A".into(), enabled: true,
                range_start: Ipv4Addr::new(10, 0, 0, 1), range_end: Ipv4Addr::new(10, 0, 0, 100),
                exclude_ranges: vec![], subnet_mask: Ipv4Addr::new(255, 255, 255, 0),
                gateway: None, dns_servers: vec![], domain: None, lease_duration_secs: 3600,
                next_server: None, boot_filename: None, ntp_servers: vec![], custom_options: vec![],
                vendor_class_match: None,
            },
            DhcpPool {
                id: "b".into(), name: "B".into(), enabled: true,
                range_start: Ipv4Addr::new(10, 0, 0, 50), range_end: Ipv4Addr::new(10, 0, 0, 150),
                exclude_ranges: vec![], subnet_mask: Ipv4Addr::new(255, 255, 255, 0),
                gateway: None, dns_servers: vec![], domain: None, lease_duration_secs: 3600,
                next_server: None, boot_filename: None, ntp_servers: vec![], custom_options: vec![],
                vendor_class_match: None,
            },
        ];
        assert!(validate_pools(&pools).is_err());
    }
}
