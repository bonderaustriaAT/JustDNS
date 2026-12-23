// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Runtime configuration, read from the environment.
//!
//! The container is configured with environment variables, so startup reads
//! them here and nowhere else. Everything has a working default, so an empty
//! environment yields a usable forwarder on the EU resolvers.

use std::env::{self, VarError};
use std::net::{IpAddr, SocketAddr};
use std::num::ParseIntError;
use std::path::{Path, PathBuf};

use justdns_dns::upstream::{Upstream, UpstreamConfig, UpstreamMode};

const DEFAULT_LISTEN: &str = "0.0.0.0:53";
const DEFAULT_WEB_LISTEN: &str = "0.0.0.0:8080";
pub(crate) const DEFAULT_CACHE_CAPACITY: u64 = 10_000;
const DEFAULT_DB_PATH: &str = "queries.duckdb";
const DEFAULT_CONFIG_PATH: &str = "config.json";
const DEFAULT_AUTH_PATH: &str = "auth.json";
/// The at-rest encryption key. Kept outside the data directory on purpose (its
/// own volume in the container), so a copied data volume does not also hand over
/// the key. The image sets this to `/keys/master.key`.
const DEFAULT_SECRET_KEY_PATH: &str = "master.key";
const DEFAULT_LISTS_PATH: &str = "lists.json";
const DEFAULT_LISTS_CACHE: &str = "lists-cache";
const DEFAULT_REWRITES_PATH: &str = "rewrites.json";
const DEFAULT_JUSTPORT_PATH: &str = "justport.json";
const DEFAULT_ZONES_PATH: &str = "zones.json";
const DEFAULT_JUSTCONNECT_PATH: &str = "justconnect.json";
const DEFAULT_JUSTCONNECT_SECRETS_PATH: &str = "justconnect-secrets.json";
const DEFAULT_JUSTACME_PATH: &str = "justacme.json";
const DEFAULT_JUSTDHCP_PATH: &str = "justdhcp.json";
const DEFAULT_JUSTSPEED_PATH: &str = "justspeed.json";
const DEFAULT_CLIENTS_PATH: &str = "clients.json";
const DEFAULT_SCHEDULES_PATH: &str = "schedules.json";
const DEFAULT_AUDIT_PATH: &str = "audit.log";
const DEFAULT_REPORTS_PATH: &str = "reports.json";
const DEFAULT_DOT_LISTEN: &str = "0.0.0.0:853";
const DEFAULT_DOH_LISTEN: &str = "0.0.0.0:8443";
const DEFAULT_TLS_DIR: &str = "tls";
const DEFAULT_CERTS_DIR: &str = "certs";
const DEFAULT_LOCAL_CA_DIR: &str = "local-ca";
const DEFAULT_PORTAL_HTTP_LISTEN: &str = "0.0.0.0:80";
const DEFAULT_PORTAL_HTTPS_LISTEN: &str = "0.0.0.0:443";
const DEFAULT_WEB_HTTPS_LISTEN: &str = "0.0.0.0:9443";

