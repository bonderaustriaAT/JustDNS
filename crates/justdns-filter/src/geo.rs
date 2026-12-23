// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! JustGeo: Geo-/ASN-Blocking auf Antwort-Ebene.
//!
//! Prueft aufgeloeste Adressen (A + AAAA) gegen konfigurierte Laender und ASNs.
//! Treffer blocken die gesamte Antwort; Allow-Sets (CDN-Schutz) haben Vorrang.

use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::Arc;

use arc_swap::ArcSwap;
use serde::{Deserialize, Serialize};

use justdns_geoip::GeoDb;

/// Konfiguration fuer das JustGeo-Modul.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GeoBlockConfig {
    /// Modul aktiv.
    #[serde(default)]
    pub enabled: bool,
    /// ISO 3166-1 alpha-2 Codes, die geblockt werden (z.B. "RU", "CN").
    #[serde(default)]
    pub countries: Vec<String>,
    /// ASNs, die geblockt werden.
    #[serde(default)]
    pub asns: Vec<u32>,
    /// Laender, die trotz Block erlaubt sind (CDN-Schutz).
    #[serde(default)]
    pub allow_countries: Vec<String>,
    /// ASNs, die trotz Block erlaubt sind (CDN-Schutz).
    #[serde(default)]
    pub allow_asns: Vec<u32>,
}

/// Ergebnis einer Geo-Block-Pruefung: welches Land oder ASN den Block ausgeloest hat.
#[derive(Clone, Debug)]
pub struct GeoBlockHit {
    /// ISO-Code des getroffenen Landes, falls Land-Block.
    pub country: Option<String>,
    /// ASN, falls ASN-Block.
    pub asn: Option<u32>,
    /// IP-Adresse aus der Antwort, die den Treffer ausgeloest hat.
    pub address: IpAddr,
}

impl GeoBlockHit {
    /// Kurzlabel fuer Query-Log und Decision Trace (z.B. "geo:RU" oder "geo:AS4134").
    pub fn label(&self) -> String {
        if let Some(cc) = &self.country {
            format!("geo:{cc}")
        } else if let Some(asn) = self.asn {
            format!("geo:AS{asn}")
        } else {
            "geo".to_owned()
        }
    }
}

/// Aufgeloeste, prueffertige Regelsaetze. Hinter ArcSwap, damit Aenderungen
/// sofort greifen.
struct Resolved {
    enabled: bool,
    blocked_countries: HashSet<String>,
    blocked_asns: HashSet<u32>,
    allowed_countries: HashSet<String>,
    allowed_asns: HashSet<u32>,
}

impl Default for Resolved {
    fn default() -> Self {
        Self {
            enabled: false,
            blocked_countries: HashSet::new(),
            blocked_asns: HashSet::new(),
            allowed_countries: HashSet::new(),
            allowed_asns: HashSet::new(),
        }
    }
}

impl Resolved {
    fn from_config(cfg: &GeoBlockConfig) -> Self {
        Self {
            enabled: cfg.enabled,
            blocked_countries: cfg.countries.iter().map(|c| c.to_uppercase()).collect(),
            blocked_asns: cfg.asns.iter().copied().collect(),
            allowed_countries: cfg.allow_countries.iter().map(|c| c.to_uppercase()).collect(),
            allowed_asns: cfg.allow_asns.iter().copied().collect(),
        }
    }
}

/// Live-swappbarer Geo-Blocker fuer die DNS-Pipeline.
pub struct GeoBlocker {
    resolved: ArcSwap<Resolved>,
}

impl Default for GeoBlocker {
    fn default() -> Self {
        Self::new()
    }
}

impl GeoBlocker {
    pub fn new() -> Self {
        Self {
            resolved: ArcSwap::from_pointee(Resolved::default()),
        }
    }

    /// Konfiguration uebernehmen. Greift ab der naechsten Anfrage.
    pub fn publish(&self, cfg: &GeoBlockConfig) {
        self.resolved.store(Arc::new(Resolved::from_config(cfg)));
    }

    /// Ob das Modul aktiv ist.
    pub fn is_enabled(&self) -> bool {
        self.resolved.load().enabled
    }

    /// Ob ueberhaupt Regeln konfiguriert sind (Laender oder ASNs).
    pub fn has_rules(&self) -> bool {
        let r = self.resolved.load();
        r.enabled && (!r.blocked_countries.is_empty() || !r.blocked_asns.is_empty())
    }

