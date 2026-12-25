// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The UDP and TCP listeners on port 53.
//!
//! Both transports decode the wire format into a [`Message`], run it through
//! the [`Pipeline`] and encode the reply back. UDP replies that outgrow the
//! client's advertised buffer are returned truncated so the client retries
//! over TCP, as DNS requires.

use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use hickory_proto::op::{Message, MessageType};
use std::sync::Mutex;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::Semaphore;
use tokio_rustls::TlsAcceptor;
use tracing::{debug, warn};

use crate::net::{self, IdleTimeout};
use crate::observer::ClientTransport;
use crate::pipeline::Pipeline;
use crate::router::Resolve;
use crate::tls::TlsManager;

/// A UDP datagram large enough for an EDNS-advertised buffer.
const UDP_RECV_BUFFER: usize = 4096;
/// UDP queries answered at once; datagrams beyond this are dropped.
const MAX_UDP_IN_FLIGHT: usize = 2048;
/// Per-source-IP cap on concurrent UDP queries.
const MAX_UDP_PER_IP: usize = 128;
/// Absolute deadline for a TCP/DoT connection (even if not idle).
const TCP_ABSOLUTE_DEADLINE: Duration = Duration::from_secs(120);

pub struct Server<R> {
    pipeline: Arc<Pipeline<R>>,
}

impl<R> Server<R>
where
    R: Resolve + Send + Sync + 'static,
{
    pub fn new(pipeline: Pipeline<R>) -> Self {
        Self {
            pipeline: Arc::new(pipeline),
        }
    }

    /// A shared handle to the pipeline, so the encrypted-DNS listeners (DoT/DoH)
    /// can run the same filtering and caching as the plain port-53 server.
    pub fn pipeline(&self) -> Arc<Pipeline<R>> {
        self.pipeline.clone()
    }

    /// Bind UDP and TCP on `addr` and serve until one listener fails.
    ///
    /// When `addr` is `[::]:port` (dual-stack), UDP is split into a separate
    /// IPv4 socket on `0.0.0.0:port` and an IPv6-only socket on `[::]:port`
    /// (`IPV6_V6ONLY=1`). This guarantees that the kernel picks the correct
    /// source address for UDP replies — without it, replies to ULA or
    /// link-local queries often leave with the wrong source and the client
    /// silently drops them. TCP keeps a single dual-stack listener because
    /// accepted connections inherit the correct local address.
    pub async fn run(self, addr: SocketAddr) -> io::Result<()> {
        let is_dual_stack = addr.ip().is_unspecified() && addr.is_ipv6();

        if is_dual_stack {
            let port = addr.port();
            let v4_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port);

            let v4_udp = match UdpSocket::bind(v4_addr).await {
                Ok(s) => Arc::new(s),
                Err(error) => {
                    bind_failed("udp4", v4_addr, &error);
                    return Err(error);
                }
            };
            let v6_udp = match bind_v6_only(port) {
                Ok(s) => Arc::new(s),
                Err(error) => {
                    bind_failed("udp6", addr, &error);
                    return Err(error);
                }
            };
            let tcp = match TcpListener::bind(addr).await {
                Ok(l) => l,
                Err(error) => {
                    bind_failed("tcp", addr, &error);
                    return Err(error);
                }
            };
            justdns_journal::ok(justdns_journal::Area::Dns, "listen")
                .key("dns")
                .detail(format!("dns udp4+udp6+tcp listening on {addr}"))
                .record();

            tokio::select! {
                result = serve_udp(v4_udp, self.pipeline.clone()) => result,
                result = serve_udp(v6_udp, self.pipeline.clone()) => result,
                result = serve_tcp(tcp, self.pipeline.clone()) => result,
            }
        } else {
            let udp = match UdpSocket::bind(addr).await {
                Ok(socket) => Arc::new(socket),
                Err(error) => {
                    bind_failed("udp", addr, &error);
                    return Err(error);
                }
            };
            let tcp = match TcpListener::bind(addr).await {
                Ok(listener) => listener,
                Err(error) => {
                    bind_failed("tcp", addr, &error);
                    return Err(error);
                }
            };
            justdns_journal::ok(justdns_journal::Area::Dns, "listen")
                .key("dns")
                .detail(format!("dns udp+tcp listening on {addr}"))
                .record();

            tokio::select! {
                result = serve_udp(udp, self.pipeline.clone()) => result,
                result = serve_tcp(tcp, self.pipeline.clone()) => result,
            }
        }
    }
}

