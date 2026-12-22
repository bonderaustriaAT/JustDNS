// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use arc_swap::ArcSwap;
use tracing::{info, warn};

use crate::config::DhcpConfig;
use crate::lease::{DhcpEvent, EventLog, Lease, LeaseStore};
use crate::server::DhcpServer;

/// Erst in eine Nebendatei, dann umbenennen: ein Stromausfall mitten im
/// Schreiben hinterlaesst sonst eine abgeschnittene Datei, und beim Laden
/// waeren alle Leases weg.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// DNS-Registrierungs-Callback: (hostname, ip, add_or_remove)
pub type DnsCallback = Arc<dyn Fn(&str, Ipv4Addr, bool) + Send + Sync>;

pub struct DhcpService {
    config: Arc<ArcSwap<DhcpConfig>>,
    server: DhcpServer,
    path: PathBuf,
    leases_path: PathBuf,
    events_path: PathBuf,
    running: AtomicBool,
    serving: Arc<AtomicBool>,
    dns_callback: std::sync::RwLock<Option<DnsCallback>>,
}

impl DhcpService {
    pub fn load(path: impl AsRef<Path>, server_ip: Ipv4Addr) -> Arc<Self> {
        let path = path.as_ref().to_owned();
        let leases_path = path.with_extension("leases.json");
        let events_path = path.with_extension("events.json");

        let mut cfg = match std::fs::read_to_string(&path) {
            Ok(json) => serde_json::from_str::<DhcpConfig>(&json).unwrap_or_else(|e| {
                warn!(?e, "DHCP-Config defekt, verwende Standard");
                DhcpConfig::default()
            }),
            Err(_) => DhcpConfig::default(),
        };
        cfg.migrate_legacy();

        let shared = Arc::new(ArcSwap::from_pointee(cfg));
        // Zu, bis der Webserver die Cluster-Rolle kennt: sonst vergibt ein
        // Follower in den ersten Sekunden nach dem Start Adressen.
        let serving = Arc::new(AtomicBool::new(false));
        let server = DhcpServer::new(shared.clone(), server_ip, serving.clone());

        // Leases laden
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

        // Events laden
        if let Ok(json) = std::fs::read_to_string(&events_path) {
            if let Ok(events) = serde_json::from_str::<Vec<DhcpEvent>>(&json) {
                let log = EventLog::from_vec(events);
                // Events in bestehenden Store uebernehmen
                for ev in log.all() {
                    server.leases().events.push(ev);
                }
                info!("DHCP-Events von Festplatte geladen");
            }
        }

        Arc::new(Self {
            config: shared,
            server,
            path,
            leases_path,
            events_path,
            running: AtomicBool::new(false),
            serving,
            dns_callback: std::sync::RwLock::new(None),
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

    /// Im Cluster vergibt nur der Hauptnode, sonst bekaeme ein Geraet
    /// widerspruechliche Antworten.
    pub fn set_serving(&self, serving: bool) {
        let before = self.serving.swap(serving, Ordering::Relaxed);
        if before != serving {
            if serving {
                info!("DHCP vergibt Adressen: dieser Node ist der Hauptnode");
            } else {
                info!("DHCP vergibt keine Adressen: dieser Node ist nicht der Hauptnode");
            }
        }
    }

    pub fn is_serving(&self) -> bool {
        self.serving.load(Ordering::Relaxed)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn persist_leases(&self) {
        let all = self.server.leases().all_active();
        if let Ok(json) = serde_json::to_string(&all) {
            if let Err(e) = write_atomic(&self.leases_path, json.as_bytes()) {
                warn!(?e, "DHCP-Leases konnten nicht gespeichert werden");
            }
        }
    }

    pub fn persist_events(&self) {
        let all = self.server.leases().events.all();
        if let Ok(json) = serde_json::to_string(&all) {
            if let Err(e) = write_atomic(&self.events_path, json.as_bytes()) {
                warn!(?e, "DHCP-Events konnten nicht gespeichert werden");
            }
        }
    }

    pub fn persist_all(&self) {
        self.persist_leases();
        self.persist_events();
    }

    // --- HA-Sync ---

    pub fn leases_snapshot(&self) -> Vec<Lease> {
        self.server.leases().all_active()
    }

    pub fn apply_leases(&self, leases: Vec<Lease>) {
        let store = self.server.leases();
        for lease in leases {
            if !lease.is_expired() {
                store.upsert(lease);
            }
        }
    }

    // --- DNS-Integration ---

    pub fn set_dns_callback(&self, cb: DnsCallback) {
        *self.dns_callback.write().unwrap() = Some(cb);
    }

    pub fn register_dns(&self, hostname: &str, ip: Ipv4Addr) {
        if !self.config.load().dns_registration {
            return;
        }
        if let Some(ref cb) = *self.dns_callback.read().unwrap() {
            cb(hostname, ip, true);
        }
    }

    pub fn unregister_dns(&self, hostname: &str, ip: Ipv4Addr) {
        if !self.config.load().dns_registration {
            return;
        }
        if let Some(ref cb) = *self.dns_callback.read().unwrap() {
            cb(hostname, ip, false);
        }
    }

    // --- Server Lifecycle ---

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

    pub fn stop(&self) {
        if self.running.swap(false, Ordering::Relaxed) {
            self.server.stop();
            self.persist_all();
            info!("DHCP-Server gestoppt, Leases+Events gespeichert");
        }
    }

    pub async fn run_loop(&self) {
        // Leases im kurzen Takt: nach einem Stromausfall gehen hoechstens die
        // letzten Sekunden verloren. Die Ereignisdatei ist viel groesser und
        // bleibt deshalb beim langen Takt, sonst leidet der Datentraeger.
        let mut persist_timer = tokio::time::interval(std::time::Duration::from_secs(5));
        persist_timer.tick().await;
        let mut events_timer = tokio::time::interval(std::time::Duration::from_secs(300));
        events_timer.tick().await;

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
                    self.persist_all();
                    return;
                }
                _ = persist_timer.tick() => {
                    if self.server.leases().take_dirty() {
                        self.persist_leases();
                    }
                    self.server.leases().declined.cleanup();
                }
                _ = events_timer.tick() => {
                    if self.server.leases().take_events_dirty() {
                        self.persist_events();
                    }
                }
            }
        }
    }
}
