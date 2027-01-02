// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::Ipv4Addr;

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::Json;
use serde::{Deserialize, Serialize};
use tracing::info;

use justdns_audit::AuditEntry;
use justdns_dhcp::config::{
    CustomDhcpOption, DhcpPool, ExcludeRange, MacAddr, StaticLease, uuid_v4, validate_pools,
};
use justdns_dhcp::lease::{DhcpEvent, Lease};
use justdns_dhcp::service::DhcpService;

use super::{AppState, Identity, record};

type DhcpApiError = (StatusCode, String);

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 {
        return Err("ungerade Hex-Laenge".into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| format!("ungueltige Hex-Stelle: {}", &s[i..i + 2])))
        .collect()
}

fn detect_default_interface() -> String {
    if cfg!(target_os = "linux") {
        std::fs::read_to_string("/proc/net/route")
            .ok()
            .and_then(|content| {
                content.lines().skip(1).find_map(|line| {
                    let cols: Vec<&str> = line.split_whitespace().collect();
                    if cols.len() >= 2 && cols[1] == "00000000" {
                        Some(cols[0].to_owned())
                    } else {
                        None
                    }
                })
            })
            .unwrap_or_default()
    } else {
        String::new()
    }
}

fn bad(msg: &str) -> DhcpApiError {
    (StatusCode::BAD_REQUEST, msg.to_owned())
}

fn not_found(msg: &str) -> DhcpApiError {
    (StatusCode::NOT_FOUND, msg.to_owned())
}