fn bind_v6_only(port: u16) -> io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_only_v6(true)?;
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED), port).into())?;
    UdpSocket::from_std(socket.into())
}

fn bind_failed(proto: &str, addr: SocketAddr, error: &io::Error) {
    justdns_journal::fail(justdns_journal::Area::Dns, "listen")
        .key("dns")
        .force()
        .detail(format!("dns {proto} on {addr}: {error}"))
        .record();
}

/// Per-IP in-flight counter for UDP rate limiting.
struct IpBuckets {
    map: Mutex<HashMap<IpAddr, usize>>,
}

impl IpBuckets {
    fn new() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
        }
    }

    fn try_acquire(&self, ip: IpAddr) -> bool {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= 16_384 && !map.contains_key(&ip) {
            map.retain(|_, count| *count > 0);
            if map.len() >= 16_384 {
                return false;
            }
        }
        let count = map.entry(ip).or_insert(0);
        if *count >= MAX_UDP_PER_IP {
            return false;
        }
        *count += 1;
        true
    }

    fn release(&self, ip: IpAddr) {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = map.get_mut(&ip) {
            *count -= 1;
            if *count == 0 {
                map.remove(&ip);
            }
        }
    }
}

async fn serve_udp<R>(socket: Arc<UdpSocket>, pipeline: Arc<Pipeline<R>>) -> io::Result<()>
where
    R: Resolve + Send + Sync + 'static,
{
    let in_flight = Arc::new(Semaphore::new(MAX_UDP_IN_FLIGHT));
    let ip_buckets = Arc::new(IpBuckets::new());
    loop {
        let mut buffer = [0u8; UDP_RECV_BUFFER];
        let (len, peer) = match socket.recv_from(&mut buffer).await {
            Ok(received) => received,
            // Windows reports an ICMP port-unreachable for an earlier reply as a
            // reset on the next receive.
            Err(error) if error.kind() == ErrorKind::ConnectionReset => continue,
            Err(error) => {
                warn!(%error, "UDP receive failed, retrying");
                tokio::time::sleep(net::ERROR_BACKOFF).await;
                continue;
            }
        };
        let Ok(permit) = in_flight.clone().try_acquire_owned() else {
            if let Some(reply) = crate::selftest::answer_bytes(&buffer[..len]) {
                let _ = socket.try_send_to(&reply, peer);
                continue;
            }
            debug!(%peer, "UDP in-flight limit reached, dropping query");
            continue;
        };
        if !ip_buckets.try_acquire(peer.ip()) {
            debug!(%peer, "per-IP UDP limit reached, dropping query");
            continue;
        }
        let request = buffer[..len].to_vec();
        let socket = socket.clone();
        let pipeline = pipeline.clone();
        let buckets = ip_buckets.clone();
        let client_ip = peer.ip();
        tokio::spawn(async move {
            let _permit = permit;
            let reply = handle_datagram(&pipeline, &request, client_ip).await;
            buckets.release(client_ip);
            if let Some(reply) = reply {
                if let Err(error) = socket.send_to(&reply, peer).await {
                    crate::limited_warn!("failed to send UDP reply", %peer, %error);
                }
            }
        });
    }
}

async fn serve_tcp<R>(listener: TcpListener, pipeline: Arc<Pipeline<R>>) -> io::Result<()>
where
    R: Resolve + Send + Sync + 'static,
{
    let limit = net::connection_limit();
    loop {
        let (stream, peer, permit) = net::accept(&listener, &limit).await;
        let pipeline = pipeline.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let stream = IdleTimeout::new(stream, net::IDLE_TIMEOUT);
            match tokio::time::timeout(
                TCP_ABSOLUTE_DEADLINE,
                handle_stream(stream, &pipeline, peer.ip(), ClientTransport::Plain),
            )
            .await
            {
                Ok(Err(error)) => {
                    crate::limited_warn!("TCP connection ended on error", %peer, %error);
                }
                Err(_) => {
                    debug!(%peer, "TCP absolute deadline reached");
                }
                Ok(Ok(())) => {}
            }
        });
    }
}

