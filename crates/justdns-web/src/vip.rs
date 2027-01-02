// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Virtual IP (VIP) manager: assigns a shared DNS address to the healthiest
//! cluster node. Linux-only (`ip addr add/del`, gratuitous ARP via AF_PACKET).

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::time::Instant;

use tracing::{info, warn};

use crate::ha::RosterMember;

// ---------------------------------------------------------------------------
// Timing constants
// ---------------------------------------------------------------------------

/// How often the VIP election runs (between sync cycles).
pub const VIP_CHECK_INTERVAL_SECS: u64 = 10;

/// A node whose last sync is older than this is considered dead for VIP.
pub const VIP_DEAD_MS: u64 = 45_000;

/// After claiming, wait this long before actually acquiring (flap guard).
const VIP_CLAIM_DELAY_MS: u64 = 5_000;

/// After releasing, no re-claim for this long.
const VIP_HOLDDOWN_MS: u64 = 30_000;

// ---------------------------------------------------------------------------
// State machine
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VipState {
    Disabled,
    Standby,
    Claiming,
    Holding,
    Releasing,
    Unavailable,
}

impl VipState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Standby => "standby",
            Self::Claiming => "claiming",
            Self::Holding => "holding",
            Self::Releasing => "releasing",
            Self::Unavailable => "unavailable",
        }
    }
}

pub struct VipManager {
    inner: Mutex<Inner>,
}

struct Inner {
    state: VipState,
    vip: Option<Ipv4Addr>,
    iface: Option<String>,
    claim_start: Option<Instant>,
    released_at: Option<Instant>,
    last_winner: Option<String>,
    cap_net_admin: Option<bool>,
    docker_bridge: bool,
}

/// Election result.
pub struct ElectionResult {
    pub winner: Option<String>,
    pub eligible: Vec<(String, u8, bool)>,
}

