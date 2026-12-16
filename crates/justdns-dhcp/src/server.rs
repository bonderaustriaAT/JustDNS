// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;

use arc_swap::ArcSwap;
use dhcproto::v4::{DhcpOption, Message, MessageType, Opcode, OptionCode, Decodable, Decoder, Encodable, Encoder};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tracing::{debug, info, warn};

use crate::config::{DhcpConfig, MacAddr};
use crate::lease::{Lease, LeaseStore};
use crate::pool;

pub struct DhcpServer {
    config: Arc<ArcSwap<DhcpConfig>>,
    leases: LeaseStore,
    server_ip: Ipv4Addr,
    stop_tx: watch::Sender<bool>,
}

#[derive(Debug, thiserror::Error)]
pub enum DhcpError {
    #[error("Socket: {0}")]
    Socket(#[from] std::io::Error),
    #[error("kein Interface konfiguriert")]
    NoInterface,
    #[error("Pool erschoepft")]
    PoolExhausted,
}

impl DhcpServer {
    pub fn new(config: Arc<ArcSwap<DhcpConfig>>, server_ip: Ipv4Addr) -> Self {
        let (stop_tx, _) = watch::channel(false);
        let leases = LeaseStore::new();
        // Statische Leases laden
        leases.load_static(&config.load().static_leases);
        Self {
            config,
            leases,
            server_ip,
            stop_tx,
        }
    }

    pub fn leases(&self) -> &LeaseStore {
        &self.leases
    }

    /// Config-Aenderung uebernehmen (statische Leases neu laden).
    pub fn reload_config(&self) {
        let cfg = self.config.load();
        self.leases.load_static(&cfg.static_leases);
    }

    /// Server starten. Blockiert bis stop() oder Fehler.
    pub async fn run(&self) -> Result<(), DhcpError> {
        let socket = bind_dhcp_socket()?;
        let udp = UdpSocket::from_std(socket.into())?;
        let mut stop_rx = self.stop_tx.subscribe();
        let mut buf = vec![0u8; 1500];
        info!("DHCP-Server gestartet auf 0.0.0.0:67");

        // Cleanup-Timer: abgelaufene Leases alle 60s entfernen
        let leases_cleanup = self.leases.clone();
        let mut cleanup_interval = tokio::time::interval(std::time::Duration::from_secs(60));
        cleanup_interval.tick().await; // erster Tick sofort

        loop {
            tokio::select! {
                result = udp.recv_from(&mut buf) => {
                    match result {
                        Ok((len, _src)) => {
                            if let Some(response) = self.handle_packet(&buf[..len]) {
                                let dst = SocketAddr::V4(SocketAddrV4::new(
                                    Ipv4Addr::BROADCAST, 68
                                ));
                                let _ = udp.send_to(&response, dst).await;
                            }
                        }
                        Err(e) => warn!("DHCP recv: {e}"),
                    }
                }
                _ = cleanup_interval.tick() => {
                    let n = leases_cleanup.cleanup_expired();
                    if n > 0 {
                        debug!("{n} abgelaufene Leases entfernt");
                    }
                }
                _ = stop_rx.changed() => {
                    if *stop_rx.borrow() {
                        info!("DHCP-Server gestoppt");
                        return Ok(());
                    }
                }
            }
        }
    }

    pub fn stop(&self) {
        let _ = self.stop_tx.send(true);
    }

    fn handle_packet(&self, data: &[u8]) -> Option<Vec<u8>> {
        let msg = Message::decode(&mut Decoder::new(data)).ok()?;
        if msg.opcode() != Opcode::BootRequest {
            return None;
        }

        let mac = MacAddr::from_bytes(msg.chaddr())?;
        let msg_type = msg.opts().get(OptionCode::MessageType)?;
        let msg_type = match msg_type {
            DhcpOption::MessageType(t) => t.clone(),
            _ => return None,
        };

        let cfg = self.config.load();
        if !cfg.enabled {
            return None;
        }

        match msg_type {
            MessageType::Discover => self.handle_discover(&msg, &mac, &cfg),
            MessageType::Request => self.handle_request(&msg, &mac, &cfg),
            MessageType::Release => {
                self.handle_release(&mac);
                None
            }
            MessageType::Decline => {
                self.handle_decline(&mac);
                None
            }
            _ => None,
        }
    }