/// Decode one datagram, answer it, and encode a reply sized for the client's
/// buffer. A reply that does not fit comes back truncated. Returns `None` when
/// the request cannot be decoded, since there is no id to answer with.
async fn handle_datagram<R>(
    pipeline: &Pipeline<R>,
    request: &[u8],
    client: IpAddr,
) -> Option<Vec<u8>>
where
    R: Resolve + Send + Sync + 'static,
{
    let request = match Message::from_vec(request) {
        Ok(request) => request,
        Err(error) => {
            crate::limited_warn!("dropping undecodable UDP request", %error);
            return None;
        }
    };
    // Never answer a response (reflection loop between resolvers).
    if request.message_type == MessageType::Response {
        return None;
    }
    // Selbsttest: vor Ausfallprobe, Pipeline und Protokoll.
    if let Some(reply) = crate::selftest::answer(&request) {
        return reply.to_vec().ok();
    }
    if pipeline.draining() {
        return None;
    }

    // Clamp the advertised payload: non-EDNS is capped at 512 (RFC 1035),
    // EDNS at min(requested, 4096) to limit amplification.
    let raw_max = usize::from(request.max_payload());
    let max_payload = if request.edns.is_some() {
        raw_max.min(4096)
    } else {
        raw_max.min(512)
    };
    let response = pipeline
        .handle_on(&request, client, ClientTransport::Plain)
        .await;

    let encoded = response.to_vec().ok()?;
    if encoded.len() <= max_payload {
        return Some(encoded);
    }

    response.truncate().to_vec().ok()
}

