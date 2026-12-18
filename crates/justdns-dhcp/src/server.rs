// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;

use arc_swap::ArcSwap;
use dhcproto::v4::{
    DhcpOption, Decodable, Decoder, Encodable, Encoder, Message, MessageType, Opcode, OptionCode,
};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tracing::{debug, info, warn};

use crate::config::{DhcpConfig, DhcpPool, MacAddr};
use dhcproto::v4::relay::{RelayCode, RelayInfo};
use crate::lease::{DhcpEventType, Lease, LeaseStore, now_secs};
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

    pub fn reload_config(&self) {
        let cfg = self.config.load();
        self.leases.load_static(&cfg.static_leases);
    }

    pub async fn run(&self) -> Result<(), DhcpError> {
        let socket = bind_dhcp_socket()?;
        let udp = UdpSocket::from_std(socket)?;
        let mut stop_rx = self.stop_tx.subscribe();
        let mut buf = vec![0u8; 1500];
        info!("DHCP-Server gestartet auf 0.0.0.0:67");

        let leases_cleanup = self.leases.clone();
        let mut cleanup_interval = tokio::time::interval(std::time::Duration::from_secs(60));
        cleanup_interval.tick().await;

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
                    leases_cleanup.declined.cleanup();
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
            DhcpOption::MessageType(t) => *t,
            _ => return None,
        };

        let cfg = self.config.load();
        if !cfg.enabled {
            return None;
        }

        // Option 82 (Relay Agent Info) -> giaddr bestimmen
        let giaddr = extract_giaddr(&msg);
        let vendor_class = extract_vendor_class(&msg);

        match msg_type {
            MessageType::Discover => self.handle_discover(&msg, &mac, &cfg, giaddr, vendor_class.as_deref()),
            MessageType::Request => self.handle_request(&msg, &mac, &cfg, giaddr, vendor_class.as_deref()),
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
        giaddr: Option<Ipv4Addr>,
        vendor_class: Option<&str>,
    ) -> Option<Vec<u8>> {
        let requested = requested_ip(msg);
        let (ip, pool_id) = pool::allocate_ip(cfg, &self.leases, mac, requested, giaddr, vendor_class)?;
        let pool = cfg.pools.iter().find(|p| p.id == pool_id)?;

        self.leases.log_event(DhcpEventType::Discover, mac, ip, None, &pool_id, None);

        debug!("DISCOVER von {mac} -> OFFER {ip} (Pool: {})", pool.name);
        self.leases.log_event(DhcpEventType::Offer, mac, ip, None, &pool_id, None);
        Some(self.build_reply(msg, MessageType::Offer, ip, pool))
    }

    fn handle_request(
        &self,
        msg: &Message,
        mac: &MacAddr,
        cfg: &DhcpConfig,
        giaddr: Option<Ipv4Addr>,
        vendor_class: Option<&str>,
    ) -> Option<Vec<u8>> {
        let requested = requested_ip(msg).or(Some(msg.yiaddr()));
        let (ip, pool_id) = pool::allocate_ip(cfg, &self.leases, mac, requested, giaddr, vendor_class)?;
        let pool = cfg.pools.iter().find(|p| p.id == pool_id)?;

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
            hostname: hostname.clone(),
            granted_at: now_secs(),
            duration_secs: pool.lease_duration_secs,
            is_static: cfg.static_leases.iter().any(|s| s.mac == *mac),
            pool_id: pool_id.clone(),
        };
        self.leases.upsert(lease);

        self.leases.log_event(
            DhcpEventType::Ack,
            mac,
            ip,
            hostname.as_deref(),
            &pool_id,
            None,
        );

        debug!("REQUEST von {mac} -> ACK {ip} (Pool: {})", pool.name);
        Some(self.build_reply(msg, MessageType::Ack, ip, pool))
    }

    fn handle_release(&self, mac: &MacAddr) {
        if let Some(lease) = self.leases.remove(mac) {
            self.leases.log_event(
                DhcpEventType::Release,
                mac,
                lease.ip,
                lease.hostname.as_deref(),
                &lease.pool_id,
                None,
            );
            debug!("RELEASE von {mac}, IP {} freigegeben", lease.ip);
        }
    }

    fn handle_decline(&self, mac: &MacAddr) {
        if let Some(lease) = self.leases.remove(mac) {
            // IP fuer 1h sperren
            self.leases.declined.add(lease.ip, now_secs() + 3600);
            self.leases.log_event(
                DhcpEventType::Decline,
                mac,
                lease.ip,
                lease.hostname.as_deref(),
                &lease.pool_id,
                Some("IP 1h gesperrt".into()),
            );
            debug!("DECLINE von {mac}, IP {} fuer 1h gesperrt", lease.ip);
        }
    }

    fn build_reply(
        &self,
        request: &Message,
        msg_type: MessageType,
        offered_ip: Ipv4Addr,
        pool: &DhcpPool,
    ) -> Vec<u8> {
        let mut reply = Message::default();
        reply.set_opcode(Opcode::BootReply);
        reply.set_xid(request.xid());
        reply.set_yiaddr(offered_ip);
        reply.set_siaddr(self.server_ip);
        reply.set_flags(request.flags());
        reply.set_giaddr(request.giaddr());
        reply.set_chaddr(request.chaddr());

        // PXE: next-server + boot-filename
        if let Some(ns) = pool.next_server {
            reply.set_siaddr(ns);
        }
        if let Some(ref bf) = pool.boot_filename {
            reply.set_fname_str(bf);
        }

        let opts = reply.opts_mut();
        opts.insert(DhcpOption::MessageType(msg_type));
        opts.insert(DhcpOption::ServerIdentifier(self.server_ip));
        opts.insert(DhcpOption::AddressLeaseTime(pool.lease_duration_secs));
        opts.insert(DhcpOption::SubnetMask(pool.subnet_mask));

        if let Some(gw) = pool.gateway {
            opts.insert(DhcpOption::Router(vec![gw]));
        }

        let dns = if pool.dns_servers.is_empty() {
            vec![self.server_ip]
        } else {
            pool.dns_servers.clone()
        };
        opts.insert(DhcpOption::DomainNameServer(dns));

        if let Some(ref domain) = pool.domain {
            opts.insert(DhcpOption::DomainName(domain.clone()));
        }

        // NTP-Server (Option 42)
        if !pool.ntp_servers.is_empty() {
            opts.insert(DhcpOption::NtpServers(pool.ntp_servers.clone()));
        }

        // Custom Options
        for co in &pool.custom_options {
            opts.insert(DhcpOption::Unknown(dhcproto::v4::UnknownOption::new(
                OptionCode::Unknown(co.code),
                co.value.clone(),
            )));
        }

        // T1/T2
        opts.insert(DhcpOption::Renewal(pool.lease_duration_secs / 2));
        opts.insert(DhcpOption::Rebinding(pool.lease_duration_secs * 7 / 8));

        let mut buf = Vec::new();
        reply.encode(&mut Encoder::new(&mut buf)).ok();
        buf
    }
}

