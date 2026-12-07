// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Local CA for `.justdns` names.
//!
//! * Root: P-256, 10 years, name constraint `.justdns` (no IP names), path
//!   length 0. Installed once on the devices, one per cluster (HA sync).
//! * Leaf per name: lifetime at the public maximum of the day (CA/B SC-081),
//!   renewed with a third left, never past the root.
//! * Leaves are node-local, signed on demand; a new root drops all of them.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    NameConstraints, PublicKeyData, SanType,
};
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use x509_parser::prelude::*;

use crate::cert_store::{build_config, fingerprint_of, write_secret};

/// Zone the root may sign for.
pub const CA_DOMAIN: &str = "justdns";
const CA_CERT: &str = "ca.pem";
const CA_KEY: &str = "ca.key";
const LEAVES: &str = "leaves";
const DAY: u64 = 86_400;
const ROOT_DAYS: u64 = 3650;
/// Backdated against clock skew.
const SKEW: u64 = 3600;
/// 2027-03-15 and 2029-03-15, 00:00 UTC.
const SC081_100: u64 = 1_805_068_800;
const SC081_47: u64 = 1_868_227_200;

/// Highest TLS leaf lifetime in days at `unix` (CA/B SC-081).
pub fn max_leaf_days(unix: u64) -> u64 {
    if unix >= SC081_47 {
        47
    } else if unix >= SC081_100 {
        100
    } else {
        200
    }
}

/// Root as synced between the cluster's nodes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalCaRecord {
    pub cert_pem: String,
    pub key_pem: String,
}

/// Whether a synced root has the own profile and a matching key.
pub fn validate(record: &LocalCaRecord) -> io::Result<()> {
    Root::parse(record.clone()).map(|_| ())
}

/// Root facts for the UI.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaInfo {
    pub subject: String,
    pub fingerprint: String,
    pub not_before_ms: i64,
    pub not_after_ms: i64,
}

/// Leaf facts for the UI.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeafInfo {
    pub host: String,
    pub not_before_ms: i64,
    pub not_after_ms: i64,
}

struct Root {
    record: LocalCaRecord,
    der: CertificateDer<'static>,
    info: CaInfo,
    /// Leaf folder of this root.
    tag: String,
}

#[derive(Clone)]
struct Leaf {
    not_before: u64,
    not_after: u64,
    config: Arc<ServerConfig>,
}

