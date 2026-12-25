// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Offline GeoIP enrichment: map a resolved answer address to the country and
//! network (ASN) it belongs to, for the query log and the privacy dashboard.
//!
//! Lookups are **offline only** — a local MaxMind-format `.mmdb` database is read
//! from disk, never a network service — which is the whole point for a privacy
//! tool: we reveal where a device's traffic is heading without becoming another
//! party that watches it. DB-IP Lite and MaxMind GeoLite2 share the same schema,
//! so either (or a mix) works, and an operator can point at their own database.
//!
//! The enrichment lives entirely on the read path: the DNS engine and the query
//! log are untouched, and a missing database simply leaves the feature off.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use arc_swap::ArcSwapOption;
use maxminddb::{Mmap, Reader, geoip2};
use serde::Serialize;

/// The country and network a resolved address belongs to. Every field is
/// optional: a database may know the country but not the network, or the reverse,
/// and a private address carries neither.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct GeoInfo {
    /// ISO 3166-1 alpha-2 country code (for example `US`). The UI turns it into a
    /// flag and a localised name, so the database only has to provide the code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// The autonomous-system number that announces the address (for example
    /// `13335`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asn: Option<u32>,
    /// A human-readable name for that network's operator (for example
    /// `CLOUDFLARENET`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
}

impl GeoInfo {
    /// True when the database knew nothing about the address — nothing worth
    /// showing or caching as a hit.
    fn is_empty(&self) -> bool {
        self.country.is_none() && self.asn.is_none() && self.org.is_none()
    }
}

/// How many distinct addresses the lookup cache holds before it is cleared. The
/// same destinations (big CDNs, a handful of resolvers) recur constantly, so even
/// a coarse cap keeps almost every lookup off the database.
const CACHE_CAP: usize = 50_000;

/// A loaded pair of MaxMind-schema databases — a country database and an ASN
/// database — queried offline. Either may be absent. Cheap to share behind an
/// `Arc`; the in-memory lookup cache is internally synchronised.
pub struct GeoDb {
    country: Option<Db>,
    asn: Option<Db>,
    cache: Mutex<HashMap<IpAddr, GeoInfo>>,
}

/// One opened database: memory-mapped (pages stay file-backed and reclaimable)
/// or, when mapping fails, read into memory.
enum Db {
    Mapped(Reader<Mmap>),
    Loaded(Reader<Vec<u8>>),
}

impl Db {
    fn country(&self, ip: IpAddr) -> Option<String> {
        match self {
            Db::Mapped(reader) => country_of(reader, ip),
            Db::Loaded(reader) => country_of(reader, ip),
        }
    }

    fn asn(&self, ip: IpAddr) -> (Option<u32>, Option<String>) {
        match self {
            Db::Mapped(reader) => asn_of(reader, ip),
            Db::Loaded(reader) => asn_of(reader, ip),
        }
    }
}

fn country_of<S: AsRef<[u8]>>(reader: &Reader<S>, ip: IpAddr) -> Option<String> {
    let result = reader.lookup(ip).ok()?;
    let country = result.decode::<geoip2::Country>().ok()??;
    country.country.iso_code.map(str::to_owned)
}

fn asn_of<S: AsRef<[u8]>>(reader: &Reader<S>, ip: IpAddr) -> (Option<u32>, Option<String>) {
    let Ok(result) = reader.lookup(ip) else {
        return (None, None);
    };
    match result.decode::<geoip2::Asn>() {
        Ok(Some(asn)) => (
            asn.autonomous_system_number,
            asn.autonomous_system_organization.map(str::to_owned),
        ),
        _ => (None, None),
    }
}

impl GeoDb {
    /// Open whatever databases are present. Each path is tried on its own; a
    /// missing or unreadable file is logged and skipped. Returns `None` only when
    /// neither database could be opened, so the caller can leave the feature off
    /// without a special case.
    pub fn open(country_path: Option<&Path>, asn_path: Option<&Path>) -> Option<Self> {
        let country = country_path.and_then(|p| open_reader(p, "country"));
        let asn = asn_path.and_then(|p| open_reader(p, "asn"));
        if country.is_none() && asn.is_none() {
            return None;
        }
        Some(Self {
            country,
            asn,
            cache: Mutex::new(HashMap::new()),
        })
    }

