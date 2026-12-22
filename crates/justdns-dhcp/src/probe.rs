// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Konflikterkennung: Adresse vor dem OFFER anpingen.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use socket2::{Domain, Protocol, Socket, Type};
use tracing::warn;

const ECHO_REQUEST: u8 = 8;
const ECHO_REPLY: u8 = 0;

/// Einmal gewarnt, danach wird nicht mehr versucht.
static BLOCKED: AtomicBool = AtomicBool::new(false);

/// True wenn jemand antwortet, die Adresse also belegt ist.
/// Ohne nutzbaren Socket immer false: lieber vergeben als blockieren.
pub fn is_in_use(ip: Ipv4Addr, timeout: Duration) -> bool {
    if BLOCKED.load(Ordering::Relaxed) {
        return false;
    }
    match ping(ip, timeout) {
        Ok(answered) => answered,
        Err(error) => {
            if !BLOCKED.swap(true, Ordering::Relaxed) {
                warn!(%error, "Konflikterkennung nicht moeglich, ICMP gesperrt");
            }
            false
        }
    }
}

/// Ob die Konflikterkennung gerade nutzbar ist.
pub fn is_available() -> bool {
    !BLOCKED.load(Ordering::Relaxed)
}

fn ping(ip: Ipv4Addr, timeout: Duration) -> std::io::Result<bool> {
    let (socket, with_ip_header) = icmp_socket()?;
    socket.set_read_timeout(Some(timeout))?;
    let ident = (std::process::id() & 0xffff) as u16;
    let packet = echo_request(ident, 1);
    socket.send_to(&packet, &SocketAddrV4::new(ip, 0).into())?;

    let deadline = std::time::Instant::now() + timeout;
    let mut buf = [std::mem::MaybeUninit::<u8>::uninit(); 256];
    loop {
        // Restzeit nachziehen: sonst wartet jedes fremde Paket erneut die
        // volle Zeit, und der Probe dauert ein Vielfaches davon.
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Ok(false);
        }
        socket.set_read_timeout(Some(left))?;
        match socket.recv_from(&mut buf) {
            Ok((len, from)) => {
                let bytes: Vec<u8> = buf[..len]
                    .iter()
                    .map(|b| unsafe { b.assume_init() })
                    .collect();
                let answered_by = from.as_socket_ipv4().map(|a| *a.ip());
                if answered_by == Some(ip) && is_echo_reply(&bytes, with_ip_header) {
                    return Ok(true);
                }
            }
            Err(error) => {
                return match error.kind() {
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => Ok(false),
                    _ => Err(error),
                };
            }
        }
    }
}

/// Erst der unprivilegierte ICMP-Socket, dann der rohe. Der rohe liefert
/// die Antwort mit IP-Kopf, der andere ohne.
fn icmp_socket() -> std::io::Result<(Socket, bool)> {
    match Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4)) {
        Ok(socket) => Ok((socket, false)),
        Err(_) => Socket::new(Domain::IPV4, Type::RAW, Some(Protocol::ICMPV4)).map(|s| (s, true)),
    }
}

/// Die Socket-Art steht beim Anlegen fest, der Kopf wird nicht geraten:
/// sonst gaelte ein Unreachable je nach Inhalt als Antwort.
fn is_echo_reply(bytes: &[u8], with_ip_header: bool) -> bool {
    if !with_ip_header {
        return bytes.first() == Some(&ECHO_REPLY);
    }
    let header = ((bytes.first().copied().unwrap_or(0) & 0x0f) as usize) * 4;
    bytes.len() > header && bytes[header] == ECHO_REPLY
}

fn echo_request(ident: u16, seq: u16) -> [u8; 8] {
    let mut packet = [0u8; 8];
    packet[0] = ECHO_REQUEST;
    packet[1] = 0;
    packet[4..6].copy_from_slice(&ident.to_be_bytes());
    packet[6..8].copy_from_slice(&seq.to_be_bytes());
    let sum = checksum(&packet);
    packet[2..4].copy_from_slice(&sum.to_be_bytes());
    packet
}

fn checksum(data: &[u8]) -> u16 {
    let mut sum = 0u32;
    let mut chunks = data.chunks_exact(2);
    for chunk in &mut chunks {
        sum += u16::from_be_bytes([chunk[0], chunk[1]]) as u32;
    }
    if let Some(&last) = chunks.remainder().first() {
        sum += (last as u32) << 8;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_of_echo_request_verifies() {
        let packet = echo_request(0x1234, 1);
        // Pruefsumme ueber das fertige Paket ergibt null.
        assert_eq!(checksum(&packet), 0);
    }

    #[test]
    fn echo_request_has_type_and_identifier() {
        let packet = echo_request(0xbeef, 7);
        assert_eq!(packet[0], ECHO_REQUEST);
        assert_eq!(u16::from_be_bytes([packet[4], packet[5]]), 0xbeef);
        assert_eq!(u16::from_be_bytes([packet[6], packet[7]]), 7);
    }

    #[test]
    fn reply_detected_without_ip_header() {
        assert!(is_echo_reply(&[ECHO_REPLY, 0, 0, 0], false));
    }

    #[test]
    fn reply_detected_behind_ip_header() {
        let mut packet = vec![0x45, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        packet.push(ECHO_REPLY);
        assert!(is_echo_reply(&packet, true));
    }

    #[test]
    fn echo_request_is_not_a_reply() {
        let mut packet = vec![0x45, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        packet.push(ECHO_REQUEST);
        assert!(!is_echo_reply(&packet, true));
    }

    #[test]
    fn unreachable_is_not_a_reply() {
        // Typ 3 ohne IP-Kopf: darf nicht als Antwort gelten.
        assert!(!is_echo_reply(&[3, 0, 0, 0, 0, 0, 0, 0], false));
    }

    #[test]
    fn unreachable_address_is_free() {
        // 192.0.2.0/24 ist fuer Doku reserviert, dort antwortet nichts.
        assert!(!is_in_use(
            Ipv4Addr::new(192, 0, 2, 123),
            Duration::from_millis(50)
        ));
    }
}
