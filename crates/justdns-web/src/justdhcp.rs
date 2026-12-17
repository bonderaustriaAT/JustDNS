// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::Ipv4Addr;

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};
use tracing::info;

use justdns_audit::AuditEntry;
use justdns_dhcp::config::{MacAddr, StaticLease};
use justdns_dhcp::lease::Lease;
use justdns_dhcp::service::DhcpService;

use super::{AppState, Identity, record};

type DhcpApiError = (StatusCode, String);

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

// -- View types --

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DhcpView {
    pub enabled: bool,
    pub config: DhcpConfigView,
    pub leases: Vec<LeaseView>,
    pub pool_total: u32,
    pub pool_used: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DhcpConfigView {
    pub interface: String,
    pub pool_start: String,
    pub pool_end: String,
    pub subnet_mask: String,
    pub gateway: String,
    pub dns_servers: Vec<String>,
    pub domain: Option<String>,
    pub lease_duration_secs: u32,
    pub static_leases: Vec<StaticLeaseView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaticLeaseView {
    pub mac: String,
    pub ip: String,
    pub hostname: Option<String>,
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
        }
    }
}

fn build_view(dhcp: &DhcpService) -> DhcpView {
    let cfg = dhcp.config();
    let leases = dhcp.leases().all_active();
    let pool_used = leases.iter().filter(|l| cfg.pool.contains(l.ip)).count() as u32;
    DhcpView {
        enabled: cfg.enabled,
        config: DhcpConfigView {
            interface: if cfg.interface.is_empty() {
                detect_default_interface()
            } else {
                cfg.interface.clone()
            },
            pool_start: cfg.pool.start.to_string(),
            pool_end: cfg.pool.end.to_string(),
            subnet_mask: cfg.subnet_mask.to_string(),
            gateway: cfg.gateway.to_string(),
            dns_servers: cfg.dns_servers.iter().map(|ip| ip.to_string()).collect(),
            domain: cfg.domain.clone(),
            lease_duration_secs: cfg.lease_duration_secs,
            static_leases: cfg
                .static_leases
                .iter()
                .map(|s| StaticLeaseView {
                    mac: s.mac.to_string(),
                    ip: s.ip.to_string(),
                    hostname: s.hostname.clone(),
                })
                .collect(),
        },
        leases: leases.iter().map(LeaseView::from).collect(),
        pool_total: cfg.pool.size(),
        pool_used,
    }
}

// -- Handlers --

pub(crate) async fn get_view(State(state): State<AppState>) -> Json<DhcpView> {
    Json(build_view(&state.dhcp))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DhcpConfigUpdate {
    pub enabled: Option<bool>,
    pub interface: Option<String>,
    pub pool_start: Option<String>,
    pub pool_end: Option<String>,
    pub subnet_mask: Option<String>,
    pub gateway: Option<String>,
    pub dns_servers: Option<Vec<String>>,
    pub domain: Option<String>,
    pub lease_duration_secs: Option<u32>,
    pub static_leases: Option<Vec<StaticLeaseInput>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StaticLeaseInput {
    pub mac: String,
    pub ip: String,
    pub hostname: Option<String>,
}

pub(crate) async fn put_config(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<DhcpConfigUpdate>,
) -> Result<Json<DhcpView>, DhcpApiError> {
    let mut cfg: justdns_dhcp::DhcpConfig = (**state.dhcp.config()).clone();

    if let Some(enabled) = body.enabled {
        cfg.enabled = enabled;
    }
    if let Some(interface) = body.interface {
        cfg.interface = interface.trim().to_owned();
    }
    if let Some(ref start) = body.pool_start {
        cfg.pool.start = start
            .parse::<Ipv4Addr>()
            .map_err(|_| bad("pool_start: ungueltige IPv4"))?;
    }
    if let Some(ref end) = body.pool_end {
        cfg.pool.end = end
            .parse::<Ipv4Addr>()
            .map_err(|_| bad("pool_end: ungueltige IPv4"))?;
    }
    if u32::from(cfg.pool.start) > u32::from(cfg.pool.end) {
        return Err(bad("pool_start muss kleiner als pool_end sein"));
    }
    if let Some(ref mask) = body.subnet_mask {
        cfg.subnet_mask = mask
            .parse::<Ipv4Addr>()
            .map_err(|_| bad("subnet_mask: ungueltige IPv4"))?;
    }
    if let Some(ref gw) = body.gateway {
        cfg.gateway = gw
            .parse::<Ipv4Addr>()
            .map_err(|_| bad("gateway: ungueltige IPv4"))?;
    }
    if let Some(ref servers) = body.dns_servers {
        cfg.dns_servers = servers
            .iter()
            .map(|s| {
                s.parse::<Ipv4Addr>()
                    .map_err(|_| bad(&format!("dns_server: ungueltig: {s}")))
            })
            .collect::<Result<Vec<_>, _>>()?;
    }
    if let Some(domain) = body.domain {
        cfg.domain = if domain.trim().is_empty() {
            None
        } else {
            Some(domain.trim().to_owned())
        };
    }
    if let Some(dur) = body.lease_duration_secs {
        if dur < 120 {
            return Err(bad("lease_duration_secs: mindestens 120"));
        }
        cfg.lease_duration_secs = dur;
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
            });
        }
        cfg.static_leases = parsed;
    }

    let was_enabled = state.dhcp.config().enabled;
    let now_enabled = cfg.enabled;

    state.dhcp.save_config(&cfg);
    state.dhcp.server().reload_config();

    // Server starten/stoppen bei Aenderung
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

    info!(
        user = %identity.username,
        enabled = cfg.enabled,
        "DHCP-Config aktualisiert"
    );
    record(&state, AuditEntry::success(&identity.username, "dhcp.config.update"));

    Ok(Json(build_view(&state.dhcp)))
}

pub(crate) async fn delete_lease(
    State(state): State<AppState>,
    identity: Identity,
    axum::extract::Path(mac_str): axum::extract::Path<String>,
) -> Result<StatusCode, DhcpApiError> {
    let mac: MacAddr = mac_str
        .parse()
        .map_err(|e: String| (StatusCode::BAD_REQUEST, e))?;
    if let Some(lease) = state.dhcp.leases().remove(&mac) {
        info!(
            user = %identity.username,
            mac = %mac,
            ip = %lease.ip,
            "DHCP-Lease geloescht"
        );
        record(
            &state,
            AuditEntry::success(&identity.username, "dhcp.lease.delete")
                .detail(&format!("{mac} ({})", lease.ip)),
        );
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err((StatusCode::NOT_FOUND, "Lease nicht gefunden".to_owned()))
    }
}