/// Root plus leaves on disk under `dir`.
pub struct LocalCa {
    dir: PathBuf,
    root: RwLock<Option<Arc<Root>>>,
    leaves: Mutex<HashMap<String, Leaf>>,
    /// One writer for root and leaf files.
    write: Mutex<()>,
    /// Root files present but unusable: never replaced on its own.
    broken: AtomicBool,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn bad(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// Unix seconds as rcgen time.
macro_rules! at {
    ($unix:expr) => {
        rcgen::date_time_ymd(1970, 1, 1) + Duration::from_secs($unix)
    };
}

impl LocalCa {
    /// Open `dir`; a missing root is fine (minted by [`Self::ensure`]).
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Arc<Self>> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        let (root, broken) = match read_record(&dir).and_then(|r| r.map(Root::parse).transpose()) {
            Ok(root) => (root.map(Arc::new), false),
            Err(error) => {
                warn!(%error, "local CA unreadable, kept on disk, not replaced");
                (None, true)
            }
        };
        Ok(Arc::new(Self {
            dir,
            root: RwLock::new(root),
            leaves: Mutex::new(HashMap::new()),
            write: Mutex::new(()),
            broken: AtomicBool::new(broken),
        }))
    }

    fn root(&self) -> Option<Arc<Root>> {
        self.root
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Root files present but unreadable; only [`Self::rotate`] or the
    /// cluster's root replace them.
    pub fn broken(&self) -> bool {
        self.broken.load(Ordering::Relaxed)
    }

    /// Root facts, `None` before the first root.
    pub fn info(&self) -> Option<CaInfo> {
        self.root().map(|root| root.info.clone())
    }

    /// Root certificate as PEM.
    pub fn ca_pem(&self) -> Option<String> {
        self.root().map(|root| root.record.cert_pem.clone())
    }

    /// Root certificate as DER.
    pub fn ca_der(&self) -> Option<Vec<u8>> {
        self.root().map(|root| root.der.as_ref().to_vec())
    }

    /// Root with key, for the cluster sync.
    pub fn record(&self) -> Option<LocalCaRecord> {
        self.root().map(|root| root.record.clone())
    }

    /// Mint a root when there is none. Returns whether one was minted.
    pub fn ensure(&self) -> io::Result<bool> {
        let _write = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        if self.root().is_some() {
            return Ok(false);
        }
        if self.broken() {
            return Err(bad("local CA unreadable, create a new one by hand"));
        }
        self.install(mint_root(now())?)?;
        info!("minted the local CA for .justdns");
        Ok(true)
    }

    /// New root; every device has to trust it again.
    pub fn rotate(&self) -> io::Result<()> {
        let _write = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        self.install(mint_root(now())?)?;
        info!("rotated the local CA for .justdns");
        Ok(())
    }

    /// Take the cluster's root. `None` keeps the local one. Returns whether
    /// the root changed.
    pub fn replace_from(&self, record: Option<&LocalCaRecord>) -> io::Result<bool> {
        let Some(record) = record else {
            return Ok(false);
        };
        let _write = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        if self.root().is_some_and(|root| root.record == *record) {
            return Ok(false);
        }
        let root = Root::parse(record.clone())?;
        if root.info.not_after_ms <= now() as i64 * 1000 {
            return Err(bad("cluster CA expired"));
        }
        self.install(root)?;
        info!("took the local CA from the cluster");
        Ok(true)
    }

    /// Write `root`, drop all leaves. Caller holds `write`.
    fn install(&self, root: Root) -> io::Result<()> {
        // Old files aside, new ones by rename: no half root after a crash.
        if self.broken() {
            let stamp = now();
            for name in [CA_CERT, CA_KEY] {
                let _ = std::fs::rename(
                    self.dir.join(name),
                    self.dir.join(format!("{name}.broken-{stamp}")),
                );
            }
        }
        let key_tmp = self.dir.join(format!("{CA_KEY}.tmp"));
        let cert_tmp = self.dir.join(format!("{CA_CERT}.tmp"));
        write_secret(&key_tmp, root.record.key_pem.as_bytes())?;
        std::fs::write(&cert_tmp, &root.record.cert_pem)?;
        std::fs::rename(&key_tmp, self.dir.join(CA_KEY))?;
        std::fs::rename(&cert_tmp, self.dir.join(CA_CERT))?;
        self.broken.store(false, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(self.dir.join(LEAVES));
        *self.root.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(root));
        self.leaves
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        Ok(())
    }

    /// TLS config for `host` (a `.justdns` name), minting or renewing its
    /// leaf as needed. `None` without a usable root.
    pub fn config_for(&self, host: &str, alpn: &[&[u8]]) -> Option<Arc<ServerConfig>> {
        let root = self.root()?;
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        if !in_zone(&host) {
            return None;
        }
        let unix = now();
        let root_end = root.info.not_after_ms.max(0) as u64 / 1000;
        if unix >= root_end {
            return None;
        }
        if let Some(leaf) = self.cached(&host)
            && fresh(&leaf, unix, root_end)
        {
            return Some(leaf.config);
        }
        let _write = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        // Root changed while waiting.
        let root = self.root()?;
        let root_end = root.info.not_after_ms.max(0) as u64 / 1000;
        if let Some(leaf) = self.cached(&host)
            && fresh(&leaf, unix, root_end)
        {
            return Some(leaf.config);
        }
        let dir = self.dir.join(LEAVES).join(&root.tag);
        let leaf = match load_leaf(&dir, &host, alpn) {
            Some(leaf) if fresh(&leaf, unix, root_end) => leaf,
            _ => match mint_leaf(&root, &dir, &host, unix, alpn) {
                Ok(leaf) => {
                    info!(%host, "issued a local certificate");
                    leaf
                }
                Err(error) => {
                    warn!(%host, %error, "local certificate not issued");
                    return None;
                }
            },
        };
        self.leaves
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(host, leaf.clone());
        Some(leaf.config)
    }

    fn cached(&self, host: &str) -> Option<Leaf> {
        self.leaves
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(host)
            .cloned()
    }

    /// Issued leaves of the current root.
    pub fn leaves(&self) -> Vec<LeafInfo> {
        let Some(root) = self.root() else {
            return Vec::new();
        };
        let dir = self.dir.join(LEAVES).join(&root.tag);
        let Ok(read) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut out: Vec<LeafInfo> = read
            .flatten()
            .filter_map(|file| {
                let name = file.file_name().to_string_lossy().into_owned();
                let host = name.strip_suffix(".pem")?;
                let pem = std::fs::read(file.path()).ok()?;
                let der = CertificateDer::from_pem_slice(&pem).ok()?;
                let (from, until) = validity(&der)?;
                Some(LeafInfo {
                    host: host.to_owned(),
                    not_before_ms: from as i64 * 1000,
                    not_after_ms: until as i64 * 1000,
                })
            })
            .collect();
        out.sort_by(|a, b| a.host.cmp(&b.host));
        out
    }

    /// Drop the leaves of names no longer served.
    pub fn retain(&self, hosts: &[String]) {
        let Some(root) = self.root() else {
            return;
        };
        let hosts: Vec<String> = hosts
            .iter()
            .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
            .collect();
        let _write = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        self.leaves
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|host, _| hosts.contains(host));
        let dir = self.dir.join(LEAVES).join(&root.tag);
        let Ok(read) = std::fs::read_dir(&dir) else {
            return;
        };
        for file in read.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let host = name
                .strip_suffix(".pem")
                .or_else(|| name.strip_suffix(".key"));
            if host.is_some_and(|host| !hosts.iter().any(|h| h == host)) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

/// `host` lies below `.justdns`.
fn in_zone(host: &str) -> bool {
    host.strip_suffix(CA_DOMAIN)
        .and_then(|rest| rest.strip_suffix('.'))
        .is_some_and(|label| !label.is_empty() && crate_valid_label(label))
}

fn crate_valid_label(label: &str) -> bool {
    label.split('.').all(|part| {
        !part.is_empty()
            && part.len() <= 63
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Valid now with more than a third left, and not longer than allowed today.
/// A leaf cut at the root's end stays until then: a new one would be no longer.
fn fresh(leaf: &Leaf, unix: u64, root_end: u64) -> bool {
    let span = leaf.not_after.saturating_sub(leaf.not_before);
    let capped = leaf.not_after >= root_end;
    unix >= leaf.not_before
        && unix < leaf.not_after
        && (capped || unix + span / 3 < leaf.not_after)
        && span <= max_leaf_days(unix) * DAY
}

impl Root {
    fn parse(record: LocalCaRecord) -> io::Result<Self> {
        let der = CertificateDer::from_pem_slice(record.cert_pem.as_bytes())
            .map_err(|e| bad(format!("CA certificate: {e}")))?;
        let key = KeyPair::from_pem(&record.key_pem).map_err(|e| bad(format!("CA key: {e}")))?;
        let (_, cert) =
            X509Certificate::from_der(der.as_ref()).map_err(|e| bad(format!("CA: {e}")))?;
        if !cert.is_ca() {
            return Err(bad("not a CA certificate"));
        }
        // Only the own profile: self-issued, path length 0, critical
        // constraint to .justdns without IP names.
        if cert.subject().as_raw() != cert.issuer().as_raw() {
            return Err(bad("CA is not self-issued"));
        }
        let path_len = cert
            .basic_constraints()
            .ok()
            .flatten()
            .and_then(|bc| bc.value.path_len_constraint);
        if path_len != Some(0) {
            return Err(bad("CA path length is not 0"));
        }
        let constrained = cert.name_constraints().ok().flatten().is_some_and(|nc| {
            let permitted: Vec<_> = nc
                .value
                .permitted_subtrees
                .iter()
                .flatten()
                .map(|t| &t.base)
                .collect();
            let excluded = nc.value.excluded_subtrees.as_ref().map_or(0, |e| {
                e.iter()
                    .filter(|t| matches!(t.base, GeneralName::IPAddress(b) if b.iter().all(|x| *x == 0)))
                    .count()
            });
            nc.critical
                && matches!(permitted.as_slice(), [GeneralName::DNSName(name)] if *name == CA_DOMAIN)
                && excluded == 2
        });
        if !constrained {
            return Err(bad("CA is not limited to .justdns"));
        }
        if cert.public_key().raw != key.subject_public_key_info().as_slice() {
            return Err(bad("CA key does not match the certificate"));
        }
        let fingerprint = fingerprint_of(&der);
        let info = CaInfo {
            subject: cert.subject().to_string(),
            fingerprint: fingerprint.clone(),
            not_before_ms: cert.validity().not_before.timestamp() * 1000,
            not_after_ms: cert.validity().not_after.timestamp() * 1000,
        };
        let tag = fingerprint.replace(':', "").chars().take(16).collect();
        Ok(Self {
            record,
            der,
            info,
            tag,
        })
    }
}

fn read_record(dir: &Path) -> io::Result<Option<LocalCaRecord>> {
    let cert = dir.join(CA_CERT);
    if !cert.is_file() {
        return Ok(None);
    }
    Ok(Some(LocalCaRecord {
        cert_pem: std::fs::read_to_string(cert)?,
        key_pem: std::fs::read_to_string(dir.join(CA_KEY))?,
    }))
}

fn mint_root(unix: u64) -> io::Result<Root> {
    let to_io = io::Error::other;
    let key = KeyPair::generate().map_err(to_io)?;
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let mut dn = DistinguishedName::new();
    // Date in the name tells old and new roots apart on a device.
    let day = unix / DAY;
    let (y, m, d) = civil(day as i64);
    let (hh, mm) = ((unix % DAY) / 3600, (unix % 3600) / 60);
    dn.push(
        DnType::CommonName,
        format!("JustDNS Local CA {y:04}-{m:02}-{d:02} {hh:02}:{mm:02}"),
    );
    dn.push(DnType::OrganizationName, "JustDNS");
    params.distinguished_name = dn;
    params.name_constraints = Some(NameConstraints {
        permitted_subtrees: vec![GeneralSubtree::DnsName(CA_DOMAIN.to_owned())],
        excluded_subtrees: vec![
            GeneralSubtree::IpAddress(CidrSubnet::V4([0; 4], [0; 4])),
            GeneralSubtree::IpAddress(CidrSubnet::V6([0; 16], [0; 16])),
        ],
    });
    let start = unix.saturating_sub(SKEW);
    params.not_before = at!(start);
    params.not_after = at!(start + ROOT_DAYS * DAY);
    let cert = params.self_signed(&key).map_err(to_io)?;
    Root::parse(LocalCaRecord {
        cert_pem: cert.pem(),
        key_pem: key.serialize_pem(),
    })
}

fn mint_leaf(root: &Root, dir: &Path, host: &str, unix: u64, alpn: &[&[u8]]) -> io::Result<Leaf> {
    let to_io = io::Error::other;
    let ca_key = KeyPair::from_pem(&root.record.key_pem).map_err(to_io)?;
    let issuer = Issuer::from_ca_cert_der(&root.der, ca_key).map_err(to_io)?;
    let key = KeyPair::generate().map_err(to_io)?;
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::ExplicitNoCa;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.use_authority_key_identifier_extension = true;
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, host);
    params.distinguished_name = dn;
    params.subject_alt_names = vec![SanType::DnsName(
        host.to_owned()
            .try_into()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?,
    )];
    let start = unix.saturating_sub(SKEW);
    // Validity counts both ends: one second off the day count.
    let end = (start + max_leaf_days(unix) * DAY - 1)
        .min(root.info.not_after_ms.max(0) as u64 / 1000);
    params.not_before = at!(start);
    params.not_after = at!(end);
    let cert = params.signed_by(&key, &issuer).map_err(to_io)?;
    std::fs::create_dir_all(dir)?;
    let key_pem = key.serialize_pem();
    write_secret(&dir.join(format!("{host}.key")), key_pem.as_bytes())?;
    std::fs::write(dir.join(format!("{host}.pem")), cert.pem())?;
    leaf_of(cert.der().clone(), &key_pem, alpn)
}

fn load_leaf(dir: &Path, host: &str, alpn: &[&[u8]]) -> Option<Leaf> {
    let pem = std::fs::read(dir.join(format!("{host}.pem"))).ok()?;
    let key = std::fs::read_to_string(dir.join(format!("{host}.key"))).ok()?;
    let der = CertificateDer::from_pem_slice(&pem).ok()?;
    leaf_of(der, &key, alpn).ok()
}

fn leaf_of(der: CertificateDer<'static>, key_pem: &str, alpn: &[&[u8]]) -> io::Result<Leaf> {
    let (not_before, not_after) = validity(&der).ok_or_else(|| bad("leaf unreadable"))?;
    let key = PrivateKeyDer::from_pem_slice(key_pem.as_bytes())
        .map_err(|e| bad(format!("leaf key: {e}")))?;
    let config = build_config(vec![der], key, alpn).map_err(io::Error::other)?;
    Ok(Leaf {
        not_before,
        not_after,
        config: Arc::new(config),
    })
}

fn validity(der: &CertificateDer<'_>) -> Option<(u64, u64)> {
    let (_, cert) = X509Certificate::from_der(der.as_ref()).ok()?;
    let from = u64::try_from(cert.validity().not_before.timestamp()).ok()?;
    let until = u64::try_from(cert.validity().not_after.timestamp()).ok()?;
    Some((from, until))
}

/// Days since 1970-01-01 to (year, month, day).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::client::WebPkiServerVerifier;
    use rustls::client::danger::ServerCertVerifier;
    use rustls::pki_types::{ServerName, UnixTime};

    fn temp_dir() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "justdns-localca-{}-{}-{}",
            COUNTER.fetch_add(1, Ordering::Relaxed),
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        dir
    }

    fn leaf_der(ca: &LocalCa, host: &str) -> CertificateDer<'static> {
        let root = ca.root().unwrap();
        let pem = std::fs::read(
            ca.dir
                .join(LEAVES)
                .join(&root.tag)
                .join(format!("{host}.pem")),
        )
        .unwrap();
        CertificateDer::from_pem_slice(&pem).unwrap()
    }

    fn verify(root_der: &[u8], leaf: &CertificateDer<'_>, host: &str) -> bool {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(CertificateDer::from(root_der.to_vec())).unwrap();
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
            .build()
            .unwrap();
        verifier
            .verify_server_cert(
                leaf,
                &[],
                &ServerName::try_from(host.to_owned()).unwrap(),
                &[],
                UnixTime::now(),
            )
            .is_ok()
    }

    #[test]
    fn leaf_chains_to_the_root_and_stays_in_the_zone() {
        let dir = temp_dir();
        let ca = LocalCa::open(&dir).unwrap();
        assert!(ca.config_for("test.justdns", &[]).is_none(), "no root yet");
        assert!(ca.ensure().unwrap());
        assert!(!ca.ensure().unwrap());
        assert!(ca.config_for("test.justdns", &[]).is_some());
        assert!(ca.config_for("google.com", &[]).is_none());
        assert!(ca.config_for("justdns", &[]).is_none());
        let root = ca.ca_der().unwrap();
        let leaf = leaf_der(&ca, "test.justdns");
        assert!(verify(&root, &leaf, "test.justdns"));
        assert!(!verify(&root, &leaf, "other.justdns"));

        // Root: CA, path length 0, name constraint .justdns, 10 years.
        let (_, cert) = X509Certificate::from_der(&root).unwrap();
        assert!(cert.is_ca());
        let constraints = cert.name_constraints().unwrap().unwrap();
        assert!(constraints.critical);
        let days = (cert.validity().not_after.timestamp()
            - cert.validity().not_before.timestamp())
            / DAY as i64;
        assert_eq!(days, ROOT_DAYS as i64);

        // Leaf: at most the public maximum, server auth only.
        let (_, cert) = X509Certificate::from_der(leaf.as_ref()).unwrap();
        let span = cert.validity().not_after.timestamp() - cert.validity().not_before.timestamp();
        assert!(span < (max_leaf_days(now()) * DAY) as i64);
        assert!(span > ((max_leaf_days(now()) - 1) * DAY) as i64);
        assert!(!cert.is_ca());
        assert_eq!(ca.leaves().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_root_outside_the_zone_cannot_vouch_for_other_names() {
        // Same root, a leaf for google.com forged with its key: refused.
        let dir = temp_dir();
        let ca = LocalCa::open(&dir).unwrap();
        ca.ensure().unwrap();
        let root = ca.root().unwrap();
        let ca_key = KeyPair::from_pem(&root.record.key_pem).unwrap();
        let issuer = Issuer::from_ca_cert_der(&root.der, ca_key).unwrap();
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(vec!["google.com".to_owned()]).unwrap();
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let forged = params.signed_by(&key, &issuer).unwrap();
        assert!(!verify(&root.der, forged.der(), "google.com"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn leaf_is_reused_then_renewed_and_dropped_with_a_new_root() {
        let dir = temp_dir();
        let ca = LocalCa::open(&dir).unwrap();
        ca.ensure().unwrap();
        let first = ca.config_for("a.justdns", &[]).unwrap();
        let again = ca.config_for("a.justdns", &[]).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        // Reopened: leaf read back from disk, same certificate.
        let before = leaf_der(&ca, "a.justdns");
        let reopened = LocalCa::open(&dir).unwrap();
        reopened.config_for("a.justdns", &[]).unwrap();
        assert_eq!(leaf_der(&reopened, "a.justdns"), before);

        let old_root = ca.ca_der().unwrap();
        ca.rotate().unwrap();
        assert_ne!(ca.ca_der().unwrap(), old_root);
        assert!(ca.leaves().is_empty());
        ca.config_for("a.justdns", &[]).unwrap();
        let leaf = leaf_der(&ca, "a.justdns");
        assert!(verify(&ca.ca_der().unwrap(), &leaf, "a.justdns"));
        assert!(!verify(&old_root, &leaf, "a.justdns"));

        ca.config_for("b.justdns", &[]).unwrap();
        ca.retain(&["b.justdns".to_owned()]);
        let hosts: Vec<_> = ca.leaves().into_iter().map(|l| l.host).collect();
        assert_eq!(hosts, vec!["b.justdns".to_owned()]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cluster_root_replaces_the_local_one() {
        let (a, b) = (temp_dir(), temp_dir());
        let one = LocalCa::open(&a).unwrap();
        let two = LocalCa::open(&b).unwrap();
        one.ensure().unwrap();
        two.ensure().unwrap();
        assert!(!two.replace_from(None).unwrap());
        assert!(two.replace_from(one.record().as_ref()).unwrap());
        assert!(!two.replace_from(one.record().as_ref()).unwrap());
        assert_eq!(two.ca_pem(), one.ca_pem());

        // Key of another root: refused, local root kept.
        let mut mixed = one.record().unwrap();
        mixed.key_pem = KeyPair::generate().unwrap().serialize_pem();
        assert!(two.replace_from(Some(&mixed)).is_err());
        assert_eq!(two.ca_pem(), one.ca_pem());
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn lifetime_follows_sc081() {
        assert_eq!(max_leaf_days(SC081_100 - 1), 200);
        assert_eq!(max_leaf_days(SC081_100), 100);
        assert_eq!(max_leaf_days(SC081_47 - 1), 100);
        assert_eq!(max_leaf_days(SC081_47), 47);
        assert_eq!(civil(SC081_100 as i64 / DAY as i64), (2027, 3, 15));
        assert_eq!(civil(SC081_47 as i64 / DAY as i64), (2029, 3, 15));
    }

    #[test]
    fn renews_with_a_third_left_or_when_the_rule_tightens() {
        let config = Arc::new({
            let key = KeyPair::generate().unwrap();
            let cert = CertificateParams::new(vec!["x.justdns".to_owned()])
                .unwrap()
                .self_signed(&key)
                .unwrap();
            build_config(
                vec![cert.der().clone()],
                PrivateKeyDer::from_pem_slice(key.serialize_pem().as_bytes()).unwrap(),
                &[],
            )
            .unwrap()
        });
        let start = SC081_100 - 300 * DAY;
        let leaf = Leaf {
            not_before: start,
            not_after: start + 200 * DAY,
            config,
        };
        assert!(fresh(&leaf, start + 100 * DAY, u64::MAX));
        assert!(!fresh(&leaf, start + 134 * DAY, u64::MAX));
        // Cut at the root's end: kept until then, no new one each visit.
        assert!(fresh(&leaf, start + 190 * DAY, start + 200 * DAY));
        assert!(!fresh(&leaf, start + 200 * DAY, start + 200 * DAY));
        // 200 days no longer allowed after 2027-03-15.
        let late = Leaf {
            not_before: SC081_100 - DAY,
            not_after: SC081_100 + 199 * DAY,
            ..leaf
        };
        assert!(!fresh(&late, SC081_100 + DAY, u64::MAX));
    }

    #[test]
    fn broken_root_is_kept_until_replaced_by_hand() {
        let dir = temp_dir();
        let ca = LocalCa::open(&dir).unwrap();
        ca.ensure().unwrap();
        // Key of another root: unreadable on the next start.
        std::fs::write(dir.join(CA_KEY), KeyPair::generate().unwrap().serialize_pem()).unwrap();
        let reopened = LocalCa::open(&dir).unwrap();
        assert!(reopened.broken() && reopened.info().is_none());
        assert!(reopened.ensure().is_err(), "never replaced on its own");
        assert!(dir.join(CA_CERT).is_file());
        reopened.rotate().unwrap();
        assert!(!reopened.broken() && reopened.info().is_some());
        let aside = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().contains(".broken-"))
            .count();
        assert_eq!(aside, 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn foreign_roots_are_refused() {
        let dir = temp_dir();
        let ca = LocalCa::open(&dir).unwrap();
        // Plain CA without the .justdns constraint.
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        let open_root = params.self_signed(&key).unwrap();
        let record = LocalCaRecord {
            cert_pem: open_root.pem(),
            key_pem: key.serialize_pem(),
        };
        assert!(ca.replace_from(Some(&record)).is_err());
        // Constrained but deeper path.
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.name_constraints = Some(NameConstraints {
            permitted_subtrees: vec![GeneralSubtree::DnsName(CA_DOMAIN.to_owned())],
            excluded_subtrees: Vec::new(),
        });
        let deep = params.self_signed(&key).unwrap();
        let record = LocalCaRecord {
            cert_pem: deep.pem(),
            key_pem: key.serialize_pem(),
        };
        assert!(ca.replace_from(Some(&record)).is_err());
        assert!(ca.info().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