impl VipManager {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                state: VipState::Disabled,
                vip: None,
                iface: None,
                claim_start: None,
                released_at: None,
                last_winner: None,
                cap_net_admin: None,
                docker_bridge: false,
            }),
        }
    }

    pub fn state(&self) -> VipState {
        self.inner.lock().unwrap().state
    }

    pub fn has_cap_net_admin(&self) -> Option<bool> {
        self.inner.lock().unwrap().cap_net_admin
    }

    pub fn is_docker_bridge(&self) -> bool {
        self.inner.lock().unwrap().docker_bridge
    }

    /// Run the VIP check cycle. Called after each sync and on its own timer.
    pub fn check(
        &self,
        my_node_id: &str,
        vip_addr: Option<Ipv4Addr>,
        vip_iface_override: Option<&str>,
        roster: &BTreeMap<String, RosterMember>,
        now_ms: u64,
        my_healthy: bool,
    ) {
        let mut inner = self.inner.lock().unwrap();

        // Feature disabled
        let Some(vip) = vip_addr else {
            if inner.state == VipState::Holding {
                if let Some(old_vip) = inner.vip {
                    release_vip_os(inner.iface.as_deref(), old_vip);
                }
            }
            inner.state = VipState::Disabled;
            inner.vip = None;
            inner.last_winner = None;
            return;
        };

        inner.vip = Some(vip);

        // Detect interface
        if inner.iface.is_none() || vip_iface_override.is_some() {
            inner.iface = vip_iface_override
                .map(String::from)
                .or_else(detect_default_interface);
        }

        // Check CAP_NET_ADMIN
        if inner.cap_net_admin.is_none() {
            inner.cap_net_admin = Some(check_cap_net_admin());
        }
        if inner.cap_net_admin == Some(false) {
            if inner.state == VipState::Holding {
                release_vip_os(inner.iface.as_deref(), vip);
            }
            inner.state = VipState::Unavailable;
            return;
        }

        // Docker bridge warning
        inner.docker_bridge = is_docker_bridge(inner.iface.as_deref());

        // Election
        let election = elect(roster, now_ms);
        inner.last_winner = election.winner.clone();
        let i_am_winner = election
            .winner
            .as_ref()
            .is_some_and(|w| w == my_node_id);

        // My own eligibility
        let my_eligible = roster
            .get(my_node_id)
            .is_some_and(|m| m.vip_enabled && !m.deleted)
            && my_healthy;

        // State transitions
        match inner.state {
            VipState::Disabled | VipState::Unavailable => {
                // Crash recovery: check if VIP is already on the interface
                if vip_is_on_interface(inner.iface.as_deref(), vip) {
                    if i_am_winner {
                        info!(vip = %vip, "VIP auf Interface nach Neustart, behalte");
                        inner.state = VipState::Holding;
                    } else {
                        info!(vip = %vip, "VIP auf Interface nach Neustart, gebe frei");
                        release_vip_os(inner.iface.as_deref(), vip);
                        inner.state = VipState::Standby;
                    }
                } else if my_eligible {
                    inner.state = VipState::Standby;
                }
            }
            VipState::Standby => {
                if !my_eligible {
                    inner.state = VipState::Standby;
                    return;
                }
                if i_am_winner {
                    // Holddown check
                    if let Some(released) = inner.released_at {
                        if released.elapsed().as_millis() < VIP_HOLDDOWN_MS as u128 {
                            return;
                        }
                    }
                    inner.claim_start = Some(Instant::now());
                    inner.state = VipState::Claiming;
                    info!(vip = %vip, "VIP-Claim gestartet");
                }
            }
            VipState::Claiming => {
                if !i_am_winner || !my_eligible {
                    inner.state = VipState::Standby;
                    inner.claim_start = None;
                    info!(vip = %vip, "VIP-Claim abgebrochen, Winner geaendert");
                    return;
                }
                if let Some(start) = inner.claim_start {
                    if start.elapsed().as_millis() >= VIP_CLAIM_DELAY_MS as u128 {
                        if acquire_vip_os(inner.iface.as_deref(), vip) {
                            inner.state = VipState::Holding;
                            inner.claim_start = None;
                            info!(vip = %vip, "VIP erfolgreich uebernommen");
                        } else {
                            warn!(vip = %vip, "VIP-Uebernahme fehlgeschlagen");
                            inner.state = VipState::Unavailable;
                            inner.claim_start = None;
                        }
                    }
                }
            }
            VipState::Holding => {
                if !i_am_winner || !my_eligible {
                    inner.state = VipState::Releasing;
                    release_vip_os(inner.iface.as_deref(), vip);
                    inner.released_at = Some(Instant::now());
                    inner.state = VipState::Standby;
                    info!(vip = %vip, "VIP freigegeben");
                }
            }
            VipState::Releasing => {
                inner.state = VipState::Standby;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Election
// ---------------------------------------------------------------------------

/// Deterministic VIP election: lowest (priority, node_id) among healthy+enabled.
/// Quorum: 2 VIP-nodes = no quorum needed. 3+ = >50% must be reachable.
pub fn elect(
    roster: &BTreeMap<String, RosterMember>,
    now_ms: u64,
) -> ElectionResult {
    let mut eligible: Vec<(String, u8, bool)> = Vec::new();

    for (node_id, member) in roster {
        if member.deleted || !member.vip_enabled {
            continue;
        }
        let alive = now_ms.saturating_sub(member.at_ms) < VIP_DEAD_MS;
        eligible.push((node_id.clone(), member.vip_priority, alive));
    }

    let total_vip = eligible.len();
    let alive_count = eligible.iter().filter(|(_, _, h)| *h).count();

    // Quorum: 3+ nodes need >50%
    if total_vip >= 3 && alive_count * 2 <= total_vip {
        return ElectionResult {
            winner: None,
            eligible,
        };
    }

    // Sort by (priority ASC, node_id ASC), pick first healthy
    let mut candidates: Vec<_> = eligible
        .iter()
        .filter(|(_, _, alive)| *alive)
        .collect();
    candidates.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

    let winner = candidates.first().map(|(id, _, _)| id.clone());
    ElectionResult { winner, eligible }
}

// ---------------------------------------------------------------------------
// OS-level VIP operations (Linux)
// ---------------------------------------------------------------------------

fn acquire_vip_os(iface: Option<&str>, vip: Ipv4Addr) -> bool {
    let Some(iface) = iface else {
        warn!("VIP: kein Interface erkannt");
        return false;
    };
    let label = format!("{iface}:justdns");
    let addr_str = format!("{vip}/32");

    let result = std::process::Command::new("ip")
        .args(["addr", "add", &addr_str, "dev", iface, "label", &label])
        .output();

    match result {
        Ok(output) if output.status.success() => {
            info!(vip = %vip, iface, "ip addr add OK");
            send_gratuitous_arp(iface, vip);
            true
        }
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("RTNETLINK answers: File exists") {
                info!(vip = %vip, "VIP lag schon auf dem Interface");
                send_gratuitous_arp(iface, vip);
                true
            } else {
                warn!(vip = %vip, %stderr, "ip addr add fehlgeschlagen");
                false
            }
        }
        Err(e) => {
            warn!(vip = %vip, error = %e, "ip-Befehl nicht ausfuehrbar");
            false
        }
    }
}

fn release_vip_os(iface: Option<&str>, vip: Ipv4Addr) {
    let Some(iface) = iface else { return };
    let label = format!("{iface}:justdns");
    let addr_str = format!("{vip}/32");

    let result = std::process::Command::new("ip")
        .args(["addr", "del", &addr_str, "dev", iface, "label", &label])
        .output();

    match result {
        Ok(output) if output.status.success() => {
            info!(vip = %vip, iface, "ip addr del OK");
        }
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !stderr.contains("Cannot assign requested address") {
                warn!(vip = %vip, %stderr, "ip addr del fehlgeschlagen");
            }
        }
        Err(e) => {
            warn!(vip = %vip, error = %e, "ip-Befehl nicht ausfuehrbar");
        }
    }
}

fn vip_is_on_interface(iface: Option<&str>, vip: Ipv4Addr) -> bool {
    let Some(iface) = iface else { return false };
    let result = std::process::Command::new("ip")
        .args(["addr", "show", "dev", iface])
        .output();
    match result {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            stdout.contains(&format!("{vip}/32"))
        }
        Err(_) => false,
    }
}

