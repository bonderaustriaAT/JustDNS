// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::Ipv4Addr;

use crate::config::{DhcpConfig, DhcpPool, MacAddr};
use crate::lease::LeaseStore;

/// Pool-Auswahl + IP-Vergabe.
/// Reihenfolge: 1) giaddr-Match, 2) vendor_class-Match, 3) erster aktiver mit freien IPs.
pub fn allocate_ip(
    config: &DhcpConfig,
    leases: &LeaseStore,
    mac: &MacAddr,
    requested: Option<Ipv4Addr>,
    giaddr: Option<Ipv4Addr>,
    vendor_class: Option<&str>,
) -> Option<(Ipv4Addr, String)> {
    // Statische Zuweisung hat Vorrang
    for s in &config.static_leases {
        if s.mac == *mac {
            let pool_id = s.pool_id.clone().unwrap_or_default();
            return Some((s.ip, pool_id));
        }
    }

    // Bestehender Lease (Renewal)
    if let Some(existing) = leases.get_by_mac(mac) {
        if !existing.is_expired() {
            if let Some(pool) = config.pools.iter().find(|p| p.id == existing.pool_id) {
                if pool.enabled && pool.contains(existing.ip) {
                    return Some((existing.ip, pool.id.clone()));
                }
            }
        }
    }

    let pool = select_pool(config, giaddr, vendor_class, leases)?;

    // Gewuenschte IP, falls im Pool und frei
    if let Some(req) = requested {
        if pool.contains(req) && !leases.is_ip_taken(req) {
            return Some((req, pool.id.clone()));
        }
    }

    // Erste freie IP
    for ip in pool.iter_available() {
        if !leases.is_ip_taken(ip) {
            return Some((ip, pool.id.clone()));
        }
    }

    None
}

fn select_pool<'a>(
    config: &'a DhcpConfig,
    giaddr: Option<Ipv4Addr>,
    vendor_class: Option<&str>,
    leases: &LeaseStore,
) -> Option<&'a DhcpPool> {
    let active: Vec<&DhcpPool> = config.pools.iter().filter(|p| p.enabled).collect();
    if active.is_empty() {
        return None;
    }

    // 1) giaddr-Match: Relay-Agent im Subnetz des Pools
    if let Some(gi) = giaddr {
        if gi != Ipv4Addr::UNSPECIFIED {
            for p in &active {
                if subnet_contains(p.range_start, p.subnet_mask, gi) {
                    return Some(p);
                }
            }
        }
    }

    // 2) Vendor-Class-Match
    if let Some(vc) = vendor_class {
        if let Some(p) = active.iter().find(|p| {
            p.vendor_class_match
                .as_ref()
                .is_some_and(|pattern| vc.contains(pattern.as_str()))
        }) {
            return Some(p);
        }
    }

    // 3) Erster mit freien IPs
    active.into_iter().find(|p| has_free_ip(p, leases))
}

pub fn subnet_contains(network_ip: Ipv4Addr, mask: Ipv4Addr, ip: Ipv4Addr) -> bool {
    let m = u32::from(mask);
    (u32::from(network_ip) & m) == (u32::from(ip) & m)
}

fn has_free_ip(pool: &DhcpPool, leases: &LeaseStore) -> bool {
    pool.iter_available().any(|ip| !leases.is_ip_taken(ip))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{DhcpPool, ExcludeRange, StaticLease};

    fn test_pool(id: &str, start: [u8; 4], end: [u8; 4]) -> DhcpPool {
        DhcpPool {
            id: id.into(),
            name: id.into(),
            enabled: true,
            range_start: Ipv4Addr::from(start),
            range_end: Ipv4Addr::from(end),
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
        }
    }

    #[test]
    fn allocate_first_free() {
        let config = DhcpConfig {
            enabled: true,
            pools: vec![test_pool("p1", [10, 0, 0, 10], [10, 0, 0, 20])],
            ..DhcpConfig::default()
        };
        let leases = LeaseStore::new();
        let mac: MacAddr = "aa:bb:cc:dd:ee:01".parse().unwrap();
        let (ip, pool_id) = allocate_ip(&config, &leases, &mac, None, None, None).unwrap();
        assert_eq!(ip, Ipv4Addr::new(10, 0, 0, 10));
        assert_eq!(pool_id, "p1");
    }

    #[test]
    fn allocate_respects_exclude() {
        let mut pool = test_pool("p1", [10, 0, 0, 10], [10, 0, 0, 20]);
        pool.exclude_ranges.push(ExcludeRange {
            start: Ipv4Addr::new(10, 0, 0, 10),
            end: Ipv4Addr::new(10, 0, 0, 12),
        });
        let config = DhcpConfig {
            enabled: true,
            pools: vec![pool],
            ..DhcpConfig::default()
        };
        let leases = LeaseStore::new();
        let mac: MacAddr = "aa:bb:cc:dd:ee:02".parse().unwrap();
        let (ip, _) = allocate_ip(&config, &leases, &mac, None, None, None).unwrap();
        assert_eq!(ip, Ipv4Addr::new(10, 0, 0, 13));
    }

    #[test]
    fn allocate_static_takes_priority() {
        let config = DhcpConfig {
            enabled: true,
            pools: vec![test_pool("p1", [10, 0, 0, 10], [10, 0, 0, 20])],
            static_leases: vec![StaticLease {
                mac: "aa:bb:cc:dd:ee:03".parse().unwrap(),
                ip: Ipv4Addr::new(10, 0, 0, 99),
                hostname: None,
                hostname_pinned: false,
                pool_id: Some("p1".into()),
            }],
            ..DhcpConfig::default()
        };
        let leases = LeaseStore::new();
        let mac: MacAddr = "aa:bb:cc:dd:ee:03".parse().unwrap();
        let (ip, _) = allocate_ip(&config, &leases, &mac, None, None, None).unwrap();
        assert_eq!(ip, Ipv4Addr::new(10, 0, 0, 99));
    }

    #[test]
    fn vendor_class_pool_selection() {
        let mut p2 = test_pool("pxe", [10, 0, 1, 10], [10, 0, 1, 50]);
        p2.vendor_class_match = Some("PXEClient".into());
        let config = DhcpConfig {
            enabled: true,
            pools: vec![
                test_pool("default", [10, 0, 0, 10], [10, 0, 0, 50]),
                p2,
            ],
            ..DhcpConfig::default()
        };
        let leases = LeaseStore::new();
        let mac: MacAddr = "aa:bb:cc:dd:ee:04".parse().unwrap();
        let (ip, pool_id) =
            allocate_ip(&config, &leases, &mac, None, None, Some("PXEClient:Arch:00000"))
                .unwrap();
        assert_eq!(pool_id, "pxe");
        assert_eq!(ip, Ipv4Addr::new(10, 0, 1, 10));
    }
}