#[derive(Debug)]
pub struct Config {
    pub listen: SocketAddr,
    pub web_listen: SocketAddr,
    /// Dashboard over HTTPS, used when switched on in the settings.
    pub web_https_listen: SocketAddr,
    pub ipv6_enabled: bool,
    /// Whether to validate upstream answers with DNSSEC at startup. Off by
    /// default; signed answers that fail validation (Bogus) are refused with
    /// SERVFAIL. Seeded from `JUSTDNS_DNSSEC`.
    pub dnssec_enabled: bool,
    pub cache_capacity: u64,
    /// `JUSTDNS_DATA_DIR`, if set. Bare default file names resolve under it, so
    /// a plain `docker run` keeps every file on the data volume.
    pub data_dir: Option<PathBuf>,
    pub db_path: PathBuf,
    /// Where the editable runtime configuration is stored. Env values seed it
    /// on first run; afterwards this file is the source of truth.
    pub config_path: PathBuf,
    /// Where the account list (admin password hash) is stored.
    pub auth_path: PathBuf,
    /// Where the at-rest master key lives. A separate volume from the data, so a
    /// stolen data volume cannot also decrypt the secret files.
    pub secret_key_path: PathBuf,
    /// Where the user's allow/block lists and subscriptions are stored.
    pub lists_path: PathBuf,
    /// Directory where fetched external feeds are cached.
    pub lists_cache_dir: PathBuf,
    /// Where the local DNS rewrites (name → IP) are stored.
    pub rewrites_path: PathBuf,
    /// Where the JustPort short names are stored.
    pub justport_path: PathBuf,
    /// Where the JustZone zones are stored.
    pub zones_path: PathBuf,
    /// Where the JustConnect hosts, folders and credential names are stored.
    pub justconnect_path: PathBuf,
    /// Sealed JustConnect secrets (keys, passwords).
    pub justconnect_secrets_path: PathBuf,
    /// Sealed JustACME providers, orders and account keys.
    pub justacme_path: PathBuf,
    /// JustDHCP config and leases.
    pub justdhcp_path: PathBuf,
    /// JustSpeed config and results.
    pub justspeed_path: PathBuf,
    /// Where the named clients (devices) are stored.
    pub clients_path: PathBuf,
    /// Where the schedules (recurring time windows) are stored.
    pub schedules_path: PathBuf,
    /// Where the append-only security audit log is stored.
    pub audit_path: PathBuf,
    /// Where generated summary reports are stored (a single JSON file on `/data`).
    pub reports_path: PathBuf,
    pub upstreams: UpstreamConfig,
    /// Whether any `JUSTDNS_*_LISTEN` env var was set, pinning the bind
    /// addresses to the explicit values. When false, `apply_dual_stack` may
    /// swap the defaults from `0.0.0.0` to `[::]`.
    pub listen_overridden: bool,
    /// Whether `JUSTDNS_UPSTREAMS` was set, pinning the resolver pool to those
    /// addresses. When true the speed profile only tunes the cache and leaves
    /// the explicitly configured upstreams alone (used by local/test setups);
    /// when false the profile also chooses which resolvers are used.
    pub upstreams_overridden: bool,
    /// Where DNS-over-TLS (RFC 7858) listens when enabled in the settings.
    pub dot_listen: SocketAddr,
    /// Where DNS-over-HTTPS (RFC 8484) listens when enabled in the settings.
    pub doh_listen: SocketAddr,
    /// Directory holding the single-cert era's server TLS material. Kept for the
    /// one-time migration into the certificate store; lives on `/data`.
    pub tls_dir: PathBuf,
    /// Directory holding the certificate store (one sub-directory per stored
    /// certificate). Lives on `/data` so it survives image updates.
    pub certs_dir: PathBuf,
    /// Local CA for HTTPS on `.justdns` names, with its leaves.
    pub local_ca_dir: PathBuf,
    /// Where the module web server (JustHome, JustPort) serves plain HTTP.
    pub portal_http_listen: SocketAddr,
    /// Where the module web server serves HTTPS.
    pub portal_https_listen: SocketAddr,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{var} is not valid UTF-8")]
    NotUnicode { var: &'static str },
    #[error("{var}: {source}")]
    BadAddress {
        var: &'static str,
        source: std::net::AddrParseError,
    },
    #[error("{var}: {source}")]
    BadNumber {
        var: &'static str,
        source: ParseIntError,
    },
    #[error("JUSTDNS_UPSTREAMS: no usable upstream address in {0:?}")]
    NoUpstreams(String),
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        let listen_env_set = read_var("JUSTDNS_LISTEN")?.is_some()
            || read_var("JUSTDNS_WEB_LISTEN")?.is_some()
            || read_var("JUSTDNS_DOT_LISTEN")?.is_some()
            || read_var("JUSTDNS_DOH_LISTEN")?.is_some();

        let listen = parse_var("JUSTDNS_LISTEN", DEFAULT_LISTEN.parse().unwrap(), |value| {
            value.parse().map_err(|source| ConfigError::BadAddress {
                var: "JUSTDNS_LISTEN",
                source,
            })
        })?;

        let web_listen = parse_var(
            "JUSTDNS_WEB_LISTEN",
            DEFAULT_WEB_LISTEN.parse().unwrap(),
            |value| {
                value.parse().map_err(|source| ConfigError::BadAddress {
                    var: "JUSTDNS_WEB_LISTEN",
                    source,
                })
            },
        )?;

        let ipv6_enabled = parse_var("JUSTDNS_IPV6", false, |value| Ok(is_truthy(value)))?;

        let dnssec_enabled = parse_var("JUSTDNS_DNSSEC", false, |value| Ok(is_truthy(value)))?;

        let cache_capacity =
            parse_var("JUSTDNS_CACHE_CAPACITY", DEFAULT_CACHE_CAPACITY, |value| {
                value.parse().map_err(|source| ConfigError::BadNumber {
                    var: "JUSTDNS_CACHE_CAPACITY",
                    source,
                })
            })?;

        let data_dir = read_var("JUSTDNS_DATA_DIR")?
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);

