// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wait until the TXT values are visible on the zone's authoritative servers.

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use hickory_proto::op::{Message, Query};
use hickory_proto::rr::{Name, RData, RecordType};
use tracing::debug;

/// Public resolvers, only used to find the authoritative servers.
const RESOLVERS: [&str; 2] = ["1.1.1.1:53", "9.9.9.9:53"];
const QUERY_TIMEOUT: Duration = Duration::from_secs(3);
const STEP: Duration = Duration::from_secs(5);
const MAX_SERVERS: usize = 4;

fn query(server: SocketAddr, name: &Name, kind: RecordType, recursive: bool) -> Option<Message> {
    let mut message = Message::query();
    message.add_query(Query::query(name.clone(), kind));
    message.metadata.recursion_desired = recursive;
    let wire = message.to_vec().ok()?;
    let bind: SocketAddr = if server.is_ipv4() {
        "0.0.0.0:0".parse().ok()?
    } else {
        "[::]:0".parse().ok()?
    };
    let socket = UdpSocket::bind(bind).ok()?;
    socket.set_read_timeout(Some(QUERY_TIMEOUT)).ok()?;
    socket.send_to(&wire, server).ok()?;
    let mut buf = vec![0u8; 4096];
    let deadline = Instant::now() + QUERY_TIMEOUT;
    while Instant::now() < deadline {
        let (len, from) = socket.recv_from(&mut buf).ok()?;
        if from != server {
            continue;
        }
        let answer = Message::from_vec(&buf[..len]).ok()?;
        if answer.metadata.id == message.metadata.id {
            return Some(answer);
        }
    }
    None
}

fn resolve(name: &Name, kind: RecordType) -> Vec<RData> {
    for resolver in RESOLVERS {
        let Ok(server) = resolver.parse() else {
            continue;
        };
        if let Some(answer) = query(server, name, kind, true) {
            return answer.answers.into_iter().map(|r| r.data).collect();
        }
    }
    Vec::new()
}

/// Authoritative server addresses for `zone` (IPv4 only).
fn nameservers(zone: &str) -> Vec<SocketAddr> {
    let Ok(zone) = Name::from_ascii(format!("{zone}.")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for data in resolve(&zone, RecordType::NS) {
        let RData::NS(ns) = data else { continue };
        for addr in resolve(&ns.0, RecordType::A) {
            if let RData::A(a) = addr {
                out.push(SocketAddr::new(IpAddr::V4(a.0), 53));
                break;
            }
        }
        if out.len() >= MAX_SERVERS {
            break;
        }
    }
    out
}

fn has_value(server: SocketAddr, name: &Name, value: &str) -> bool {
    let Some(answer) = query(server, name, RecordType::TXT, false) else {
        return false;
    };
    answer.answers.iter().any(|record| match &record.data {
        RData::TXT(txt) => {
            let joined: Vec<u8> = txt
                .txt_data
                .iter()
                .flat_map(|part| part.iter().copied())
                .collect();
            joined == value.as_bytes()
        }
        _ => false,
    })
}

/// Outcome of the visibility check.
#[derive(Debug, PartialEq, Eq)]
pub enum Visibility {
    /// Every authoritative server answers with every value.
    Visible,
    /// Not everywhere before the timeout.
    TimedOut,
    /// Authoritative servers could not be found (e.g. port 53 blocked).
    Unknown,
}

/// Poll the authoritative servers of `zone` for each `(fqdn, value)`.
pub fn wait_visible(zone: &str, records: &[(String, String)], timeout: Duration) -> Visibility {
    let servers = nameservers(zone);
    if servers.is_empty() {
        return Visibility::Unknown;
    }
    let names: Vec<(Name, &str)> = records
        .iter()
        .filter_map(|(fqdn, value)| {
            Name::from_ascii(format!("{fqdn}."))
                .ok()
                .map(|name| (name, value.as_str()))
        })
        .collect();
    let start = Instant::now();
    loop {
        // Deadline checked per query, a sweep can be long.
        let all = servers.iter().all(|server| {
            names
                .iter()
                .all(|(name, value)| start.elapsed() < timeout && has_value(*server, name, value))
        });
        if all {
            debug!(zone, "TXT values visible on all authoritative servers");
            return Visibility::Visible;
        }
        if start.elapsed() >= timeout {
            return Visibility::TimedOut;
        }
        std::thread::sleep(STEP);
    }
}