/// Serve DNS-over-TLS (RFC 7858) on `addr`: a TLS-wrapped, length-framed TCP
/// stream. The same wire handling as plain TCP runs over the decrypted stream,
/// and the peer address is the real client IP, so per-device policies apply
/// unchanged. The server config is read per connection, so a certificate change
/// takes effect for new connections without rebinding.
pub async fn serve_dot<R>(
    addr: SocketAddr,
    pipeline: Arc<Pipeline<R>>,
    tls: Arc<TlsManager>,
) -> io::Result<()>
where
    R: Resolve + Send + Sync + 'static,
{
    let listener = TcpListener::bind(addr).await?;
    let limit = net::connection_limit();
    loop {
        let (stream, peer, permit) = net::accept(&listener, &limit).await;
        let pipeline = pipeline.clone();
        let acceptor = TlsAcceptor::from(tls.dot_config());
        tokio::spawn(async move {
            let _permit = permit;
            let stream = IdleTimeout::new(stream, net::IDLE_TIMEOUT);
            let stream =
                match tokio::time::timeout(net::HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await {
                    Ok(Ok(stream)) => stream,
                    Ok(Err(error)) => {
                        crate::limited_warn!("DoT TLS handshake failed", %peer, %error);
                        return;
                    }
                    Err(_) => {
                        debug!(%peer, "DoT TLS handshake timed out");
                        return;
                    }
                };
            match tokio::time::timeout(
                TCP_ABSOLUTE_DEADLINE,
                handle_stream(stream, &pipeline, peer.ip(), ClientTransport::Dot),
            )
            .await
            {
                Ok(Err(error)) => {
                    crate::limited_warn!("DoT connection ended on error", %peer, %error);
                }
                Err(_) => {
                    debug!(%peer, "DoT absolute deadline reached");
                }
                Ok(Ok(())) => {}
            }
        });
    }
}

/// A DNS-over-TCP connection: each message is framed by a two-byte length. The
/// stream is generic so the same handler serves plain TCP and the decrypted DoT
/// stream.
async fn handle_stream<R, S>(
    mut stream: S,
    pipeline: &Pipeline<R>,
    client: IpAddr,
    transport: ClientTransport,
) -> io::Result<()>
where
    R: Resolve + Send + Sync + 'static,
    S: AsyncRead + AsyncWrite + Unpin,
{
    loop {
        let mut length = [0u8; 2];
        match stream.read_exact(&mut length).await {
            Ok(_) => {}
            // The normal end of a connection, waiting for the next message: a clean
            // close is `UnexpectedEof`, but many clients just drop the idle socket
            // with a TCP RST (`ConnectionReset`/`ConnectionAborted`) instead of a
            // graceful shutdown. The idle timeout (`TimedOut`) ends it the same way.
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::UnexpectedEof
                        | ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::TimedOut
                ) =>
            {
                return Ok(());
            }
            Err(error) => return Err(error),
        }

        let mut request = vec![0u8; usize::from(u16::from_be_bytes(length))];
        stream.read_exact(&mut request).await?;

        let request = match Message::from_vec(&request) {
            Ok(request) => request,
            Err(error) => {
                crate::limited_warn!("closing TCP connection after undecodable request", %error);
                return Ok(());
            }
        };
        if request.message_type == MessageType::Response {
            return Ok(());
        }
        // Selbsttest: vor Ausfallprobe, Pipeline und Protokoll.
        let response = match crate::selftest::answer(&request) {
            Some(reply) => reply,
            None if pipeline.draining() => return Ok(()),
            None => pipeline.handle_on(&request, client, transport).await,
        };
        let Ok(encoded) = response.to_vec() else {
            return Ok(());
        };
        let length = match u16::try_from(encoded.len()) {
            Ok(n) => n,
            Err(_) => {
                tracing::error!(len = encoded.len(), "TCP-Antwort ueberschreitet 64 KiB, Verbindung wird geschlossen");
                return Ok(());
            }
        };
        stream.write_all(&length.to_be_bytes()).await?;
        stream.write_all(&encoded).await?;
        stream.flush().await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::Ipv4Addr;

    const CLIENT: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    use hickory_proto::ProtoError;
    use hickory_proto::op::DnsResponse;
    use hickory_proto::op::{MessageType, Query, ResponseCode};
    use hickory_proto::rr::rdata::A;
    use hickory_proto::rr::{Name, RData, Record, RecordType};

    use crate::cache::DnsCache;
    use crate::router::{Resolved, Router};
    use crate::upstream::UpstreamMode;

    struct Mock {
        answers: usize,
    }

    impl Resolve for Mock {
        async fn resolve(
            &self,
            name: Name,
            _record_type: RecordType,
        ) -> Result<Resolved, ProtoError> {
            let mut message = Message::query();
            message.metadata.message_type = MessageType::Response;
            message.metadata.response_code = ResponseCode::NoError;
            for index in 0..self.answers {
                message.add_answer(Record::from_rdata(
                    name.clone(),
                    120,
                    RData::A(A(Ipv4Addr::new(10, 0, 0, index as u8))),
                ));
            }
            Ok(Resolved::anonymous(DnsResponse::from_message(message)?))
        }
    }

    fn pipeline(answers: usize) -> Pipeline<Router<Mock>> {
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![Mock { answers }]));
        Pipeline::new(DnsCache::new(100), router, Default::default())
    }

    fn request_bytes(record_type: RecordType) -> Vec<u8> {
        let mut message = Message::query();
        message.metadata.id = 1234;
        message.metadata.recursion_desired = true;
        message.add_query(Query::query(
            Name::from_ascii("example.com.").unwrap(),
            record_type,
        ));
        message.to_vec().unwrap()
    }

    #[tokio::test]
    async fn datagram_round_trip_preserves_id() {
        let pipe = pipeline(1);
        let reply = handle_datagram(&pipe, &request_bytes(RecordType::A), CLIENT)
            .await
            .expect("a reply");
        let decoded = Message::from_vec(&reply).unwrap();
        assert_eq!(decoded.id, 1234);
        assert_eq!(decoded.answers.len(), 1);
        assert!(!decoded.truncation);
    }

    #[tokio::test]
    async fn draining_drops_queries_until_the_deadline() {
        let options = crate::pipeline::PipelineOptions::default();
        let drain = options.drain_until.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![Mock { answers: 1 }]));
        let pipe = Pipeline::new(DnsCache::new(100), router, options);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        drain.store(now + 60_000, std::sync::atomic::Ordering::Relaxed);
        assert!(
            handle_datagram(&pipe, &request_bytes(RecordType::A), CLIENT)
                .await
                .is_none()
        );
        drain.store(now - 1, std::sync::atomic::Ordering::Relaxed);
        assert!(
            handle_datagram(&pipe, &request_bytes(RecordType::A), CLIENT)
                .await
                .is_some()
        );
    }

    #[tokio::test]
    async fn selftest_probe_passes_a_live_listener_even_while_draining() {
        use crate::selftest::{Outcome, probe};
        // Drain verwirft jede normale Anfrage: Erfolg geht nur ueber den Selbsttest.
        let options = crate::pipeline::PipelineOptions::default();
        options
            .drain_until
            .store(u64::MAX, std::sync::atomic::Ordering::Relaxed);
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![Mock { answers: 1 }]));
        let pipe = Pipeline::new(DnsCache::new(100), router, options);
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let addr: SocketAddr = (Ipv4Addr::LOCALHOST, port).into();
        tokio::spawn(Server::new(pipe).run(addr));
        let mut outcome = Outcome::Failed(String::new());
        for _ in 0..50 {
            outcome = probe(addr).await;
            if outcome == Outcome::Ok {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(outcome, Outcome::Ok);
        // Normale Anfrage bleibt verworfen.
        assert!(
            handle_datagram(&pipe_draining(), &request_bytes(RecordType::A), CLIENT)
                .await
                .is_none()
        );
    }

    fn pipe_draining() -> Pipeline<Router<Mock>> {
        let options = crate::pipeline::PipelineOptions::default();
        options
            .drain_until
            .store(u64::MAX, std::sync::atomic::Ordering::Relaxed);
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![Mock { answers: 1 }]));
        Pipeline::new(DnsCache::new(100), router, options)
    }

    #[tokio::test]
    async fn selftest_probe_fails_without_a_listener() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let addr: SocketAddr = (Ipv4Addr::LOCALHOST, port).into();
        assert!(matches!(
            crate::selftest::probe(addr).await,
            crate::selftest::Outcome::Failed(_)
        ));
    }

    #[tokio::test]
    async fn oversized_datagram_is_truncated() {
        // Many answers overflow the 512-byte default UDP buffer.
        let pipe = pipeline(60);
        let reply = handle_datagram(&pipe, &request_bytes(RecordType::A), CLIENT)
            .await
            .expect("a reply");
        assert!(reply.len() <= 512);
        let decoded = Message::from_vec(&reply).unwrap();
        assert!(decoded.truncation);
        assert!(decoded.answers.is_empty());
        assert_eq!(decoded.id, 1234);
    }

    #[tokio::test]
    async fn stream_round_trip_is_length_framed() {
        // The generic handler must serve a length-framed exchange over any
        // async stream (here an in-memory duplex standing in for a TLS stream).
        let pipe = pipeline(1);
        let (mut client, server) = tokio::io::duplex(4096);

        let handler = tokio::spawn(async move {
            handle_stream(server, &pipe, CLIENT, ClientTransport::Plain).await
        });

        let request = request_bytes(RecordType::A);
        let length = u16::try_from(request.len()).unwrap().to_be_bytes();
        client.write_all(&length).await.unwrap();
        client.write_all(&request).await.unwrap();
        client.flush().await.unwrap();

        let mut reply_length = [0u8; 2];
        client.read_exact(&mut reply_length).await.unwrap();
        let mut reply = vec![0u8; usize::from(u16::from_be_bytes(reply_length))];
        client.read_exact(&mut reply).await.unwrap();

        let decoded = Message::from_vec(&reply).unwrap();
        assert_eq!(decoded.id, 1234);
        assert_eq!(decoded.answers.len(), 1);

        // Closing the client ends the connection cleanly.
        drop(client);
        handler.await.unwrap().expect("clean close");
    }

    /// A stream that fails every read with `ConnectionReset`, standing in for a
    /// client that drops its idle TCP connection with a reset instead of a clean
    /// shutdown. Writes are a sink so the handler never blocks on them.
    struct ResetOnRead;

    impl AsyncRead for ResetOnRead {
        fn poll_read(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            _buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Err(io::Error::from(ErrorKind::ConnectionReset)))
        }
    }

    impl AsyncWrite for ResetOnRead {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<io::Result<usize>> {
            std::task::Poll::Ready(Ok(buf.len()))
        }
        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn a_reset_while_waiting_for_the_next_message_is_a_clean_close() {
        // A client that resets its idle connection ends it normally, not with an
        // error the server should warn about.
        let pipe = pipeline(1);
        handle_stream(ResetOnRead, &pipe, CLIENT, ClientTransport::Plain)
            .await
            .expect("a reset between messages is a clean close, not an error");
    }

    #[tokio::test]
    async fn response_packets_are_not_answered() {
        let pipe = pipeline(1);
        let mut message = Message::from_vec(&request_bytes(RecordType::A)).unwrap();
        message.metadata.message_type = MessageType::Response;
        let bytes = message.to_vec().unwrap();
        assert!(handle_datagram(&pipe, &bytes, CLIENT).await.is_none());
    }

    #[tokio::test]
    async fn undecodable_datagram_is_dropped() {
        let pipe = pipeline(1);
        assert!(
            handle_datagram(&pipe, &[0xff, 0x00, 0x13], CLIENT)
                .await
                .is_none()
        );
    }
}