        let db_path = data_path(
            read_var("JUSTDNS_DB_PATH")?,
            DEFAULT_DB_PATH,
            data_dir.as_deref(),
        );

        let config_path = data_path(
            read_var("JUSTDNS_CONFIG_PATH")?,
            DEFAULT_CONFIG_PATH,
            data_dir.as_deref(),
        );

        let auth_path = data_path(
            read_var("JUSTDNS_AUTH_PATH")?,
            DEFAULT_AUTH_PATH,
            data_dir.as_deref(),
        );

        let secret_key_path = PathBuf::from(
            read_var("JUSTDNS_SECRET_KEY_PATH")?
                .unwrap_or_else(|| DEFAULT_SECRET_KEY_PATH.to_owned()),
        );

        let lists_path = data_path(
            read_var("JUSTDNS_LISTS_PATH")?,
            DEFAULT_LISTS_PATH,
            data_dir.as_deref(),
        );

        let lists_cache_dir = data_path(
            read_var("JUSTDNS_LISTS_CACHE")?,
            DEFAULT_LISTS_CACHE,
            data_dir.as_deref(),
        );

        let rewrites_path = data_path(
            read_var("JUSTDNS_REWRITES_PATH")?,
            DEFAULT_REWRITES_PATH,
            data_dir.as_deref(),
        );

        let justport_path = data_path(
            read_var("JUSTDNS_JUSTPORT_PATH")?,
            DEFAULT_JUSTPORT_PATH,
            data_dir.as_deref(),
        );
        let justconnect_path = data_path(
            read_var("JUSTDNS_JUSTCONNECT_PATH")?,
            DEFAULT_JUSTCONNECT_PATH,
            data_dir.as_deref(),
        );
        let justconnect_secrets_path = data_path(
            read_var("JUSTDNS_JUSTCONNECT_SECRETS_PATH")?,
            DEFAULT_JUSTCONNECT_SECRETS_PATH,
            data_dir.as_deref(),
        );

        let justacme_path = data_path(
            read_var("JUSTDNS_JUSTACME_PATH")?,
            DEFAULT_JUSTACME_PATH,
            data_dir.as_deref(),
        );

        let justdhcp_path = data_path(
            read_var("JUSTDNS_JUSTDHCP_PATH")?,
            DEFAULT_JUSTDHCP_PATH,
            data_dir.as_deref(),
        );

        let justspeed_path = data_path(
            read_var("JUSTDNS_JUSTSPEED_PATH")?,
            DEFAULT_JUSTSPEED_PATH,
            data_dir.as_deref(),
        );

