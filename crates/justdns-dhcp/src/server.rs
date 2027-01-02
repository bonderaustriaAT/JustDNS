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
use crate::lease::{normalize_hostname, DhcpEventType, Lease, LeaseStore, now_secs};
use crate::netmode::{self, default_gateway};
use crate::pool;
use crate::probe;

/// Wartezeit je Konflikt-Ping.
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(200);
/// Hoechstens so viele Adressen je Anfrage pruefen.
const MAX_PROBE_TRIES: usize = 5;
/// Konfliktadresse so lange sperren.
const CONFLICT_BLOCK_SECS: u64 = 3600;

/// DNS-Registrierungs-Callback: (hostname, ip, eintragen_oder_entfernen)
pub type DnsCallback = Arc<dyn Fn(&str, Ipv4Addr, bool) + Send + Sync>;

/// Pro-MAC Rate-Limit: max Pakete je Zeitfenster.
const RATE_LIMIT_WINDOW_SECS: u64 = 1;
const RATE_LIMIT_MAX_PER_WINDOW: u32 = 10;
const RATE_LIMIT_MAP_CAP: usize = 4096;

pub struct DhcpServer {
    config: Arc<ArcSwap<DhcpConfig>>,
    leases: LeaseStore,
    server_ip: Ipv4Addr,
    /// Je Pool einmal ermittelte Absenderadresse.
    server_ips: std::sync::RwLock<std::collections::HashMap<String, Ipv4Addr>>,
    serving: Arc<std::sync::atomic::AtomicBool>,
    stop_tx: watch::Sender<bool>,
    dns_callback: std::sync::RwLock<Option<DnsCallback>>,
    rate_limits: std::sync::Mutex<std::collections::HashMap<MacAddr, (u32, u64)>>,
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
    pub fn new(
        config: Arc<ArcSwap<DhcpConfig>>,
        server_ip: Ipv4Addr,
        serving: Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        let (stop_tx, _) = watch::channel(false);
        let leases = LeaseStore::new();
        leases.load_static(&config.load().static_leases);
        Self {
            config,
            leases,
            server_ip,
            server_ips: std::sync::RwLock::new(std::collections::HashMap::new()),
            serving,
            stop_tx,
            dns_callback: std::sync::RwLock::new(None),
            rate_limits: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    pub fn set_dns_callback(&self, cb: DnsCallback) {
        *self.dns_callback.write().unwrap() = Some(cb);
    }

    /// A-Record fuer einen Lease eintragen. Ohne gemeldeten Hostnamen gibt es
    /// keinen Namen, unter dem der Eintrag stehen koennte.
    pub fn register_dns(&self, hostname: &str, ip: Ipv4Addr) {
        self.dns_update(hostname, ip, true);
    }

    pub fn unregister_dns(&self, hostname: &str, ip: Ipv4Addr) {
        self.dns_update(hostname, ip, false);
    }

    fn dns_update(&self, hostname: &str, ip: Ipv4Addr, add: bool) {
        if !self.config.load().dns_registration {
            return;
        }
        let Some(name) = normalize_hostname(hostname) else {
            return;
        };
        if let Some(ref cb) = *self.dns_callback.read().unwrap() {
            cb(&name, ip, add);
        }
    }

    /// Lease-Hostname, falls vorhanden, aus dem DNS nehmen.
    fn unregister_lease_dns(&self, lease: &Lease) {
        if let Some(ref h) = lease.hostname {
            self.unregister_dns(h, lease.ip);
        }
    }

    pub fn leases(&self) -> &LeaseStore {
        &self.leases
    }

    /// Adresse, unter der dieser Server im Netz des Pools erreichbar ist.
    /// Die eingestellte Adresse taugt nicht, wenn sie 0.0.0.0 ist: Clients
    /// koennten dann nicht verlaengern und bekaemen 0.0.0.0 als DNS.
    /// Einmal je Pool ermittelt, damit der Server Identifier zwischen
    /// Angebot und Bestaetigung nicht wechselt.
    fn server_ip_for(&self, pool: &DhcpPool) -> Ipv4Addr {
        if let Some(ip) = self.server_ips.read().unwrap().get(&pool.id) {
            return *ip;
        }
        let ip = self.resolve_server_ip(pool);
        self.server_ips
            .write()
            .unwrap()
            .insert(pool.id.clone(), ip);
        ip
    }

    fn resolve_server_ip(&self, pool: &DhcpPool) -> Ipv4Addr {
        // Nur brauchbar, wenn die Adresse im Netz des Pools liegt: sonst
        // liefert der Kernel die Adresse der Standardroute, und Option 54
        // und der DNS-Rueckfall zeigten in ein fremdes Netz.
        if let Some(ip) = netmode::local_addr_towards(pool.range_start) {
            if pool::subnet_contains(pool.range_start, pool.subnet_mask, ip) {
                return ip;
            }
        }
        if !self.server_ip.is_unspecified() {
            return self.server_ip;
        }
        // Relay-Fall: der Client erreicht uns ueber das Gateway, die
        // Adresse im eigenen Netz ist dann richtig.
        netmode::local_addr_towards(Ipv4Addr::new(192, 0, 2, 1)).unwrap_or(self.server_ip)
    }

    /// Gepruefte Adresse oder die naechste freie.
    fn free_ip(
        &self,
        cfg: &DhcpConfig,
        mac: &MacAddr,
        requested: Option<Ipv4Addr>,
        giaddr: Option<Ipv4Addr>,
        vendor_class: Option<&str>,
    ) -> Option<(Ipv4Addr, String)> {
        let mut tries = 0;
        // Adresse, die dieses Geraet schon hat: ein Ping darauf beantwortet
        // es selbst, das waere ein Konflikt gegen sich selbst.
        let own = self.leases.get_by_mac(mac).map(|l| l.ip);
        loop {
            let (ip, pool_id) =
                pool::allocate_ip(cfg, &self.leases, mac, requested, giaddr, vendor_class)?;
            if !cfg.conflict_detection || own == Some(ip) {
                return Some((ip, pool_id));
            }
            if tries >= MAX_PROBE_TRIES {
                warn!("{ip} wird ohne Pruefung vergeben: zu viele Konflikte");
                return Some((ip, pool_id));
            }
            if !probe::is_in_use(ip, PROBE_TIMEOUT) {
                return Some((ip, pool_id));
            }
            warn!("{ip} antwortet bereits, wird gesperrt");
            self.leases
                .declined
                .add(ip, now_secs() + CONFLICT_BLOCK_SECS);
            self.leases.log_event(
                DhcpEventType::Conflict,
                mac,
                ip,
                None,
                &pool_id,
                Some("Adresse im Netz belegt".into()),
            );
            tries += 1;
        }
    }

    pub fn reload_config(&self) {
        let cfg = self.config.load();
        self.leases.load_static(&cfg.static_leases);
        self.server_ips.write().unwrap().clear();
    }

    pub async fn run(&self) -> Result<(), DhcpError> {
        let socket = bind_dhcp_socket(self.config.load().interface.as_str())?;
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
                            // Der Konflikt-Ping blockiert: nicht auf dem
                            // Arbeitsstrang der gemeinsamen Laufzeit.
                            let reply = tokio::task::block_in_place(
                                || self.handle_packet(&buf[..len])
                            );
                            if let Some(response) = reply {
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
                    let expired = leases_cleanup.cleanup_expired();
                    if !expired.is_empty() {
                        debug!("{} abgelaufene Leases entfernt", expired.len());
                    }
                    for lease in &expired {
                        self.unregister_lease_dns(lease);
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

        {
            let now = now_secs();
            let mut rl = self.rate_limits.lock().unwrap_or_else(|e| e.into_inner());
            if rl.len() > RATE_LIMIT_MAP_CAP {
                rl.retain(|_, (_, ts)| now.saturating_sub(*ts) < RATE_LIMIT_WINDOW_SECS * 10);
            }
            let entry = rl.entry(mac.clone()).or_insert((0, now));
            if now.saturating_sub(entry.1) >= RATE_LIMIT_WINDOW_SECS {
                entry.0 = 1;
                entry.1 = now;
            } else {
                entry.0 += 1;
                if entry.0 > RATE_LIMIT_MAX_PER_WINDOW {
                    debug!("DHCP Rate-Limit: {mac} gedrosselt");
                    return None;
                }
            }
        }

        let msg_type = msg.opts().get(OptionCode::MessageType)?;
        let msg_type = match msg_type {
            DhcpOption::MessageType(t) => *t,
            _ => return None,
        };

        let cfg = self.config.load();
        if !cfg.enabled {
            return None;
        }
        // Nur der Hauptnode antwortet.
        if !self.serving.load(std::sync::atomic::Ordering::Relaxed) {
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
        let (ip, pool_id) = self.free_ip(cfg, mac, requested, giaddr, vendor_class)?;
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
        let (ip, pool_id) = self.free_ip(cfg, mac, requested, giaddr, vendor_class)?;
        let pool = cfg.pools.iter().find(|p| p.id == pool_id)?;

        let client_hostname = msg
            .opts()
            .get(OptionCode::Hostname)
            .and_then(|opt| match opt {
                DhcpOption::Hostname(h) => Some(h.clone()),
                _ => None,
            });

        let static_entry = cfg.static_leases.iter().find(|s| s.mac == *mac);
        let is_static = static_entry.is_some();
        let hostname_pinned = static_entry.is_some_and(|s| s.hostname_pinned);

        let hostname = if hostname_pinned {
            if let Some(prev) = self.leases.get_by_mac(mac) {
                prev.hostname.clone()
            } else {
                static_entry.and_then(|s| s.hostname.clone())
            }
        } else {
            client_hostname.clone()
        };

        if let Some(prev) = self.leases.get_by_mac(mac) {
            if prev.hostname != hostname {
                self.unregister_lease_dns(&prev);
            }
        }

        let lease = Lease {
            mac: mac.clone(),
            ip,
            hostname: hostname.clone(),
            granted_at: now_secs(),
            duration_secs: pool.lease_duration_secs,
            is_static,
            hostname_pinned,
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

        if let Some(ref h) = hostname {
            self.register_dns(h, ip);
        }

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
            self.unregister_lease_dns(&lease);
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
            self.unregister_lease_dns(&lease);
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
        let server_ip = self.server_ip_for(pool);
        let mut reply = Message::default();
        reply.set_opcode(Opcode::BootReply);
        reply.set_xid(request.xid());
        reply.set_yiaddr(offered_ip);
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
        opts.insert(DhcpOption::ServerIdentifier(server_ip));
        opts.insert(DhcpOption::AddressLeaseTime(pool.lease_duration_secs));
        opts.insert(DhcpOption::SubnetMask(pool.subnet_mask));

        // Ohne Gateway haetten Clients keine Route nach draussen. Der
        // Rueckfall taugt nur, wenn das Gateway im Netz des Pools liegt:
        // eines ausserhalb macht Clients funktionsunfaehig.
        let gateway = pool.gateway.or_else(|| {
            default_gateway()
                .filter(|gw| pool::subnet_contains(pool.range_start, pool.subnet_mask, *gw))
        });
        if let Some(gw) = gateway {
            opts.insert(DhcpOption::Router(vec![gw]));
        }

        let dns = if pool.dns_servers.is_empty() {
            vec![server_ip]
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

fn bind_dhcp_socket(interface: &str) -> Result<std::net::UdpSocket, std::io::Error> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.set_broadcast(true)?;
    socket.set_nonblocking(true)?;
    bind_to_interface(&socket, interface)?;
    let addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 67);
    socket.bind(&addr.into())?;
    Ok(socket.into())
}

/// Ohne Bindung antwortet der Server auf jeder Netzwerkkarte, auch Richtung WAN.
#[cfg(target_os = "linux")]
fn bind_to_interface(socket: &Socket, interface: &str) -> Result<(), std::io::Error> {
    if interface.is_empty() {
        info!("DHCP ohne feste Netzwerkkarte: antwortet auf allen");
        return Ok(());
    }
    if !netmode::interface_exists(interface) {
        warn!(interface, "Netzwerkkarte gibt es nicht, DHCP antwortet auf allen");
        return Ok(());
    }
    // Fehlende Rechte duerfen den Dienst nicht lahmlegen.
    if let Err(e) = socket.bind_device(Some(interface.as_bytes())) {
        warn!(interface, ?e, "Bindung an Netzwerkkarte nicht moeglich, DHCP antwortet auf allen");
        return Ok(());
    }
    info!(interface, "DHCP an Netzwerkkarte gebunden");
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn bind_to_interface(_socket: &Socket, interface: &str) -> Result<(), std::io::Error> {
    if !interface.is_empty() {
        warn!(interface, "Bindung an eine Netzwerkkarte nur unter Linux");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::StaticLease;
    use std::sync::Mutex;

    type Calls = Arc<Mutex<Vec<(String, Ipv4Addr, bool)>>>;

    fn test_pool() -> DhcpPool {
        DhcpPool {
            id: "p1".into(),
            name: "Test".into(),
            enabled: true,
            range_start: Ipv4Addr::new(10, 0, 0, 10),
            range_end: Ipv4Addr::new(10, 0, 0, 20),
            exclude_ranges: Vec::new(),
            subnet_mask: Ipv4Addr::new(255, 255, 255, 0),
            gateway: None,
            dns_servers: vec![Ipv4Addr::new(10, 0, 0, 1)],
            domain: None,
            lease_duration_secs: 3600,
            next_server: None,
            boot_filename: None,
            ntp_servers: Vec::new(),
            custom_options: Vec::new(),
            vendor_class_match: None,
        }
    }

    fn test_config(dns_registration: bool) -> DhcpConfig {
        DhcpConfig {
            enabled: true,
            interface: String::new(),
            pools: vec![test_pool()],
            static_leases: Vec::<StaticLease>::new(),
            conflict_detection: false,
            dns_registration,
            pool: None,
            subnet_mask: None,
            gateway: None,
            dns_servers: None,
            domain: None,
            lease_duration_secs: None,
        }
    }

    fn server_with(dns_registration: bool) -> (DhcpServer, Calls) {
        let cfg = Arc::new(ArcSwap::from_pointee(test_config(dns_registration)));
        let serving = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let server = DhcpServer::new(cfg, Ipv4Addr::new(10, 0, 0, 1), serving);
        let calls: Calls = Arc::new(Mutex::new(Vec::new()));
        let sink = calls.clone();
        server.set_dns_callback(Arc::new(move |host: &str, ip: Ipv4Addr, add: bool| {
            sink.lock().unwrap().push((host.to_owned(), ip, add));
        }));
        (server, calls)
    }

    fn request(mac: [u8; 6], hostname: Option<&str>) -> Message {
        let mut msg = Message::default();
        msg.set_opcode(Opcode::BootRequest);
        msg.set_chaddr(&mac);
        let opts = msg.opts_mut();
        opts.insert(DhcpOption::MessageType(MessageType::Request));
        if let Some(h) = hostname {
            opts.insert(DhcpOption::Hostname(h.to_owned()));
        }
        msg
    }

    #[test]
    fn ack_traegt_a_record_ein() {
        let (server, calls) = server_with(true);
        let mac = MacAddr([0xaa, 0, 0, 0, 0, 1]);
        let msg = request(mac.0, Some("Laptop.fritz.box"));
        let cfg = server.config.load_full();
        assert!(server
            .handle_request(&msg, &mac, &cfg, None, None)
            .is_some());
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "laptop");
        assert!(calls[0].2);
    }

    #[test]
    fn ack_ohne_hostname_traegt_nichts_ein() {
        let (server, calls) = server_with(true);
        let mac = MacAddr([0xaa, 0, 0, 0, 0, 2]);
        let msg = request(mac.0, None);
        server.handle_request(&msg, &mac, &server.config.load_full(), None, None);
        assert!(calls.lock().unwrap().is_empty());
    }

    #[test]
    fn schalter_aus_traegt_nichts_ein() {
        let (server, calls) = server_with(false);
        let mac = MacAddr([0xaa, 0, 0, 0, 0, 3]);
        let msg = request(mac.0, Some("laptop"));
        server.handle_request(&msg, &mac, &server.config.load_full(), None, None);
        assert!(calls.lock().unwrap().is_empty());
    }

    #[test]
    fn release_entfernt_a_record() {
        let (server, calls) = server_with(true);
        let mac = MacAddr([0xaa, 0, 0, 0, 0, 4]);
        let msg = request(mac.0, Some("nas-01"));
        server.handle_request(&msg, &mac, &server.config.load_full(), None, None);
        calls.lock().unwrap().clear();

        server.handle_release(&mac);
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "nas-01");
        assert!(!calls[0].2);
    }

    #[test]
    fn ablauf_entfernt_a_record() {
        let (server, calls) = server_with(true);
        let mac = MacAddr([0xaa, 0, 0, 0, 0, 5]);
        server.leases().upsert(Lease {
            mac: mac.clone(),
            ip: Ipv4Addr::new(10, 0, 0, 11),
            hostname: Some("Drucker".into()),
            granted_at: now_secs() - 7200,
            duration_secs: 3600,
            is_static: false,
            hostname_pinned: false,
            pool_id: "p1".into(),
        });
        for lease in &server.leases().cleanup_expired() {
            server.unregister_lease_dns(lease);
        }
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "drucker");
        assert_eq!(calls[0].1, Ipv4Addr::new(10, 0, 0, 11));
        assert!(!calls[0].2);
    }

    #[test]
    fn namenswechsel_entfernt_alten_a_record() {
        let (server, calls) = server_with(true);
        let mac = MacAddr([0xaa, 0, 0, 0, 0, 7]);
        let msg = request(mac.0, Some("alt"));
        server.handle_request(&msg, &mac, &server.config.load_full(), None, None);
        calls.lock().unwrap().clear();

        let msg = request(mac.0, Some("neu"));
        server.handle_request(&msg, &mac, &server.config.load_full(), None, None);
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "alt");
        assert!(!calls[0].2);
        assert_eq!(calls[1].0, "neu");
        assert!(calls[1].2);
    }

    #[test]
    fn verlaengerung_traegt_nicht_doppelt_aus() {
        let (server, calls) = server_with(true);
        let mac = MacAddr([0xaa, 0, 0, 0, 0, 8]);
        let msg = request(mac.0, Some("gleich"));
        server.handle_request(&msg, &mac, &server.config.load_full(), None, None);
        calls.lock().unwrap().clear();

        server.handle_request(&msg, &mac, &server.config.load_full(), None, None);
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].2);
    }

    #[test]
    fn pinned_hostname_nicht_ueberschrieben() {
        let (server, calls) = server_with(true);
        let mac = MacAddr([0xaa, 0, 0, 0, 0, 0x10]);

        let mut cfg = test_config(true);
        cfg.static_leases.push(StaticLease {
            mac: mac.clone(),
            ip: Ipv4Addr::new(10, 0, 0, 15),
            hostname: Some("pinned-name".into()),
            hostname_pinned: true,
            pool_id: Some("p1".into()),
        });
        server.config.store(Arc::new(cfg));
        server.leases().load_static(&server.config.load_full().static_leases);

        let msg = request(mac.0, Some("client-will-rename"));
        server.handle_request(&msg, &mac, &server.config.load_full(), None, None);

        let lease = server.leases().get_by_mac(&mac).unwrap();
        assert_eq!(lease.hostname.as_deref(), Some("pinned-name"));
        assert!(lease.hostname_pinned);

        let calls = calls.lock().unwrap();
        assert!(calls.iter().any(|c| c.0 == "pinned-name" && c.2));
        assert!(!calls.iter().any(|c| c.0 == "client-will-rename"));
    }

    #[test]
    fn decline_entfernt_a_record() {
        let (server, calls) = server_with(true);
        let mac = MacAddr([0xaa, 0, 0, 0, 0, 6]);
        let msg = request(mac.0, Some("tablet"));
        server.handle_request(&msg, &mac, &server.config.load_full(), None, None);
        calls.lock().unwrap().clear();

        server.handle_decline(&mac);
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert!(!calls[0].2);
    }
}