// --- View-Typen ---

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DhcpView {
    pub enabled: bool,
    /// Netzwerkmodus und ob DHCP hier ueberhaupt laufen kann.
    pub net_mode: justdns_dhcp::NetMode,
    pub net_usable: bool,
    /// Falsch, wenn im Cluster ein anderer Node vergibt.
    pub serving: bool,
    pub interface: String,
    /// Auswahl fuer die Oberflaeche.
    pub interfaces: Vec<String>,
    /// Konflikterkennung ist eingeschaltet und ICMP nutzbar.
    pub conflict_detection_working: bool,
    pub conflict_detection: bool,
    pub dns_registration: bool,
    pub pools: Vec<PoolView>,
    pub static_leases: Vec<StaticLeaseView>,
    pub leases: Vec<LeaseView>,
    pub events: Vec<DhcpEvent>,
    pub pool_stats: Vec<PoolStat>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolView {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub range_start: String,
    pub range_end: String,
    pub exclude_ranges: Vec<ExcludeRangeView>,
    pub subnet_mask: String,
    pub gateway: Option<String>,
    pub dns_servers: Vec<String>,
    pub domain: Option<String>,
    pub lease_duration_secs: u32,
    pub next_server: Option<String>,
    pub boot_filename: Option<String>,
    pub ntp_servers: Vec<String>,
    pub custom_options: Vec<CustomOptionView>,
    pub vendor_class_match: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExcludeRangeView {
    pub start: String,
    pub end: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomOptionView {
    pub code: u8,
    pub value: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaticLeaseView {
    pub mac: String,
    pub ip: String,
    pub hostname: Option<String>,
    pub hostname_pinned: bool,
    pub pool_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaseView {
    pub mac: String,
    pub ip: String,
    pub hostname: Option<String>,
    pub granted_at: u64,
    pub expires_at: u64,
    pub remaining_secs: u64,
    pub is_static: bool,
    pub pool_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolStat {
    pub pool_id: String,
    pub pool_name: String,
    pub total: u32,
    pub used: u32,
    pub available: u32,
}

impl From<&Lease> for LeaseView {
    fn from(l: &Lease) -> Self {
        Self {
            mac: l.mac.to_string(),
            ip: l.ip.to_string(),
            hostname: l.hostname.clone(),
            granted_at: l.granted_at,
            expires_at: l.expires_at(),
            remaining_secs: l.remaining_secs(),
            is_static: l.is_static,
            pool_id: l.pool_id.clone(),
        }
    }
}

fn pool_to_view(p: &DhcpPool) -> PoolView {
    PoolView {
        id: p.id.clone(),
        name: p.name.clone(),
        enabled: p.enabled,
        range_start: p.range_start.to_string(),
        range_end: p.range_end.to_string(),
        exclude_ranges: p
            .exclude_ranges
            .iter()
            .map(|r| ExcludeRangeView {
                start: r.start.to_string(),
                end: r.end.to_string(),
            })
            .collect(),
        subnet_mask: p.subnet_mask.to_string(),
        gateway: p.gateway.map(|ip| ip.to_string()),
        dns_servers: p.dns_servers.iter().map(|ip| ip.to_string()).collect(),
        domain: p.domain.clone(),
        lease_duration_secs: p.lease_duration_secs,
        next_server: p.next_server.map(|ip| ip.to_string()),
        boot_filename: p.boot_filename.clone(),
        ntp_servers: p.ntp_servers.iter().map(|ip| ip.to_string()).collect(),
        custom_options: p
            .custom_options
            .iter()
            .map(|co| CustomOptionView {
                code: co.code,
                value: hex_encode(&co.value),
            })
            .collect(),
        vendor_class_match: p.vendor_class_match.clone(),
    }
}

fn build_view(dhcp: &DhcpService) -> DhcpView {
    let cfg = dhcp.config();
    let leases = dhcp.leases().all_active();
    let events = dhcp.leases().events.query(None, 100, 0);

    let pool_stats: Vec<PoolStat> = cfg
        .pools
        .iter()
        .map(|p| {
            let used = leases.iter().filter(|l| l.pool_id == p.id).count() as u32;
            let total = p.size();
            PoolStat {
                pool_id: p.id.clone(),
                pool_name: p.name.clone(),
                total,
                used,
                available: total.saturating_sub(used),
            }
        })
        .collect();

    let net = justdns_dhcp::netmode::check();
    DhcpView {
        enabled: cfg.enabled,
        net_mode: net.mode,
        net_usable: net.usable,
        serving: dhcp.is_serving(),
        interfaces: justdns_dhcp::netmode::interfaces(),
        conflict_detection_working: !cfg.conflict_detection
            || justdns_dhcp::probe::is_available(),
        interface: if cfg.interface.is_empty() {
            detect_default_interface()
        } else {
            cfg.interface.clone()
        },
        conflict_detection: cfg.conflict_detection,
        dns_registration: cfg.dns_registration,
        pools: cfg.pools.iter().map(pool_to_view).collect(),
        static_leases: cfg
            .static_leases
            .iter()
            .map(|s| StaticLeaseView {
                mac: s.mac.to_string(),
                ip: s.ip.to_string(),
                hostname: s.hostname.clone(),
                hostname_pinned: s.hostname_pinned,
                pool_id: s.pool_id.clone(),
            })
            .collect(),
        leases: leases.iter().map(LeaseView::from).collect(),
        events,
        pool_stats,
    }
}

/// Cluster ohne bestimmten Hauptnode: niemand vergibt, sonst alle.
fn needs_primary(state: &AppState) -> bool {
    let role = super::cluster_role(state);
    role.primary_node_id.is_none() && state.ha.enabled() && !state.ha.peers().is_empty()
}

/// Dieser Node vergibt Adressen.
pub(crate) fn may_serve(state: &AppState) -> bool {
    super::cluster_role(state).is_primary && !needs_primary(state)
}

/// Haelt den Hauptnode-Riegel aktuell.
pub(crate) fn spawn_role_watch(state: AppState) {
    super::liveness::spawn_supervised("justdhcp-role", None, move || {
        move || {
            state.dhcp.set_serving(may_serve(&state));
            // Kurzer Takt: beim Rollenwechsel vergibt sonst der alte
            // Hauptnode weiter, waehrend der neue schon antwortet.
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    });
}

// --- Handler ---

/// GET /api/dhcp
pub(crate) async fn get_view(State(state): State<AppState>) -> Json<DhcpView> {
    check_dhcp_notifications(&state);
    Json(build_view(&state.dhcp))
}

// --- Config Update ---

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DhcpConfigUpdate {
    pub enabled: Option<bool>,
    pub interface: Option<String>,
    pub conflict_detection: Option<bool>,
    pub dns_registration: Option<bool>,
    pub static_leases: Option<Vec<StaticLeaseInput>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StaticLeaseInput {
    pub mac: String,
    pub ip: String,
    pub hostname: Option<String>,
    #[serde(default)]
    pub hostname_pinned: Option<bool>,
    pub pool_id: Option<String>,
}

/// PUT /api/dhcp/config
pub(crate) async fn put_config(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<DhcpConfigUpdate>,
) -> Result<Json<DhcpView>, DhcpApiError> {
    let mut cfg: justdns_dhcp::DhcpConfig = (**state.dhcp.config()).clone();

    if let Some(enabled) = body.enabled {
        // Im Bridge-Netz erreichen die Rundrufe den Container nicht.
        if enabled && !cfg.enabled {
            let net = justdns_dhcp::netmode::check();
            if net.blocked() {
                return Err((
                    StatusCode::CONFLICT,
                    "DHCP braucht das Netzwerk des Rechners: im Bridge-Netz \
                     erreichen die Rundrufe den Container nicht"
                        .to_owned(),
                ));
            }
        }
        cfg.enabled = enabled;
    }
    if let Some(interface) = body.interface {
        cfg.interface = interface.trim().to_owned();
    }
    if let Some(cd) = body.conflict_detection {
        cfg.conflict_detection = cd;
    }
    if let Some(dr) = body.dns_registration {
        cfg.dns_registration = dr;
    }
    if let Some(ref statics) = body.static_leases {
        let mut parsed = Vec::with_capacity(statics.len());
        for s in statics {
            let mac: MacAddr = s
                .mac
                .parse()
                .map_err(|e: String| (StatusCode::BAD_REQUEST, e))?;
            let ip: Ipv4Addr = s
                .ip
                .parse()
                .map_err(|_| bad(&format!("static_lease: ungueltige IP: {}", s.ip)))?;
            parsed.push(StaticLease {
                mac,
                ip,
                hostname: s.hostname.clone(),
                hostname_pinned: s.hostname_pinned.unwrap_or(false),
                pool_id: s.pool_id.clone(),
            });
        }
        cfg.static_leases = parsed;
    }

    let was_enabled = state.dhcp.config().enabled;
    let now_enabled = cfg.enabled;

    state.dhcp.save_config(&cfg);
    state.dhcp.server().reload_config();

    if now_enabled && !was_enabled && !state.dhcp.is_running() {
        let dhcp = state.dhcp.clone();
        tokio::spawn(async move {
            if dhcp.start().await {
                dhcp.run_loop().await;
            }
        });
    } else if !now_enabled && was_enabled {
        state.dhcp.stop();
    }

    info!(user = %identity.username, enabled = cfg.enabled, "DHCP-Config aktualisiert");
    record(&state, AuditEntry::success(&identity.username, "dhcp.config.update"));

    Ok(Json(build_view(&state.dhcp)))
}

// --- Pool CRUD ---

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolInput {
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub range_start: Option<String>,
    pub range_end: Option<String>,
    pub exclude_ranges: Option<Vec<ExcludeRangeInput>>,
    pub subnet_mask: Option<String>,
    pub gateway: Option<String>,
    pub dns_servers: Option<Vec<String>>,
    pub domain: Option<String>,
    pub lease_duration_secs: Option<u32>,
    pub next_server: Option<String>,
    pub boot_filename: Option<String>,
    pub ntp_servers: Option<Vec<String>>,
    pub custom_options: Option<Vec<CustomOptionInput>>,
    pub vendor_class_match: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExcludeRangeInput {
    pub start: String,
    pub end: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomOptionInput {
    pub code: u8,
    pub value: String,
}

fn parse_ip(s: &str, field: &str) -> Result<Ipv4Addr, DhcpApiError> {
    s.parse::<Ipv4Addr>()
        .map_err(|_| bad(&format!("{field}: ungueltige IPv4")))
}

fn parse_ip_opt(s: &Option<String>, field: &str) -> Result<Option<Ipv4Addr>, DhcpApiError> {
    match s {
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(v) => Ok(Some(parse_ip(v, field)?)),
        None => Ok(None),
    }
}

fn parse_ip_vec(v: &[String], field: &str) -> Result<Vec<Ipv4Addr>, DhcpApiError> {
    v.iter().map(|s| parse_ip(s, field)).collect()
}

fn apply_pool_input(pool: &mut DhcpPool, input: &PoolInput) -> Result<(), DhcpApiError> {
    if let Some(ref name) = input.name {
        pool.name = name.trim().to_owned();
    }
    if let Some(enabled) = input.enabled {
        pool.enabled = enabled;
    }
    if let Some(ref start) = input.range_start {
        pool.range_start = parse_ip(start, "range_start")?;
    }
    if let Some(ref end) = input.range_end {
        pool.range_end = parse_ip(end, "range_end")?;
    }
    if u32::from(pool.range_start) > u32::from(pool.range_end) {
        return Err(bad("range_start muss kleiner als range_end sein"));
    }
    if let Some(ref excludes) = input.exclude_ranges {
        let mut parsed = Vec::new();
        for ex in excludes {
            let s = parse_ip(&ex.start, "exclude.start")?;
            let e = parse_ip(&ex.end, "exclude.end")?;
            if u32::from(s) > u32::from(e) {
                return Err(bad("exclude: start > end"));
            }
            parsed.push(ExcludeRange { start: s, end: e });
        }
        pool.exclude_ranges = parsed;
    }
    if let Some(ref mask) = input.subnet_mask {
        pool.subnet_mask = parse_ip(mask, "subnet_mask")?;
    }
    pool.gateway = parse_ip_opt(&input.gateway, "gateway")?;
    if let Some(ref dns) = input.dns_servers {
        pool.dns_servers = parse_ip_vec(dns, "dns_servers")?;
    }
    if let Some(ref domain) = input.domain {
        pool.domain = if domain.trim().is_empty() {
            None
        } else {
            Some(domain.trim().to_owned())
        };
    }
    if let Some(dur) = input.lease_duration_secs {
        if dur < 120 {
            return Err(bad("lease_duration_secs: mindestens 120"));
        }
        pool.lease_duration_secs = dur;
    }
    pool.next_server = parse_ip_opt(&input.next_server, "next_server")?;
    if let Some(ref bf) = input.boot_filename {
        pool.boot_filename = if bf.trim().is_empty() {
            None
        } else {
            Some(bf.trim().to_owned())
        };
    }
    if let Some(ref ntp) = input.ntp_servers {
        pool.ntp_servers = parse_ip_vec(ntp, "ntp_servers")?;
    }
    if let Some(ref cos) = input.custom_options {
        let mut parsed = Vec::new();
        for co in cos {
            let bytes = hex_decode(&co.value)
                .map_err(|e| bad(&format!("custom_option {}: {e}", co.code)))?;
            parsed.push(CustomDhcpOption {
                code: co.code,
                value: bytes,
            });
        }
        pool.custom_options = parsed;
    }
    if let Some(ref vc) = input.vendor_class_match {
        pool.vendor_class_match = if vc.trim().is_empty() {
            None
        } else {
            Some(vc.trim().to_owned())
        };
    }
    Ok(())
}

/// POST /api/dhcp/pools
pub(crate) async fn create_pool(
    State(state): State<AppState>,
    identity: Identity,
    Json(input): Json<PoolInput>,
) -> Result<(StatusCode, Json<PoolView>), DhcpApiError> {
    let mut pool = DhcpPool {
        id: uuid_v4(),
        name: String::new(),
        enabled: true,
        range_start: Ipv4Addr::new(192, 168, 1, 100),
        range_end: Ipv4Addr::new(192, 168, 1, 200),
        exclude_ranges: Vec::new(),
        subnet_mask: Ipv4Addr::new(255, 255, 255, 0),
        gateway: None,
        dns_servers: Vec::new(),
        domain: None,
        lease_duration_secs: 86400,
        next_server: None,
        boot_filename: None,
        ntp_servers: Vec::new(),
        custom_options: Vec::new(),
        vendor_class_match: None,
    };
    apply_pool_input(&mut pool, &input)?;

    if pool.name.is_empty() {
        return Err(bad("Pool braucht einen Namen"));
    }

    let mut cfg = (**state.dhcp.config()).clone();
    cfg.pools.push(pool.clone());
    validate_pools(&cfg.pools).map_err(|e| bad(&e))?;

    state.dhcp.save_config(&cfg);
    state.dhcp.server().reload_config();

    info!(user = %identity.username, pool = %pool.name, "Pool angelegt");
    record(
        &state,
        AuditEntry::success(&identity.username, "dhcp.pool.create")
            .detail(&pool.name),
    );

    Ok((StatusCode::CREATED, Json(pool_to_view(&pool))))
}

/// PUT /api/dhcp/pools/:id
pub(crate) async fn update_pool(
    State(state): State<AppState>,
    identity: Identity,
    Path(pool_id): Path<String>,
    Json(input): Json<PoolInput>,
) -> Result<Json<PoolView>, DhcpApiError> {
    let mut cfg = (**state.dhcp.config()).clone();
    let pool = cfg
        .pools
        .iter_mut()
        .find(|p| p.id == pool_id)
        .ok_or_else(|| not_found("Pool nicht gefunden"))?;

    apply_pool_input(pool, &input)?;
    let view = pool_to_view(pool);

    validate_pools(&cfg.pools).map_err(|e| bad(&e))?;

    state.dhcp.save_config(&cfg);
    state.dhcp.server().reload_config();

    info!(user = %identity.username, pool = %view.name, "Pool aktualisiert");
    record(
        &state,
        AuditEntry::success(&identity.username, "dhcp.pool.update")
            .detail(&view.name),
    );

    Ok(Json(view))
}

/// DELETE /api/dhcp/pools/:id
pub(crate) async fn delete_pool(
    State(state): State<AppState>,
    identity: Identity,
    Path(pool_id): Path<String>,
) -> Result<StatusCode, DhcpApiError> {
    let mut cfg = (**state.dhcp.config()).clone();
    let idx = cfg
        .pools
        .iter()
        .position(|p| p.id == pool_id)
        .ok_or_else(|| not_found("Pool nicht gefunden"))?;
    let removed = cfg.pools.remove(idx);

    state.dhcp.save_config(&cfg);
    state.dhcp.server().reload_config();

    info!(user = %identity.username, pool = %removed.name, "Pool geloescht");
    record(
        &state,
        AuditEntry::success(&identity.username, "dhcp.pool.delete")
            .detail(&removed.name),
    );

    Ok(StatusCode::NO_CONTENT)
}

// --- Leases ---

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaseQuery {
    pub pool: Option<String>,
    pub search: Option<String>,
}

/// GET /api/dhcp/leases
pub(crate) async fn get_leases(
    State(state): State<AppState>,
    Query(q): Query<LeaseQuery>,
) -> Json<Vec<LeaseView>> {
    let all = state.dhcp.leases().all_active();
    let filtered: Vec<LeaseView> = all
        .iter()
        .filter(|l| {
            if let Some(ref pid) = q.pool {
                if l.pool_id != *pid {
                    return false;
                }
            }
            if let Some(ref search) = q.search {
                let s = search.to_lowercase();
                let mac_match = l.mac.to_string().contains(&s);
                let ip_match = l.ip.to_string().contains(&s);
                let host_match = l
                    .hostname
                    .as_ref()
                    .is_some_and(|h| h.to_lowercase().contains(&s));
                if !mac_match && !ip_match && !host_match {
                    return false;
                }
            }
            true
        })
        .map(LeaseView::from)
        .collect();
    Json(filtered)
}

/// DELETE /api/dhcp/leases/:mac
pub(crate) async fn delete_lease(
    State(state): State<AppState>,
    identity: Identity,
    Path(mac_str): Path<String>,
) -> Result<StatusCode, DhcpApiError> {
    let mac: MacAddr = mac_str
        .parse()
        .map_err(|e: String| (StatusCode::BAD_REQUEST, e))?;
    if let Some(lease) = state.dhcp.leases().remove(&mac) {
        if let Some(ref hostname) = lease.hostname {
            state.dhcp.unregister_dns(hostname, lease.ip);
        }
        info!(
            user = %identity.username,
            mac = %mac,
            ip = %lease.ip,
            "DHCP-Lease geloescht"
        );
        record(
            &state,
            AuditEntry::success(&identity.username, "dhcp.lease.delete")
                .detail(format!("{mac} ({})", lease.ip)),
        );
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found("Lease nicht gefunden"))
    }
}

/// POST /api/dhcp/leases/:mac/static
pub(crate) async fn convert_to_static(
    State(state): State<AppState>,
    identity: Identity,
    Path(mac_str): Path<String>,
) -> Result<Json<StaticLeaseView>, DhcpApiError> {
    let mac: MacAddr = mac_str
        .parse()
        .map_err(|e: String| (StatusCode::BAD_REQUEST, e))?;
    let sl = state
        .dhcp
        .leases()
        .convert_to_static(&mac)
        .ok_or_else(|| not_found("Lease nicht gefunden oder bereits statisch"))?;

    // In Config uebernehmen
    let mut cfg = (**state.dhcp.config()).clone();
    if !cfg.static_leases.iter().any(|s| s.mac == sl.mac) {
        cfg.static_leases.push(sl.clone());
    }
    state.dhcp.save_config(&cfg);

    info!(user = %identity.username, mac = %mac, ip = %sl.ip, "Lease -> statisch");
    record(
        &state,
        AuditEntry::success(&identity.username, "dhcp.lease.to_static")
            .detail(format!("{mac} -> {}", sl.ip)),
    );

    Ok(Json(StaticLeaseView {
        mac: sl.mac.to_string(),
        ip: sl.ip.to_string(),
        hostname: sl.hostname,
        hostname_pinned: sl.hostname_pinned,
        pool_id: sl.pool_id,
    }))
}

// --- Static Leases (manuell) ---

/// POST /api/dhcp/static
pub(crate) async fn create_static(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<StaticLeaseInput>,
) -> Result<(StatusCode, Json<StaticLeaseView>), DhcpApiError> {
    let mac: MacAddr = body
        .mac
        .parse()
        .map_err(|e: String| (StatusCode::BAD_REQUEST, e))?;
    let ip: Ipv4Addr = body
        .ip
        .parse()
        .map_err(|_| bad(&format!("ungueltige IP: {}", body.ip)))?;

    let mut cfg = (**state.dhcp.config()).clone();
    if cfg.static_leases.iter().any(|s| s.mac == mac) {
        return Err(bad("MAC ist bereits als statisch hinterlegt"));
    }
    let sl = StaticLease {
        mac: mac.clone(),
        ip,
        hostname: body.hostname.clone(),
        hostname_pinned: body.hostname_pinned.unwrap_or(false),
        pool_id: body.pool_id.clone(),
    };
    cfg.static_leases.push(sl.clone());
    state.dhcp.save_config(&cfg);
    state.dhcp.server().reload_config();

    info!(user = %identity.username, mac = %mac, ip = %ip, "Statisches Lease angelegt");
    record(
        &state,
        AuditEntry::success(&identity.username, "dhcp.static.create")
            .detail(format!("{mac} -> {ip}")),
    );

    Ok((
        StatusCode::CREATED,
        Json(StaticLeaseView {
            mac: sl.mac.to_string(),
            ip: sl.ip.to_string(),
            hostname: sl.hostname,
            hostname_pinned: sl.hostname_pinned,
            pool_id: sl.pool_id,
        }),
    ))
}

/// PUT /api/dhcp/static/:mac
pub(crate) async fn update_static(
    State(state): State<AppState>,
    identity: Identity,
    Path(mac_str): Path<String>,
    Json(body): Json<StaticLeaseInput>,
) -> Result<Json<StaticLeaseView>, DhcpApiError> {
    let mac: MacAddr = mac_str
        .parse()
        .map_err(|e: String| (StatusCode::BAD_REQUEST, e))?;
    let new_ip: Ipv4Addr = body
        .ip
        .parse()
        .map_err(|_| bad(&format!("ungueltige IP: {}", body.ip)))?;

    let mut cfg = (**state.dhcp.config()).clone();
    let entry = cfg
        .static_leases
        .iter_mut()
        .find(|s| s.mac == mac)
        .ok_or_else(|| not_found("Statisches Lease nicht gefunden"))?;
    entry.ip = new_ip;
    entry.hostname = body.hostname.clone();
    if let Some(pinned) = body.hostname_pinned {
        entry.hostname_pinned = pinned;
    }
    entry.pool_id = body.pool_id.clone();

    state.dhcp.save_config(&cfg);
    state.dhcp.server().reload_config();

    info!(user = %identity.username, mac = %mac, ip = %new_ip, "Statisches Lease aktualisiert");
    record(
        &state,
        AuditEntry::success(&identity.username, "dhcp.static.update")
            .detail(format!("{mac} -> {new_ip}")),
    );

    let pinned = cfg
        .static_leases
        .iter()
        .find(|s| s.mac == mac)
        .is_some_and(|s| s.hostname_pinned);
    Ok(Json(StaticLeaseView {
        mac: mac.to_string(),
        ip: new_ip.to_string(),
        hostname: body.hostname,
        hostname_pinned: pinned,
        pool_id: body.pool_id,
    }))
}

/// DELETE /api/dhcp/static/:mac
pub(crate) async fn delete_static(
    State(state): State<AppState>,
    identity: Identity,
    Path(mac_str): Path<String>,
) -> Result<StatusCode, DhcpApiError> {
    let mac: MacAddr = mac_str
        .parse()
        .map_err(|e: String| (StatusCode::BAD_REQUEST, e))?;

    let mut cfg = (**state.dhcp.config()).clone();
    let idx = cfg
        .static_leases
        .iter()
        .position(|s| s.mac == mac)
        .ok_or_else(|| not_found("Statisches Lease nicht gefunden"))?;
    let removed = cfg.static_leases.remove(idx);

    // Aktives Lease ebenfalls entfernen
    if let Some(lease) = state.dhcp.leases().remove(&mac) {
        if let Some(ref hostname) = lease.hostname {
            state.dhcp.unregister_dns(hostname, lease.ip);
        }
    }

    state.dhcp.save_config(&cfg);
    state.dhcp.server().reload_config();

    info!(user = %identity.username, mac = %mac, ip = %removed.ip, "Statisches Lease entfernt");
    record(
        &state,
        AuditEntry::success(&identity.username, "dhcp.static.delete")
            .detail(format!("{mac} ({})", removed.ip)),
    );

    Ok(StatusCode::NO_CONTENT)
}

// --- Events ---

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub pool: Option<String>,
    pub from: Option<u64>,
    pub to: Option<u64>,
    pub event_type: Option<String>,
}

/// GET /api/dhcp/events
pub(crate) async fn get_events(
    State(state): State<AppState>,
    Query(q): Query<EventQuery>,
) -> Json<Vec<DhcpEvent>> {
    let limit = q.limit.unwrap_or(100).min(1000);
    let offset = q.offset.unwrap_or(0);
    let mut events = state
        .dhcp
        .leases()
        .events
        .query(q.pool.as_deref(), limit + offset, 0);
    if let Some(from) = q.from {
        events.retain(|e| e.timestamp >= from);
    }
    if let Some(to) = q.to {
        events.retain(|e| e.timestamp <= to);
    }
    if let Some(ref et) = q.event_type {
        events.retain(|e| e.event_type.to_string() == *et);
    }
    let start = offset.min(events.len());
    let end = (start + limit).min(events.len());
    Json(events[start..end].to_vec())
}

// --- Lease Export ---

/// GET /api/dhcp/leases/export
pub(crate) async fn export_leases(
    State(state): State<AppState>,
    Query(q): Query<LeaseQuery>,
) -> impl IntoResponse {
    let all = state.dhcp.leases().all_active();
    let cfg = state.dhcp.config();
    let pool_name = |id: &str| -> String {
        cfg.pools.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default()
    };

    let filtered: Vec<&Lease> = all
        .iter()
        .filter(|l| {
            if let Some(ref pid) = q.pool {
                if l.pool_id != *pid {
                    return false;
                }
            }
            if let Some(ref search) = q.search {
                let s = search.to_lowercase();
                let mac_match = l.mac.to_string().contains(&s);
                let ip_match = l.ip.to_string().contains(&s);
                let host_match = l.hostname.as_ref().is_some_and(|h| h.to_lowercase().contains(&s));
                if !mac_match && !ip_match && !host_match {
                    return false;
                }
            }
            true
        })
        .collect();

    let mut csv = String::from("MAC,IP,Hostname,Pool,Static,Granted,Expires\n");
    for l in &filtered {
        csv.push_str(&format!(
            "{},{},{},{},{},{},{}\n",
            l.mac,
            l.ip,
            l.hostname.as_deref().unwrap_or(""),
            pool_name(&l.pool_id),
            l.is_static,
            l.granted_at,
            l.expires_at(),
        ));
    }

    (
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"dhcp-leases.csv\""),
        ],
        csv,
    )
}

// ── Notifications ───────────────────────────────────────────────────

use std::sync::Mutex;
use std::collections::HashSet;

static NOTIFIED_POOLS: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static NOTIFIED_CONFLICTS: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static NOTIFIED_NEW_MACS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub(crate) fn check_dhcp_notifications(state: &AppState) {
    let dhcp_cfg = state.dhcp.config();
    if !dhcp_cfg.enabled {
        return;
    }
    let settings = state.config.get();
    let notifications = &settings.notifications;
    if notifications.active_methods().next().is_none() {
        return;
    }

    let leases = state.dhcp.leases().all_active();

    // Pool-Auslastung
    let mut notified_pools = NOTIFIED_POOLS.lock().unwrap();
    let pset = notified_pools.get_or_insert_with(HashSet::new);
    for p in &dhcp_cfg.pools {
        let used = leases.iter().filter(|l| l.pool_id == p.id).count() as u32;
        let total = p.size();
        if total > 0 && used * 100 / total >= 90 {
            if pset.insert(p.id.clone()) {
                let title = format!("DHCP: Pool fast voll ({}%)", used * 100 / total);
                let body = format!(
                    "Pool {} hat {} von {} Adressen vergeben.",
                    p.name, used, total
                );
                super::notify::dispatch(notifications, "dhcp_pool_full", &title, &body);
            }
        } else {
            pset.remove(&p.id);
        }
    }
    drop(notified_pools);

    // Konflikte
    let events = state.dhcp.leases().events.query(None, 50, 0);
    let mut notified_c = NOTIFIED_CONFLICTS.lock().unwrap();
    let cset = notified_c.get_or_insert_with(HashSet::new);
    for ev in &events {
        if ev.event_type == justdns_dhcp::lease::DhcpEventType::Conflict {
            let key = format!("{}_{}", ev.ip, ev.timestamp);
            if cset.insert(key) {
                let title = "DHCP: IP-Konflikt erkannt".to_string();
                let body = format!("Konflikt fuer {} (MAC {})", ev.ip, ev.mac);
                super::notify::dispatch(notifications, "dhcp_conflict", &title, &body);
            }
        }
    }
    if cset.len() > 500 { cset.clear(); }
    drop(notified_c);

    // Neue MACs
    let mut notified_m = NOTIFIED_NEW_MACS.lock().unwrap();
    let mset = notified_m.get_or_insert_with(HashSet::new);
    for l in &leases {
        if !l.is_static && mset.insert(l.mac.to_string()) {
            let title = "DHCP: Neues Geraet".to_string();
            let body = format!(
                "{} ({}) hat {} erhalten",
                l.hostname.as_deref().unwrap_or("unbekannt"),
                l.mac,
                l.ip
            );
            super::notify::dispatch(notifications, "dhcp_new_device", &title, &body);
        }
    }
    if mset.len() > 2000 { mset.clear(); }
}