        let zones_path = data_path(
            read_var("JUSTDNS_ZONES_PATH")?,
            DEFAULT_ZONES_PATH,
            data_dir.as_deref(),
        );

        let clients_path = data_path(
            read_var("JUSTDNS_CLIENTS_PATH")?,
            DEFAULT_CLIENTS_PATH,
            data_dir.as_deref(),
        );

        let schedules_path = data_path(
            read_var("JUSTDNS_SCHEDULES_PATH")?,
            DEFAULT_SCHEDULES_PATH,
            data_dir.as_deref(),
        );

        let audit_path = data_path(
            read_var("JUSTDNS_AUDIT_PATH")?,
            DEFAULT_AUDIT_PATH,
            data_dir.as_deref(),
        );

        let reports_path = data_path(
            read_var("JUSTDNS_REPORTS_PATH")?,
            DEFAULT_REPORTS_PATH,
            data_dir.as_deref(),
        );

        let (upstreams, upstreams_overridden) = match read_var("JUSTDNS_UPSTREAMS")? {
            Some(raw) => (parse_upstreams(&raw)?, true),
            None => (UpstreamConfig::eu_defaults(), false),
        };

        let dot_listen = parse_var(
            "JUSTDNS_DOT_LISTEN",
            DEFAULT_DOT_LISTEN.parse().unwrap(),
            |value| {
                value.parse().map_err(|source| ConfigError::BadAddress {
                    var: "JUSTDNS_DOT_LISTEN",
                    source,
                })
            },
        )?;

        let doh_listen = parse_var(
            "JUSTDNS_DOH_LISTEN",
            DEFAULT_DOH_LISTEN.parse().unwrap(),
            |value| {
                value.parse().map_err(|source| ConfigError::BadAddress {
                    var: "JUSTDNS_DOH_LISTEN",
                    source,
                })
            },
        )?;

        let tls_dir = data_path(
            read_var("JUSTDNS_TLS_DIR")?,
            DEFAULT_TLS_DIR,
            data_dir.as_deref(),
        );

        let certs_dir = data_path(
            read_var("JUSTDNS_CERTS_DIR")?,
            DEFAULT_CERTS_DIR,
            data_dir.as_deref(),
        );
        let local_ca_dir = data_path(
            read_var("JUSTDNS_LOCAL_CA_DIR")?,
            DEFAULT_LOCAL_CA_DIR,
            data_dir.as_deref(),
        );

        // JUSTDNS_BLOCKPAGE_* bleibt als alter Name gueltig, damit bestehende
        // Compose-Dateien weiterlaufen.
        let portal_http_listen = parse_listen(
            "JUSTDNS_PORTAL_HTTP_LISTEN",
            "JUSTDNS_BLOCKPAGE_HTTP_LISTEN",
            DEFAULT_PORTAL_HTTP_LISTEN,
        )?;

        let web_https_listen = parse_var(
            "JUSTDNS_WEB_HTTPS_LISTEN",
            DEFAULT_WEB_HTTPS_LISTEN.parse().unwrap(),
            |value| {
                value.parse().map_err(|source| ConfigError::BadAddress {
                    var: "JUSTDNS_WEB_HTTPS_LISTEN",
                    source,
                })
            },
        )?;

        let portal_https_listen = parse_listen(
            "JUSTDNS_PORTAL_HTTPS_LISTEN",
            "JUSTDNS_BLOCKPAGE_HTTPS_LISTEN",
            DEFAULT_PORTAL_HTTPS_LISTEN,
        )?;

