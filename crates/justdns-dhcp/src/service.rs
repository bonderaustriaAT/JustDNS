// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arc_swap::ArcSwap;
use tracing::warn;

use crate::config::DhcpConfig;
use crate::lease::LeaseStore;
use crate::server::DhcpServer;

/// Facade that owns the config file, the server and the lease store.
pub struct DhcpService {
    config: Arc<ArcSwap<DhcpConfig>>,
    server: DhcpServer,
    path: PathBuf,
}

impl DhcpService {
    /// Load config from `path`; missing or broken file → defaults (disabled).
    pub fn load(path: impl AsRef<Path>, server_ip: Ipv4Addr) -> Arc<Self> {
        let path = path.as_ref().to_owned();
        let cfg = match std::fs::read_to_string(&path) {
            Ok(json) => serde_json::from_str::<DhcpConfig>(&json).unwrap_or_else(|e| {
                warn!(?e, "DHCP-Config defekt, verwende Standard");
                DhcpConfig::default()
            }),
            Err(_) => DhcpConfig::default(),
        };
        let shared = Arc::new(ArcSwap::from_pointee(cfg));
        let server = DhcpServer::new(shared.clone(), server_ip);
        Arc::new(Self {
            config: shared,
            server,
            path,
        })
    }

    pub fn config(&self) -> arc_swap::Guard<Arc<DhcpConfig>> {
        self.config.load()
    }

    pub fn save_config(&self, cfg: &DhcpConfig) {
        self.config.store(Arc::new(cfg.clone()));
        if let Ok(json) = serde_json::to_string_pretty(cfg) {
            if let Err(e) = std::fs::write(&self.path, json.as_bytes()) {
                warn!(?e, "DHCP-Config konnte nicht gespeichert werden");
            }
        }
    }

    pub fn server(&self) -> &DhcpServer {
        &self.server
    }

    pub fn leases(&self) -> &LeaseStore {
        self.server.leases()
    }
}
