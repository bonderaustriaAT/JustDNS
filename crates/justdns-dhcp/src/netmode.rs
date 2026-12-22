// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Netzwerkmodus des Containers. DHCP braucht Broadcasts vom LAN.

use std::net::{Ipv4Addr, UdpSocket};
use std::path::Path;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NetMode {
    /// Kein Container: native Installation, LXC.
    Native,
    /// Container teilt das Netz des Rechners.
    Host,
    /// Eigene Adresse im LAN: macvlan, ipvlan.
    OwnAddress,
    /// Docker-Bridge: Broadcasts kommen nicht an.
    Bridge,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetCheck {
    pub mode: NetMode,
    /// Nur bei Bridge false: dort kann DHCP nicht funktionieren.
    pub usable: bool,
}

impl NetCheck {
    pub fn blocked(&self) -> bool {
        !self.usable
    }
}

/// Erkennt den Modus. Gesperrt wird nur die eindeutige Bridge.
pub fn check() -> NetCheck {
    let mode = detect(
        in_container(),
        sees_host_interfaces(),
        has_bridge_address(),
    );
    NetCheck {
        mode,
        usable: mode != NetMode::Bridge,
    }
}

// Getrennt testbar.
fn detect(in_container: bool, host_interfaces: bool, bridge_addr: bool) -> NetMode {
    if !in_container {
        return NetMode::Native;
    }
    if host_interfaces {
        return NetMode::Host;
    }
    if bridge_addr {
        return NetMode::Bridge;
    }
    NetMode::OwnAddress
}

/// Docker, Podman, containerd. Ein Vergleich der Netz-Namensraeume taugt
/// nicht: im eigenen PID-Namensraum ist /proc/1 der Init des Containers,
/// der Vergleich ginge immer auf.
fn in_container() -> bool {
    if Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists() {
        return true;
    }
    std::fs::read_to_string("/proc/1/cgroup").is_ok_and(|text| has_container_cgroup(&text))
}

fn has_container_cgroup(text: &str) -> bool {
    ["docker", "containerd", "kubepods", "libpod", "crio"]
        .iter()
        .any(|marker| text.contains(marker))
}

/// Die Bruecken und Paare des Rechners sind nur im Host-Netz sichtbar.
fn sees_host_interfaces() -> bool {
    let Ok(entries) = std::fs::read_dir("/sys/class/net") else {
        return false;
    };
    entries.filter_map(Result::ok).any(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        is_host_interface(&name)
    })
}

fn is_host_interface(name: &str) -> bool {
    name == "docker0" || name.starts_with("veth") || name.starts_with("br-")
}

/// Alle Netzwerkkarten des Rechners, fuer die Auswahl in der Oberflaeche.
pub fn interfaces() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir("/sys/class/net") else {
        return Vec::new();
    };
    // /sys/class/net enthaelt auch Dateien wie bonding_masters.
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().join("address").exists())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "lo")
        .collect();
    names.sort();
    names
}

/// Ob es diese Netzwerkkarte gibt.
pub fn interface_exists(name: &str) -> bool {
    !name.is_empty()
        && Path::new("/sys/class/net")
            .join(name)
            .join("address")
            .exists()
}

/// Adresse aus 172.16.0.0/12 ohne weitere LAN-Adresse: Docker-Bridge.
fn has_bridge_address() -> bool {
    match local_addr_towards(Ipv4Addr::new(192, 0, 2, 1)) {
        Some(ip) => is_docker_bridge_range(ip),
        None => false,
    }
}

pub fn is_docker_bridge_range(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 172 && (16..=31).contains(&o[1])
}