        Ok(Self {
            listen,
            web_listen,
            web_https_listen,
            listen_overridden: listen_env_set,
            ipv6_enabled,
            dnssec_enabled,
            cache_capacity,
            data_dir,
            db_path,
            config_path,
            auth_path,
            secret_key_path,
            lists_path,
            lists_cache_dir,
            rewrites_path,
            justport_path,
            zones_path,
            justconnect_path,
            justconnect_secrets_path,
            justacme_path,
            justdhcp_path,
            justspeed_path,
            clients_path,
            schedules_path,
            audit_path,
            reports_path,
            upstreams,
            upstreams_overridden,
            dot_listen,
            doh_listen,
            tls_dir,
            certs_dir,
            local_ca_dir,
            portal_http_listen,
            portal_https_listen,
        })
    }

    /// Switch every default-valued listener from `0.0.0.0` to `[::]`
    /// (dual-stack) so IPv6-only clients can reach the node. Only touches
    /// addresses that were not explicitly set through environment variables.
    pub fn apply_dual_stack(&mut self) {
        if self.listen_overridden {
            return;
        }
        fn to_v6(addr: &mut SocketAddr) {
            if addr.ip() == std::net::Ipv4Addr::UNSPECIFIED {
                *addr = SocketAddr::new(
                    std::net::IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED),
                    addr.port(),
                );
            }
        }
        to_v6(&mut self.listen);
        to_v6(&mut self.web_listen);
        to_v6(&mut self.web_https_listen);
        to_v6(&mut self.dot_listen);
        to_v6(&mut self.doh_listen);
        to_v6(&mut self.portal_http_listen);
        to_v6(&mut self.portal_https_listen);
    }
}

/// Parse a comma-separated list of plain-DNS upstream addresses, each
/// `ip` or `ip:port` (port defaults to 53). Used to point the forwarder at a
/// local or test resolver instead of the encrypted EU defaults.
fn parse_upstreams(raw: &str) -> Result<UpstreamConfig, ConfigError> {
    let mut upstreams = Vec::new();
    for entry in raw
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
    {
        let address = parse_plain_address(entry).ok_or_else(|| ConfigError::BadAddress {
            var: "JUSTDNS_UPSTREAMS",
            source: entry.parse::<IpAddr>().unwrap_err(),
        })?;
        upstreams.push(address);
    }

    if upstreams.is_empty() {
        return Err(ConfigError::NoUpstreams(raw.to_owned()));
    }

    Ok(UpstreamConfig {
        mode: UpstreamMode::Racing,
        upstreams,
        rules: Vec::new(),
        recursive: None,
    })
}

fn parse_plain_address(entry: &str) -> Option<Upstream> {
    if let Ok(socket) = entry.parse::<SocketAddr>() {
        return Some(Upstream {
            address: socket.ip(),
            port: socket.port(),
            transport: justdns_dns::upstream::Transport::Plain,
        });
    }
    entry.parse::<IpAddr>().ok().map(Upstream::plain)
}

/// An explicit env value wins as given; otherwise the default name, placed under
/// the data dir when one is set. A file an older release left at the bare name
/// (working directory) is migrated into the data dir on first start; if the move
/// fails, the old location keeps being used, so nothing is ever lost.
fn data_path(value: Option<String>, default: &str, data_dir: Option<&Path>) -> PathBuf {
    match (value, data_dir) {
        (Some(value), _) => PathBuf::from(value),
        (None, Some(dir)) => migrate_legacy(&PathBuf::from(default), dir.join(default)),
        (None, None) => PathBuf::from(default),
    }
}

/// Move `legacy` to `placed` when only the legacy one exists. Returns the path to
/// use: `placed` after a move (or when there was nothing to move), `legacy` when
/// the move failed.
fn migrate_legacy(legacy: &Path, placed: PathBuf) -> PathBuf {
    if placed.exists() || !legacy.exists() || legacy == placed {
        return placed;
    }
    if let Some(parent) = placed.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::rename(legacy, &placed) {
        Ok(()) => {
            tracing::info!(from = %legacy.display(), to = %placed.display(), "migrated data file into the data dir");
            placed
        }
        Err(error) => {
            tracing::warn!(%error, from = %legacy.display(), to = %placed.display(), "could not migrate data file; using the old location");
            legacy.to_path_buf()
        }
    }
}