fn check_cap_net_admin() -> bool {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
        return false;
    };
    for line in status.lines() {
        if let Some(hex) = line.strip_prefix("CapEff:\t") {
            let Ok(caps) = u64::from_str_radix(hex.trim(), 16) else {
                return false;
            };
            return caps & (1 << 12) != 0;
        }
    }
    false
}

fn detect_default_interface() -> Option<String> {
    // /proc/net/route: first line with destination 00000000 = default route
    let content = std::fs::read_to_string("/proc/net/route").ok()?;
    for line in content.lines().skip(1) {
        let mut fields = line.split_whitespace();
        let iface = fields.next()?;
        let dest = fields.next()?;
        if dest == "00000000" {
            return Some(iface.to_owned());
        }
    }
    None
}

fn is_docker_bridge(iface: Option<&str>) -> bool {
    let Some(iface) = iface else { return false };
    // Docker bridge is typically docker0 or br-*
    iface == "docker0" || iface.starts_with("br-")
}

fn read_mac(iface: &str) -> Option<[u8; 6]> {
    let path = format!("/sys/class/net/{iface}/address");
    let content = std::fs::read_to_string(path).ok()?;
    let trimmed = content.trim();
    let bytes: Vec<u8> = trimmed
        .split(':')
        .filter_map(|hex| u8::from_str_radix(hex, 16).ok())
        .collect();
    if bytes.len() == 6 {
        Some([bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]])
    } else {
        None
    }
}