    /// Look up one address. Non-global addresses (private, loopback, link-local,
    /// and so on) never reach the databases and return `None` — the UI shows those
    /// as "local". A global address with no database entry also returns `None`.
    pub fn lookup(&self, ip: IpAddr) -> Option<GeoInfo> {
        // `::ffff:a.b.c.d` is looked up (and cached) as the IPv4 address.
        let ip = ip.to_canonical();
        if !is_global(ip) {
            return None;
        }
        if let Ok(cache) = self.cache.lock() {
            if let Some(hit) = cache.get(&ip) {
                return non_empty(hit.clone());
            }
        }
        let info = self.query(ip);
        if let Ok(mut cache) = self.cache.lock() {
            // A blunt clear-at-cap keeps the map bounded without tracking usage;
            // the cost is only re-querying the database for still-hot addresses.
            if cache.len() >= CACHE_CAP {
                cache.clear();
            }
            cache.insert(ip, info.clone());
        }
        non_empty(info)
    }

    /// Read both databases for an address. Each decode is independent, so a hit in
    /// one and a miss in the other is fine.
    fn query(&self, ip: IpAddr) -> GeoInfo {
        let mut info = GeoInfo::default();
        if let Some(db) = &self.country {
            info.country = db.country(ip);
        }
        if let Some(db) = &self.asn {
            (info.asn, info.org) = db.asn(ip);
        }
        info
    }
}

/// Collapse an all-empty lookup to `None` so the caller never shows a blank row.
fn non_empty(info: GeoInfo) -> Option<GeoInfo> {
    if info.is_empty() { None } else { Some(info) }
}

/// Open one database, turning any error into `None` with a warning — a missing
/// database must never stop the dashboard from starting.
fn open_reader(path: &Path, which: &str) -> Option<Db> {
    // SAFETY: the databases are read-only files shipped with the image (or
    // supplied by the operator) and are not modified while JustDNS runs; an
    // update replaces the file (new inode), which leaves this mapping intact.
    match unsafe { Reader::open_mmap(path) } {
        Ok(reader) => return Some(Db::Mapped(reader)),
        Err(error) => tracing::debug!(which, %error, "geoip mmap failed; reading into memory"),
    }
    match Reader::open_readfile(path) {
        Ok(reader) => Some(Db::Loaded(reader)),
        Err(error) => {
            tracing::warn!(
                which,
                path = %path.display(),
                %error,
                "geoip database unavailable; skipping"
            );
            None
        }
    }
}

/// Whether an address is globally routable, so a geo lookup is meaningful.
/// Excludes the private ranges (RFC 1918 / carrier-grade NAT / IPv6 ULA),
/// loopback, link-local, the unspecified address and other reserved space. Kept
/// public so callers can label a non-global destination as "local" without a
/// database.
pub fn is_global(ip: IpAddr) -> bool {
    // An IPv4-mapped IPv6 address is judged as the IPv4 address it carries.
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || a == 0
                // Carrier-grade NAT, 100.64.0.0/10.
                || (a == 100 && (64..=127).contains(&b))
                // Multicast, 224.0.0.0/4.
                || v4.is_multicast()
                // Reserved for future use, 240.0.0.0/4 (excl. broadcast).
                || (a >= 240 && a != 255))
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                // Unique local addresses, fc00::/7.
                || (first & 0xfe00) == 0xfc00
                // Link-local unicast, fe80::/10.
                || (first & 0xffc0) == 0xfe80
                // Multicast, ff00::/8.
                || v6.is_multicast())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn v6(s: &str) -> IpAddr {
        s.parse::<Ipv6Addr>().unwrap().into()
    }

    #[test]
    fn private_and_special_addresses_are_not_global() {
        assert!(!is_global(Ipv4Addr::new(192, 168, 1, 1).into()));
        assert!(!is_global(Ipv4Addr::new(10, 0, 0, 1).into()));
        assert!(!is_global(Ipv4Addr::new(172, 16, 5, 4).into()));
        assert!(!is_global(Ipv4Addr::LOCALHOST.into()));
        assert!(!is_global(Ipv4Addr::new(169, 254, 3, 2).into()));
        assert!(!is_global(Ipv4Addr::new(100, 64, 0, 1).into()));
        assert!(!is_global(Ipv4Addr::UNSPECIFIED.into()));
        assert!(!is_global(Ipv6Addr::LOCALHOST.into()));
        assert!(!is_global(v6("fd00::1")));
        assert!(!is_global(v6("fe80::1")));
        // Multicast
        assert!(!is_global(Ipv4Addr::new(224, 0, 0, 1).into()));
        assert!(!is_global(Ipv4Addr::new(239, 255, 255, 255).into()));
        assert!(!is_global(v6("ff02::1")));
    }

    #[test]
    fn ipv4_mapped_addresses_are_judged_as_ipv4() {
        assert!(!is_global(v6("::ffff:192.168.1.1")));
        assert!(!is_global(v6("::ffff:127.0.0.1")));
        assert!(is_global(v6("::ffff:1.1.1.1")));
    }

    #[test]
    fn public_addresses_are_global() {
        assert!(is_global(Ipv4Addr::new(1, 1, 1, 1).into()));
        assert!(is_global(Ipv4Addr::new(8, 8, 8, 8).into()));
        assert!(is_global(Ipv4Addr::new(100, 128, 0, 1).into()));
        assert!(is_global(v6("2606:4700:4700::1111")));
    }

    #[test]
    fn open_with_no_databases_returns_none() {
        assert!(GeoDb::open(None, None).is_none());
        assert!(
            GeoDb::open(
                Some(Path::new("/no/such/country.mmdb")),
                Some(Path::new("/no/such/asn.mmdb")),
            )
            .is_none()
        );
    }
}