fn is_truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn read_var(var: &'static str) -> Result<Option<String>, ConfigError> {
    match env::var(var) {
        Ok(value) => Ok(Some(value)),
        Err(VarError::NotPresent) => Ok(None),
        Err(VarError::NotUnicode(_)) => Err(ConfigError::NotUnicode { var }),
    }
}

/// Eine Listen-Adresse aus `var`, sonst dem alten Namen `legacy`, sonst `default`.
fn parse_listen(
    var: &'static str,
    legacy: &'static str,
    default: &str,
) -> Result<SocketAddr, ConfigError> {
    for name in [var, legacy] {
        // Leer gesetzt heisst "nicht gesetzt", sonst kuerzt eine leere Zeile aus
        // einer Compose-Vorlage die Kette ab und bricht den Start.
        if let Some(value) = read_var(name)?.filter(|value| !value.trim().is_empty()) {
            return value
                .trim()
                .parse()
                .map_err(|source| ConfigError::BadAddress { var: name, source });
        }
    }
    Ok(default.parse().expect("the built-in default parses"))
}

fn parse_var<T>(
    var: &'static str,
    default: T,
    parse: impl FnOnce(&str) -> Result<T, ConfigError>,
) -> Result<T, ConfigError> {
    match read_var(var)? {
        Some(value) => parse(&value),
        None => Ok(default),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_address_defaults_port_to_53() {
        let upstream = parse_plain_address("9.9.9.9").unwrap();
        assert_eq!(upstream.port, 53);
        assert_eq!(upstream.address, IpAddr::from([9, 9, 9, 9]));
    }

    #[test]
    fn plain_address_keeps_explicit_port() {
        let upstream = parse_plain_address("127.0.0.1:5300").unwrap();
        assert_eq!(upstream.port, 5300);
    }

    #[test]
    fn upstream_list_is_parsed_and_trimmed() {
        let config = parse_upstreams(" 9.9.9.9 , 1.1.1.1:53 ").unwrap();
        assert_eq!(config.upstreams.len(), 2);
    }

    #[test]
    fn empty_upstream_list_is_an_error() {
        assert!(matches!(
            parse_upstreams("  ,  "),
            Err(ConfigError::NoUpstreams(_))
        ));
    }

    #[test]
    fn truthy_values() {
        assert!(is_truthy("1"));
        assert!(is_truthy("TRUE"));
        assert!(is_truthy("on"));
        assert!(!is_truthy("0"));
        assert!(!is_truthy(""));
    }

    #[test]
    fn a_legacy_file_is_moved_into_the_data_dir() {
        let base = std::env::temp_dir().join(format!("justdns-migrate-{}", std::process::id()));
        let legacy = base.join("clients.json");
        let placed = base.join("data").join("clients.json");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(&legacy, b"[1]").unwrap();
        assert_eq!(migrate_legacy(&legacy, placed.clone()), placed);
        assert_eq!(std::fs::read(&placed).unwrap(), b"[1]");
        assert!(!legacy.exists());
        // Second start: nothing left to move, the placed file is used.
        assert_eq!(migrate_legacy(&legacy, placed.clone()), placed);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn data_paths_resolve_under_data_dir() {
        let dir = Path::new("/data");
        assert_eq!(
            data_path(None, DEFAULT_REPORTS_PATH, Some(dir)),
            PathBuf::from("/data/reports.json")
        );
        assert_eq!(
            data_path(None, DEFAULT_CLIENTS_PATH, None),
            PathBuf::from("clients.json")
        );
        assert_eq!(
            data_path(
                Some("/elsewhere/a.json".into()),
                DEFAULT_AUDIT_PATH,
                Some(dir)
            ),
            PathBuf::from("/elsewhere/a.json")
        );
    }
}
