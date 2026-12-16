// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DhcpConfig {
    pub enabled: bool,
    pub interface: String,
    pub pool: PoolRange,
    pub subnet_mask: Ipv4Addr,
    pub gateway: Ipv4Addr,
    pub dns_servers: Vec<Ipv4Addr>,
    pub domain: Option<String>,
    /// Lease-Dauer in Sekunden (Standard: 86400 = 24h)
    pub lease_duration_secs: u32,
    pub static_leases: Vec<StaticLease>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolRange {
    pub start: Ipv4Addr,
    pub end: Ipv4Addr,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticLease {
    pub mac: MacAddr,
    pub ip: Ipv4Addr,
    pub hostname: Option<String>,
}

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
        let parts: Vec<&str> = s.split(|c| c == ':' || c == '-').collect();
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

impl Default for DhcpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interface: String::new(),
            pool: PoolRange {
                start: Ipv4Addr::new(192, 168, 1, 100),
                end: Ipv4Addr::new(192, 168, 1, 250),
            },
            subnet_mask: Ipv4Addr::new(255, 255, 255, 0),
            gateway: Ipv4Addr::new(192, 168, 1, 1),
            dns_servers: Vec::new(),
            domain: None,
            lease_duration_secs: 86400,
            static_leases: Vec::new(),
        }
    }
}

impl PoolRange {
    pub fn contains(&self, ip: Ipv4Addr) -> bool {
        let ip = u32::from(ip);
        let start = u32::from(self.start);
        let end = u32::from(self.end);
        ip >= start && ip <= end
    }

    pub fn iter(&self) -> impl Iterator<Item = Ipv4Addr> {
        let start = u32::from(self.start);
        let end = u32::from(self.end);
        (start..=end).map(Ipv4Addr::from)
    }

    pub fn size(&self) -> u32 {
        u32::from(self.end).saturating_sub(u32::from(self.start)) + 1
    }
}
