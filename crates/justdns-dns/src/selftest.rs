// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! DNS-Selbsttest: eigene Listener per UDP und TCP fragen.
//!
//! Der Testname traegt ein Token je Prozess und wird direkt im Listener
//! beantwortet, vor Pipeline, Protokoll und Statistik. Kein Upstream, keine
//! Liste, keine Regel kann ihn scheitern lassen.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;

use hickory_proto::op::{Message, MessageType, Query, ResponseCode};
use hickory_proto::rr::{Name, RecordType};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};

/// Zeitgrenze je Anfrage.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Zone des Testnamens (`.invalid`, nie im echten DNS).
const SUFFIX: &str = "selftest.justdns.invalid.";

/// Zufallswert ohne eigene Abhaengigkeit (RandomState ist je Instanz zufaellig).
fn random_u64() -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(0);
    hasher.finish()
}

/// Testname dieses Prozesses.
fn probe_name() -> &'static Name {
    static NAME: OnceLock<Name> = OnceLock::new();
    NAME.get_or_init(|| {
        let token = random_u64();
        Name::from_ascii(format!("t{token:016x}.{SUFFIX}")).expect("valid self-test name")
    })
}

/// Antwort auf eine Testanfrage, sonst `None`.
pub fn answer(request: &Message) -> Option<Message> {
    if request.message_type != MessageType::Query || request.queries.len() != 1 {
        return None;
    }
    let query = &request.queries[0];
    if !query.name().eq_case(probe_name()) {
        return None;
    }
    let mut response = Message::query();
    response.metadata.id = request.id;
    response.metadata.message_type = MessageType::Response;
    response.metadata.op_code = request.op_code;
    response.metadata.recursion_desired = request.recursion_desired;
    response.metadata.recursion_available = true;
    response.metadata.response_code = ResponseCode::NoError;
    response.add_query(query.clone());
    Some(response)
}

/// [`answer`] fuer rohe Bytes, `None` bei fremder oder kaputter Anfrage.
pub fn answer_bytes(request: &[u8]) -> Option<Vec<u8>> {
    let request = Message::from_vec(request).ok()?;
    answer(&request)?.to_vec().ok()
}

/// Ziele fuer `listen`: Wildcard -> Loopback, sonst die Adresse selbst.
/// `[::]` zuerst ueber 127.0.0.1 (Dual-Stack), dann `::1`.
pub fn targets(listen: SocketAddr) -> Vec<SocketAddr> {
    let port = listen.port();
    match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => {
            vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)]
        }
        IpAddr::V6(ip) if ip.is_unspecified() => vec![
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
        ],
        ip => vec![SocketAddr::new(ip, port)],
    }
}

/// Ergebnis eines Durchlaufs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Failed(String),
}

/// UDP und TCP gegen `listen`. Ok, sobald ein Ziel auf einem der beiden
/// antwortet (volle TCP-Slots allein sind kein Ausfall).
pub async fn probe(listen: SocketAddr) -> Outcome {
    let mut last = String::from("no target");
    for target in targets(listen) {
        let udp = tokio::time::timeout(PROBE_TIMEOUT, probe_udp(target)).await;
        let udp = match udp {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(format!("udp {target}: {error}")),
            Err(_) => Err(format!("udp {target}: no answer within 2 s")),
        };
        let tcp = tokio::time::timeout(PROBE_TIMEOUT, probe_tcp(target)).await;
        let tcp = match tcp {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(format!("tcp {target}: {error}")),
            Err(_) => Err(format!("tcp {target}: no answer within 2 s")),
        };
        match (udp, tcp) {
            (Ok(()), _) | (_, Ok(())) => return Outcome::Ok,
            (Err(udp), Err(tcp)) => last = format!("{udp}; {tcp}"),
        }
    }
    Outcome::Failed(last)
}

fn request() -> io::Result<(u16, Vec<u8>)> {
    let mut message = Message::query();
    let id = random_u64() as u16;
    message.metadata.id = id;
    message.metadata.recursion_desired = true;
    message.add_query(Query::query(probe_name().clone(), RecordType::A));
    let bytes = message.to_vec().map_err(io::Error::other)?;
    Ok((id, bytes))
}