fn requested_ip(msg: &Message) -> Option<Ipv4Addr> {
    msg.opts()
        .get(OptionCode::RequestedIpAddress)
        .and_then(|opt| match opt {
            DhcpOption::RequestedIpAddress(ip) => Some(*ip),
            _ => None,
        })
}

/// giaddr aus dem Paket, ggf. ueber Option 82 (Relay Agent)
fn extract_giaddr(msg: &Message) -> Option<Ipv4Addr> {
    let gi = msg.giaddr();
    if gi != Ipv4Addr::UNSPECIFIED {
        return Some(gi);
    }
    // Option 82 Suboption 5 (Link Selection)
    if let Some(DhcpOption::RelayAgentInformation(info)) = msg.opts().get(OptionCode::RelayAgentInformation) {
        if let Some(RelayInfo::LinkSelection(addr)) = info.get(RelayCode::LinkSelection) {
            return Some(*addr);
        }
    }
    None
}

fn extract_vendor_class(msg: &Message) -> Option<String> {
    msg.opts()
        .get(OptionCode::ClassIdentifier)
        .and_then(|opt| match opt {
            DhcpOption::ClassIdentifier(vc) => Some(String::from_utf8_lossy(vc).into_owned()),
            _ => None,
        })
}

fn bind_dhcp_socket() -> Result<std::net::UdpSocket, std::io::Error> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.set_broadcast(true)?;
    socket.set_nonblocking(true)?;
    let addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 67);
    socket.bind(&addr.into())?;
    Ok(socket.into())
}