    /// Prueft eine einzelne IP gegen die Geo-Block-Regeln.
    /// Gibt `Some(GeoBlockHit)` bei Treffer, `None` wenn erlaubt.
    pub fn check_ip(&self, ip: IpAddr, geo: &GeoDb) -> Option<GeoBlockHit> {
        // Private/Loopback nie blocken
        match ip {
            IpAddr::V4(v4) => {
                if v4.is_loopback() || v4.is_private() || v4.is_link_local() {
                    return None;
                }
            }
            IpAddr::V6(v6) => {
                if v6.is_loopback() {
                    return None;
                }
            }
        }

        let r = self.resolved.load();
        if !r.enabled {
            return None;
        }

        let info = geo.lookup(ip)?;

        // Allow-Sets pruefen (CDN-Schutz hat Vorrang)
        if let Some(asn) = info.asn {
            if r.allowed_asns.contains(&asn) {
                return None;
            }
        }
        if let Some(cc) = &info.country {
            if r.allowed_countries.contains(cc) {
                return None;
            }
        }

        // Block-Sets pruefen
        if let Some(cc) = &info.country {
            if r.blocked_countries.contains(cc) {
                return Some(GeoBlockHit {
                    country: Some(cc.clone()),
                    asn: info.asn,
                    address: ip,
                });
            }
        }
        if let Some(asn) = info.asn {
            if r.blocked_asns.contains(&asn) {
                return Some(GeoBlockHit {
                    country: info.country,
                    asn: Some(asn),
                    address: ip,
                });
            }
        }

        None
    }

    /// Prueft alle Adressen einer DNS-Antwort. Erster Treffer gewinnt.
    pub fn check_addresses(&self, addresses: &[IpAddr], geo: &GeoDb) -> Option<GeoBlockHit> {
        if !self.has_rules() {
            return None;
        }
        for &ip in addresses {
            if let Some(hit) = self.check_ip(ip, geo) {
                return Some(hit);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocker_with(countries: &[&str], asns: &[u32]) -> GeoBlocker {
        let b = GeoBlocker::new();
        b.publish(&GeoBlockConfig {
            enabled: true,
            countries: countries.iter().map(|s| s.to_string()).collect(),
            asns: asns.to_vec(),
            allow_countries: vec![],
            allow_asns: vec![],
        });
        b
    }

    #[test]
    fn disabled_blocker_never_hits() {
        let b = GeoBlocker::new();
        assert!(!b.is_enabled());
        assert!(!b.has_rules());
    }

    #[test]
    fn enabled_without_rules_has_no_rules() {
        let b = GeoBlocker::new();
        b.publish(&GeoBlockConfig {
            enabled: true,
            ..Default::default()
        });
        assert!(b.is_enabled());
        assert!(!b.has_rules());
    }

    #[test]
    fn publish_updates_live() {
        let b = GeoBlocker::new();
        assert!(!b.has_rules());

        b.publish(&GeoBlockConfig {
            enabled: true,
            countries: vec!["RU".into()],
            ..Default::default()
        });
        assert!(b.has_rules());

        b.publish(&GeoBlockConfig::default());
        assert!(!b.has_rules());
    }

    #[test]
    fn config_normalises_country_codes_to_uppercase() {
        let b = GeoBlocker::new();
        b.publish(&GeoBlockConfig {
            enabled: true,
            countries: vec!["ru".into(), "Cn".into()],
            allow_countries: vec!["us".into()],
            ..Default::default()
        });
        let r = b.resolved.load();
        assert!(r.blocked_countries.contains("RU"));
        assert!(r.blocked_countries.contains("CN"));
        assert!(r.allowed_countries.contains("US"));
    }

    #[test]
    fn geo_block_hit_label() {
        let hit = GeoBlockHit {
            country: Some("RU".into()),
            asn: Some(1234),
            address: "1.2.3.4".parse().unwrap(),
        };
        assert_eq!(hit.label(), "geo:RU");

        let asn_hit = GeoBlockHit {
            country: None,
            asn: Some(4134),
            address: "1.2.3.4".parse().unwrap(),
        };
        assert_eq!(asn_hit.label(), "geo:AS4134");
    }
}