    fn handle_discover(
        &self,
        msg: &Message,
        mac: &MacAddr,
        cfg: &DhcpConfig,
    ) -> Option<Vec<u8>> {
        let requested = requested_ip(msg);
        let ip = pool::allocate_ip(cfg, &self.leases, mac, requested)?;

        debug!("DISCOVER von {mac} -> OFFER {ip}");
        Some(self.build_reply(msg, MessageType::Offer, ip, cfg))
    }

    fn handle_request(
        &self,
        msg: &Message,
        mac: &MacAddr,
        cfg: &DhcpConfig,
    ) -> Option<Vec<u8>> {
        let requested = requested_ip(msg).or(Some(Ipv4Addr::from(msg.yiaddr())));
        let ip = pool::allocate_ip(cfg, &self.leases, mac, requested)?;

        // Hostname aus Option 12
        let hostname = msg
            .opts()
            .get(OptionCode::Hostname)
            .and_then(|opt| match opt {
                DhcpOption::Hostname(h) => Some(h.clone()),
                _ => None,
            });

        let lease = Lease {
            mac: mac.clone(),
            ip,
            hostname,
            granted_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            duration_secs: cfg.lease_duration_secs,
            is_static: cfg.static_leases.iter().any(|s| s.mac == *mac),
        };
        self.leases.upsert(lease);

        debug!("REQUEST von {mac} -> ACK {ip}");
        Some(self.build_reply(msg, MessageType::Ack, ip, cfg))
    }

    fn handle_release(&self, mac: &MacAddr) {
        if let Some(lease) = self.leases.remove(mac) {
            debug!("RELEASE von {mac}, IP {} freigegeben", lease.ip);
        }
    }

    fn handle_decline(&self, mac: &MacAddr) {
        if let Some(lease) = self.leases.remove(mac) {
            debug!("DECLINE von {mac}, IP {} verworfen", lease.ip);
        }
    }

    fn build_reply(
        &self,
        request: &Message,
        msg_type: MessageType,
        offered_ip: Ipv4Addr,
        cfg: &DhcpConfig,
    ) -> Vec<u8> {
        let mut reply = Message::default();
        reply.set_opcode(Opcode::BootReply);
        reply.set_xid(request.xid());
        reply.set_yiaddr(offered_ip);
        reply.set_siaddr(self.server_ip);
        reply.set_flags(request.flags());
        reply.set_giaddr(request.giaddr());
        reply.set_chaddr(request.chaddr());

        let opts = reply.opts_mut();
        opts.insert(DhcpOption::MessageType(msg_type));
        opts.insert(DhcpOption::ServerIdentifier(self.server_ip));
        opts.insert(DhcpOption::AddressLeaseTime(cfg.lease_duration_secs));
        opts.insert(DhcpOption::SubnetMask(cfg.subnet_mask));

        let routers = vec![cfg.gateway];
        opts.insert(DhcpOption::Router(routers));

        let dns = if cfg.dns_servers.is_empty() {
            vec![self.server_ip]
        } else {
            cfg.dns_servers.clone()
        };
        opts.insert(DhcpOption::DomainNameServer(dns));

        if let Some(ref domain) = cfg.domain {
            opts.insert(DhcpOption::DomainName(domain.clone()));
        }

        // Renewal (T1) = 50%, Rebinding (T2) = 87.5%
        opts.insert(DhcpOption::Renewal(cfg.lease_duration_secs / 2));
        opts.insert(DhcpOption::Rebinding(
            cfg.lease_duration_secs * 7 / 8,
        ));

        let mut buf = Vec::new();
        reply.encode(&mut Encoder::new(&mut buf)).ok();
        buf
    }
}

/// Gewuenschte IP aus Option 50 lesen.
fn requested_ip(msg: &Message) -> Option<Ipv4Addr> {
    msg.opts()
        .get(OptionCode::RequestedIpAddress)
        .and_then(|opt| match opt {
            DhcpOption::RequestedIpAddress(ip) => Some(*ip),
            _ => None,
        })
}

/// UDP-Socket fuer DHCP (Port 67, Broadcast).
fn bind_dhcp_socket() -> Result<std::net::UdpSocket, std::io::Error> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.set_broadcast(true)?;
    socket.set_nonblocking(true)?;
    let addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 67);
    socket.bind(&addr.into())?;
    Ok(socket.into())
}