fn check(id: u16, bytes: &[u8]) -> io::Result<()> {
    let reply = Message::from_vec(bytes).map_err(io::Error::other)?;
    if reply.id != id || reply.message_type != MessageType::Response {
        return Err(io::Error::other("unexpected reply"));
    }
    if reply.response_code != ResponseCode::NoError {
        return Err(io::Error::other(format!("rcode {}", reply.response_code)));
    }
    Ok(())
}

async fn probe_udp(target: SocketAddr) -> io::Result<()> {
    let bind: SocketAddr = if target.is_ipv4() {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let socket = UdpSocket::bind(bind).await?;
    socket.connect(target).await?;
    let (id, bytes) = request()?;
    socket.send(&bytes).await?;
    let mut buffer = [0u8; 512];
    loop {
        let len = socket.recv(&mut buffer).await?;
        // Fremde Antwort (alte ID): weiter warten, Zeitgrenze kommt von aussen.
        if check(id, &buffer[..len]).is_ok() {
            return Ok(());
        }
    }
}

async fn probe_tcp(target: SocketAddr) -> io::Result<()> {
    let mut stream = TcpStream::connect(target).await?;
    let (id, bytes) = request()?;
    let len = u16::try_from(bytes.len()).map_err(io::Error::other)?;
    stream.write_all(&len.to_be_bytes()).await?;
    stream.write_all(&bytes).await?;
    stream.flush().await?;
    let mut length = [0u8; 2];
    stream.read_exact(&mut length).await?;
    let mut reply = vec![0u8; usize::from(u16::from_be_bytes(length))];
    stream.read_exact(&mut reply).await?;
    check(id, &reply)
}

/// Zaehlt Fehlschlaege, sagt wann DNS als ausgefallen gilt.
/// Ausgefallen: 3 Fehlschlaege in Folge, vor dem ersten Erfolg schon 2.
#[derive(Debug, Default)]
pub struct Tracker {
    failures: u32,
    seen_ok: bool,
}

impl Tracker {
    /// Ergebnis eintragen, `true` = ausgefallen.
    pub fn record(&mut self, ok: bool) -> bool {
        if ok {
            self.failures = 0;
            self.seen_ok = true;
        } else {
            self.failures = self.failures.saturating_add(1);
        }
        self.down()
    }

    pub fn down(&self) -> bool {
        let limit = if self.seen_ok { 3 } else { 2 };
        self.failures >= limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_listen_probes_loopback() {
        let v4: SocketAddr = "0.0.0.0:53".parse().unwrap();
        assert_eq!(targets(v4), vec!["127.0.0.1:53".parse().unwrap()]);
        let v6: SocketAddr = "[::]:5353".parse().unwrap();
        assert_eq!(
            targets(v6),
            vec![
                "127.0.0.1:5353".parse().unwrap(),
                "[::1]:5353".parse().unwrap()
            ]
        );
        let fixed: SocketAddr = "192.168.178.2:53".parse().unwrap();
        assert_eq!(targets(fixed), vec![fixed]);
    }

    #[test]
    fn only_the_process_token_is_answered() {
        let mut probe = Message::query();
        probe.metadata.id = 7;
        probe.add_query(Query::query(probe_name().clone(), RecordType::A));
        let reply = answer(&probe).expect("probe answered");
        assert_eq!(reply.id, 7);
        assert_eq!(reply.response_code, ResponseCode::NoError);
        assert_eq!(reply.message_type, MessageType::Response);

        let mut other = Message::query();
        other.add_query(Query::query(
            Name::from_ascii(format!("tdeadbeef.{SUFFIX}")).unwrap(),
            RecordType::A,
        ));
        assert!(answer(&other).is_none());
        let mut plain = Message::query();
        plain.add_query(Query::query(
            Name::from_ascii("example.com.").unwrap(),
            RecordType::A,
        ));
        assert!(answer(&plain).is_none());
    }

    #[test]
    fn tracker_tolerates_single_misses() {
        let mut t = Tracker::default();
        // Start: 2 Fehlschlaege ohne Erfolg reichen.
        assert!(!t.record(false));
        assert!(t.record(false));
        assert!(!t.record(true));
        // Danach erst 3 in Folge.
        assert!(!t.record(false));
        assert!(!t.record(false));
        assert!(t.record(false));
        assert!(!t.record(true));
    }
}