/// Status der GeoIP-Datenbank fuer API/UI.
#[derive(Clone, Debug, Default, Serialize)]
pub struct GeoDbStatus {
    pub available: bool,
    pub country_path: Option<String>,
    pub asn_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_checked_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_age_days: Option<u32>,
    pub stale: bool,
}

/// Swappable container for the GeoDb — allows live reload after a database
/// file update without restarting the service.
pub struct GeoDbHolder {
    inner: ArcSwapOption<GeoDb>,
    country_path: PathBuf,
    asn_path: PathBuf,
    last_checked_ms: Mutex<Option<u64>>,
    last_error: Mutex<Option<String>>,
}

const STALE_DAYS: u32 = 45;

impl GeoDbHolder {
    pub fn new(country_path: PathBuf, asn_path: PathBuf) -> Self {
        let db = GeoDb::open(Some(&country_path), Some(&asn_path));
        Self {
            inner: ArcSwapOption::new(db.map(Arc::new)),
            country_path,
            asn_path,
            last_checked_ms: Mutex::new(None),
            last_error: Mutex::new(None),
        }
    }

    pub fn get(&self) -> Option<Arc<GeoDb>> {
        self.inner.load_full()
    }

    /// Re-open the database files from disk. The old GeoDb stays alive until
    /// all Arc references are dropped (ongoing lookups finish safely).
    pub fn reload(&self) -> Result<(), String> {
        match GeoDb::open(Some(&self.country_path), Some(&self.asn_path)) {
            Some(db) => {
                self.inner.store(Some(Arc::new(db)));
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                if let Ok(mut ts) = self.last_checked_ms.lock() {
                    *ts = Some(now);
                }
                if let Ok(mut e) = self.last_error.lock() {
                    *e = None;
                }
                tracing::info!("geoip databases reloaded");
                Ok(())
            }
            None => {
                let msg = "failed to open geoip databases".to_owned();
                if let Ok(mut e) = self.last_error.lock() {
                    *e = Some(msg.clone());
                }
                Err(msg)
            }
        }
    }

    pub fn status(&self) -> GeoDbStatus {
        let available = self.inner.load().is_some();
        let age = file_age_days(&self.country_path);
        GeoDbStatus {
            available,
            country_path: Some(self.country_path.display().to_string()),
            asn_path: Some(self.asn_path.display().to_string()),
            last_checked_ms: self.last_checked_ms.lock().ok().and_then(|v| *v),
            last_error: self.last_error.lock().ok().and_then(|v| v.clone()),
            file_age_days: age,
            stale: age.map_or(true, |d| d > STALE_DAYS),
        }
    }

    pub fn country_path(&self) -> &Path { &self.country_path }
    pub fn asn_path(&self) -> &Path { &self.asn_path }
}

fn file_age_days(path: &Path) -> Option<u32> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let age = std::time::SystemTime::now().duration_since(modified).ok()?;
    Some((age.as_secs() / 86400) as u32)
}
