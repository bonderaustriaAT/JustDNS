// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use arc_swap::ArcSwap;
use tracing::{info, warn};

use crate::config::DhcpConfig;
use crate::lease::{Lease, LeaseStore};
use crate::server::DhcpServer;

/// Facade that owns the config file, the server and the lease store.
pub struct DhcpService {
    config: Arc<ArcSwap<DhcpConfig>>,
    server: DhcpServer,
    path: PathBuf,
    leases_path: PathBuf,
    running: AtomicBool,
}

impl DhcpService {
    /// Load config from `path`; missing or broken file -> defaults (disabled).
    pub fn load(path: impl AsRef<Path>, server_ip: Ipv4Addr) -> Arc<Self> {
        let path = path.as_ref().to_owned();
        let leases_path = path.with_extension("leases.json");
        let cfg = match std::fs::read_to_string(&path) {
            Ok(json) => serde_json::from_str::<DhcpConfig>(&json).unwrap_or_else(|e| {
                warn!(?e, "DHCP-Config defekt, verwende Standard");
                DhcpConfig::default()
            }),
            Err(_) => DhcpConfig::default(),
        };
        let shared = Arc::new(ArcSwap::from_pointee(cfg));
        let server = DhcpServer::new(shared.clone(), server_ip);

        // Leases von Festplatte laden
        if let Ok(json) = std::fs::read_to_string(&leases_path) {
            if let Ok(leases) = serde_json::from_str::<Vec<Lease>>(&json) {
                let store = server.leases();
                for lease in leases {
                    if !lease.is_expired() {
                        store.upsert(lease);
                    }
                }
                info!("DHCP-Leases von Festplatte geladen");
            }
        }

        Arc::new(Self {
            config: shared,
            server,
            path,
            leases_path,
            running: AtomicBool::new(false),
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

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// Leases auf Festplatte speichern.
    pub fn persist_leases(&self) {
        let all = self.server.leases().all_active();
        if let Ok(json) = serde_json::to_string_pretty(&all) {
            if let Err(e) = std::fs::write(&self.leases_path, json.as_bytes()) {
                warn!(?e, "DHCP-Leases konnten nicht gespeichert werden");
            }
        }
    }

    /// Alle Leases als serialisierbarer Vec (fuer HA-Sync).
    pub fn leases_snapshot(&self) -> Vec<Lease> {
        self.server.leases().all_active()
    }

    /// Leases von einem Peer uebernehmen (HA-Sync, nur Follower).
    pub fn apply_leases(&self, leases: Vec<Lease>) {
        let store = self.server.leases();
        for lease in leases {
            if !lease.is_expired() {
                store.upsert(lease);
            }
        }
    }

    /// Server starten (non-blocking, spawnt intern).
    /// Gibt true zurueck wenn der Server gestartet wurde.
    pub async fn start(&self) -> bool {
        if self.running.load(Ordering::Relaxed) {
            return false;
        }
        let cfg = self.config.load();
        if !cfg.enabled {
            return false;
        }
        self.running.store(true, Ordering::Relaxed);
        info!("DHCP-Server wird gestartet");
        true
    }

    /// Server stoppen.
    pub fn stop(&self) {
        if self.running.swap(false, Ordering::Relaxed) {
            self.server.stop();
            self.persist_leases();
            info!("DHCP-Server gestoppt, Leases gespeichert");
        }
    }

    /// Hauptschleife: startet den UDP-Server und persistiert Leases periodisch.
    /// Laeuft bis stop() oder Fehler.
    pub async fn run_loop(&self) {
        let persist_interval = std::time::Duration::from_secs(300);
        let mut persist_timer = tokio::time::interval(persist_interval);
        persist_timer.tick().await;

        loop {
            if !self.running.load(Ordering::Relaxed) {
                return;
            }

            tokio::select! {
                result = self.server.run() => {
                    if let Err(e) = result {
                        warn!("DHCP-Server-Fehler: {e}");
                    }
                    self.running.store(false, Ordering::Relaxed);
                    self.persist_leases();
                    return;
                }
                _ = persist_timer.tick() => {
                    self.persist_leases();
                }
            }
        }
    }
}