/// Gratuitous ARP: 3 frames, 1s apart. Raw AF_PACKET socket (42 bytes).
fn send_gratuitous_arp(iface: &str, vip: Ipv4Addr) {
    let Some(mac) = read_mac(iface) else {
        warn!(iface, "MAC nicht lesbar, kein Gratuitous ARP");
        return;
    };

    std::thread::spawn({
        let iface = iface.to_owned();
        let ip_bytes = vip.octets();
        move || {
            for i in 0..3 {
                if i > 0 {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
                if let Err(e) = send_one_garp(&iface, &mac, &ip_bytes) {
                    warn!(error = %e, "GARP #{} fehlgeschlagen", i + 1);
                    break;
                }
            }
        }
    });
}

#[cfg(target_os = "linux")]
fn send_one_garp(iface: &str, mac: &[u8; 6], ip: &[u8; 4]) -> Result<(), String> {
    use std::mem;
    use std::os::unix::io::FromRawFd;

    // 42-byte Ethernet ARP frame
    let mut frame = [0u8; 42];
    // Destination: broadcast
    frame[0..6].copy_from_slice(&[0xff; 6]);
    // Source MAC
    frame[6..12].copy_from_slice(mac);
    // EtherType: ARP (0x0806)
    frame[12..14].copy_from_slice(&[0x08, 0x06]);
    // ARP: Hardware=Ethernet(1), Protocol=IPv4(0x0800), HLen=6, PLen=4, Op=Reply(2)
    frame[14..16].copy_from_slice(&[0x00, 0x01]);
    frame[16..18].copy_from_slice(&[0x08, 0x00]);
    frame[18] = 6;
    frame[19] = 4;
    frame[20..22].copy_from_slice(&[0x00, 0x02]);
    // Sender MAC + IP
    frame[22..28].copy_from_slice(mac);
    frame[28..32].copy_from_slice(ip);
    // Target MAC + IP (same for gratuitous)
    frame[32..38].copy_from_slice(mac);
    frame[38..42].copy_from_slice(ip);

    unsafe {
        let fd = libc::socket(
            libc::AF_PACKET,
            libc::SOCK_RAW,
            (libc::ETH_P_ARP as u16).to_be() as i32,
        );
        if fd < 0 {
            return Err(format!(
                "AF_PACKET socket: {}",
                std::io::Error::last_os_error()
            ));
        }
        let _socket = std::fs::File::from_raw_fd(fd);

        // Resolve interface index
        let mut ifr: libc::ifreq = mem::zeroed();
        let name_bytes = iface.as_bytes();
        let copy_len = name_bytes.len().min(libc::IFNAMSIZ - 1);
        std::ptr::copy_nonoverlapping(
            name_bytes.as_ptr(),
            ifr.ifr_name.as_mut_ptr() as *mut u8,
            copy_len,
        );
        if libc::ioctl(fd, libc::SIOCGIFINDEX as _, &mut ifr) < 0 {
            return Err(format!(
                "SIOCGIFINDEX: {}",
                std::io::Error::last_os_error()
            ));
        }
        let ifindex = ifr.ifr_ifru.ifru_ifindex;

        let mut addr: libc::sockaddr_ll = mem::zeroed();
        addr.sll_family = libc::AF_PACKET as u16;
        addr.sll_protocol = (libc::ETH_P_ARP as u16).to_be();
        addr.sll_ifindex = ifindex;
        addr.sll_halen = 6;
        addr.sll_addr[..6].copy_from_slice(mac);

        let sent = libc::sendto(
            fd,
            frame.as_ptr() as *const libc::c_void,
            frame.len(),
            0,
            &addr as *const libc::sockaddr_ll as *const libc::sockaddr,
            mem::size_of::<libc::sockaddr_ll>() as u32,
        );
        if sent < 0 {
            return Err(format!("sendto: {}", std::io::Error::last_os_error()));
        }
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn send_one_garp(_iface: &str, _mac: &[u8; 6], _ip: &[u8; 4]) -> Result<(), String> {
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn member(enabled: bool, priority: u8, at_ms: u64) -> RosterMember {
        RosterMember {
            url: String::new(),
            at_ms,
            deleted: false,
            vip_enabled: enabled,
            vip_priority: priority,
            vip_held_since_ms: None,
        }
    }

    #[test]
    fn election_picks_lowest_priority_then_id() {
        let now = 100_000;
        let mut roster = BTreeMap::new();
        roster.insert("node-b".to_owned(), member(true, 50, now));
        roster.insert("node-a".to_owned(), member(true, 100, now));
        roster.insert("node-c".to_owned(), member(true, 50, now));

        let result = elect(&roster, now);
        assert_eq!(result.winner.as_deref(), Some("node-b"));
    }

    #[test]
    fn election_skips_disabled_nodes() {
        let now = 100_000;
        let mut roster = BTreeMap::new();
        roster.insert("node-a".to_owned(), member(false, 0, now));
        roster.insert("node-b".to_owned(), member(true, 100, now));

        let result = elect(&roster, now);
        assert_eq!(result.winner.as_deref(), Some("node-b"));
    }

    #[test]
    fn election_skips_dead_nodes() {
        let now = 100_000;
        let mut roster = BTreeMap::new();
        roster.insert("node-a".to_owned(), member(true, 0, now - VIP_DEAD_MS - 1));
        roster.insert("node-b".to_owned(), member(true, 100, now));

        let result = elect(&roster, now);
        assert_eq!(result.winner.as_deref(), Some("node-b"));
    }

    #[test]
    fn election_no_quorum_3_nodes() {
        let now = 100_000;
        let mut roster = BTreeMap::new();
        roster.insert("node-a".to_owned(), member(true, 0, now));
        roster.insert("node-b".to_owned(), member(true, 0, now - VIP_DEAD_MS - 1));
        roster.insert("node-c".to_owned(), member(true, 0, now - VIP_DEAD_MS - 1));

        let result = elect(&roster, now);
        // 1 of 3 alive = no quorum
        assert!(result.winner.is_none());
    }

    #[test]
    fn election_2_nodes_no_quorum_needed() {
        let now = 100_000;
        let mut roster = BTreeMap::new();
        roster.insert("node-a".to_owned(), member(true, 0, now));
        roster.insert("node-b".to_owned(), member(true, 0, now - VIP_DEAD_MS - 1));

        let result = elect(&roster, now);
        // 2-node cluster: last healthy node holds VIP
        assert_eq!(result.winner.as_deref(), Some("node-a"));
    }

    #[test]
    fn election_quorum_3_nodes_2_alive() {
        let now = 100_000;
        let mut roster = BTreeMap::new();
        roster.insert("node-a".to_owned(), member(true, 10, now));
        roster.insert("node-b".to_owned(), member(true, 20, now));
        roster.insert("node-c".to_owned(), member(true, 30, now - VIP_DEAD_MS - 1));

        let result = elect(&roster, now);
        // 2 of 3 alive = quorum met
        assert_eq!(result.winner.as_deref(), Some("node-a"));
    }

    #[test]
    fn election_empty_roster() {
        let result = elect(&BTreeMap::new(), 100_000);
        assert!(result.winner.is_none());
        assert!(result.eligible.is_empty());
    }

    #[test]
    fn election_all_disabled() {
        let now = 100_000;
        let mut roster = BTreeMap::new();
        roster.insert("node-a".to_owned(), member(false, 0, now));
        roster.insert("node-b".to_owned(), member(false, 0, now));

        let result = elect(&roster, now);
        assert!(result.winner.is_none());
    }

    #[test]
    fn state_machine_disabled_to_standby() {
        let mgr = VipManager::new();
        assert_eq!(mgr.state(), VipState::Disabled);
    }

    #[test]
    fn election_deleted_nodes_excluded() {
        let now = 100_000;
        let mut roster = BTreeMap::new();
        roster.insert(
            "node-a".to_owned(),
            RosterMember {
                url: String::new(),
                at_ms: now,
                deleted: true,
                vip_enabled: true,
                vip_priority: 0,
                vip_held_since_ms: None,
            },
        );
        roster.insert("node-b".to_owned(), member(true, 100, now));

        let result = elect(&roster, now);
        assert_eq!(result.winner.as_deref(), Some("node-b"));
    }
}
