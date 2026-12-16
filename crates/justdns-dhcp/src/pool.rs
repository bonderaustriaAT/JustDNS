// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::Ipv4Addr;

use crate::config::{DhcpConfig, MacAddr};
use crate::lease::LeaseStore;

/// Freie IP aus dem Pool suchen.
/// Strategie: vorherige IP bevorzugen, sonst erste freie.
pub fn allocate_ip(
    config: &DhcpConfig,
    leases: &LeaseStore,
    mac: &MacAddr,
    requested: Option<Ipv4Addr>,
) -> Option<Ipv4Addr> {
    // Statische Zuweisung hat Vorrang
    for s in &config.static_leases {
        if s.mac == *mac {
            return Some(s.ip);
        }
    }

    // Bestehender Lease (Renewal)
    if let Some(existing) = leases.get_by_mac(mac) {
        if config.pool.contains(existing.ip) {
            return Some(existing.ip);
        }
    }

    // Gewuenschte IP, falls im Pool und frei
    if let Some(req) = requested {
        if config.pool.contains(req) && !leases.is_ip_taken(req) {
            return Some(req);
        }
    }

    // Erste freie IP im Pool
    for ip in config.pool.iter() {
        if !leases.is_ip_taken(ip) {
            return Some(ip);
        }
    }

    None
}