/// Lokale Adresse, mit der der Kernel `target` ansprechen wuerde.
/// Verschickt nichts: UDP-connect setzt nur die Route.
pub fn local_addr_towards(target: Ipv4Addr) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((target, 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

/// Standard-Gateway aus der Routing-Tabelle des Kernels.
pub fn default_gateway() -> Option<Ipv4Addr> {
    let text = std::fs::read_to_string("/proc/net/route").ok()?;
    parse_default_gateway(&text)
}

fn parse_default_gateway(text: &str) -> Option<Ipv4Addr> {
    // Eine unerwartete Zeile darf die folgenden nicht verwerfen.
    let mut best: Option<(u32, Ipv4Addr)> = None;
    for line in text.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 7 || parts[1] != "00000000" {
            continue;
        }
        let Ok(raw) = u32::from_str_radix(parts[2], 16) else {
            continue;
        };
        let ip = Ipv4Addr::from(raw.swap_bytes());
        if ip.is_unspecified() {
            continue;
        }
        let metric = parts[6].parse::<u32>().unwrap_or(u32::MAX);
        if best.is_none_or(|(best_metric, _)| metric < best_metric) {
            best = Some((metric, ip));
        }
    }
    best.map(|(_, ip)| ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_without_container() {
        assert_eq!(detect(false, false, true), NetMode::Native);
    }

    #[test]
    fn host_interfaces_win_over_bridge_address() {
        assert_eq!(detect(true, true, true), NetMode::Host);
    }

    #[test]
    fn bridge_address_without_host_interfaces() {
        assert_eq!(detect(true, false, true), NetMode::Bridge);
    }

    #[test]
    fn container_markers_recognised() {
        assert!(has_container_cgroup("0::/docker/abc"));
        assert!(has_container_cgroup("0::/kubepods/besteffort/pod1"));
        assert!(!has_container_cgroup("0::/user.slice/user-1000.slice"));
    }

    #[test]
    fn host_interface_names() {
        assert!(is_host_interface("docker0"));
        assert!(is_host_interface("veth1a2b3c"));
        assert!(is_host_interface("br-9f8e7d"));
        assert!(!is_host_interface("eth0"));
        assert!(!is_host_interface("enp6s18"));
    }

    #[test]
    fn own_address_is_not_blocked() {
        let mode = detect(true, false, false);
        assert_eq!(mode, NetMode::OwnAddress);
        assert!(NetCheck { mode, usable: true }.usable);
    }

    #[test]
    fn only_bridge_is_blocked() {
        for (mode, usable) in [
            (NetMode::Native, true),
            (NetMode::Host, true),
            (NetMode::OwnAddress, true),
            (NetMode::Bridge, false),
        ] {
            assert_eq!(NetCheck { mode, usable }.blocked(), !usable);
        }
    }

    #[test]
    fn default_gateway_parsed_from_route_table() {
        let table = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
            eth0\t0014A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\n\
            eth0\t00000000\t0114A8C0\t0003\t0\t0\t0\t00000000\n";
        assert_eq!(
            parse_default_gateway(table),
            Some(Ipv4Addr::new(192, 168, 20, 1))
        );
    }

    #[test]
    fn lowest_metric_wins() {
        let table = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
            tun0\t00000000\t0A14A8C0\t0003\t0\t0\t50\t00000000\n\
            eth0\t00000000\t0114A8C0\t0003\t0\t0\t10\t00000000\n";
        assert_eq!(
            parse_default_gateway(table),
            Some(Ipv4Addr::new(192, 168, 20, 1))
        );
    }

    #[test]
    fn short_line_does_not_discard_later_routes() {
        let table = "Iface\tDestination\tGateway\n\
            kaputt\n\
            eth0\t00000000\t0114A8C0\t0003\t0\t0\t0\t00000000\n";
        assert_eq!(
            parse_default_gateway(table),
            Some(Ipv4Addr::new(192, 168, 20, 1))
        );
    }

    #[test]
    fn no_default_route_means_none() {
        let table = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
            eth0\t0014A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\n";
        assert_eq!(parse_default_gateway(table), None);
    }

    #[test]
    fn bridge_range_detected() {
        assert!(is_docker_bridge_range(Ipv4Addr::new(172, 17, 0, 2)));
        assert!(!is_docker_bridge_range(Ipv4Addr::new(192, 168, 20, 5)));
        assert!(!is_docker_bridge_range(Ipv4Addr::new(172, 32, 0, 1)));
    }
}
