// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! JustACME: certificates from an ACME CA via DNS-01.
//!
//! Blocking; callers run [`issue`] on a worker thread.

mod client;
mod http;
mod jws;
mod propagation;
mod providers;

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::{info, warn};

pub use http::Http;
pub use jws::AccountKey;
pub use propagation::Visibility;
pub use providers::{
    Placed, ProviderAccess, ProviderKind, ProviderSettings, TsigAlg, find_zone,
    validate as validate_provider,
};

/// Most names per certificate.
pub const MAX_DOMAINS: usize = 20;
/// Renew this many days before expiry.
pub const RENEW_DAYS: i64 = 30;

const PROPAGATION_TIMEOUT: Duration = Duration::from_secs(180);
/// Fixed wait when the authoritative servers cannot be checked.
const BLIND_WAIT: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error)]
pub enum AcmeError {
    #[error("{0}")]
    Config(String),
    #[error("network: {0}")]
    Network(String),
    #[error("CA: {0}")]
    Ca(String),
    #[error("DNS provider: {0}")]
    Provider(String),
    /// Anbieter sieht keine Zone fuer den Namen (oft Tippfehler).
    #[error("DNS provider: {0}")]
    NoZone(String),
    #[error("protocol: {0}")]
    Protocol(String),
    #[error("crypto: {0}")]
    Crypto(String),
}

/// Certificate authority.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ca {
    #[default]
    LetsEncrypt,
    LetsEncryptStaging,
    ZeroSsl,
}

impl Ca {
    pub fn directory(self) -> &'static str {
        match self {
            Ca::LetsEncrypt => "https://acme-v02.api.letsencrypt.org/directory",
            Ca::LetsEncryptStaging => "https://acme-staging-v02.api.letsencrypt.org/directory",
            Ca::ZeroSsl => "https://acme.zerossl.com/v2/DV90",
        }
    }

    /// Stable key for per-CA secrets.
    pub fn key(self) -> &'static str {
        match self {
            Ca::LetsEncrypt => "letsencrypt",
            Ca::LetsEncryptStaging => "letsencrypt-staging",
            Ca::ZeroSsl => "zerossl",
        }
    }

    pub const ALL: [Ca; 3] = [Ca::LetsEncrypt, Ca::LetsEncryptStaging, Ca::ZeroSsl];

    /// ZeroSSL braucht teils Minuten (Pruefung, `processing`).
    fn slow(self) -> bool {
        self == Ca::ZeroSsl
    }

    /// Wartezeit je Request.
    pub fn http_timeout(self) -> Duration {
        Duration::from_secs(if self.slow() { 120 } else { 30 })
    }

    fn authz_timeout(self) -> Duration {
        Duration::from_secs(if self.slow() { 600 } else { 120 })
    }

    fn order_timeout(self) -> Duration {
        Duration::from_secs(if self.slow() { 900 } else { 120 })
    }
}

/// Normalise and check one certificate name. `*.` only as first label.
pub fn clean_domain(raw: &str) -> Result<String, AcmeError> {
    let name = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    let bad = || AcmeError::Config(format!("invalid name: {}", raw.trim()));
    let rest = name.strip_prefix("*.").unwrap_or(&name);
    if rest.is_empty() || rest.len() > 253 || !rest.contains('.') {
        return Err(bad());
    }
    for label in rest.split('.') {
        let ok = !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !ok {
            return Err(bad());
        }
    }
    if rest
        .split('.')
        .next_back()
        .is_some_and(|tld| tld.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(bad());
    }
    Ok(name)
}

/// Clean, dedupe and check a name list.
pub fn clean_domains(raw: &[String]) -> Result<Vec<String>, AcmeError> {
    if raw.len() > MAX_DOMAINS * 2 {
        return Err(AcmeError::Config(format!("at most {MAX_DOMAINS} names")));
    }
    let mut out: Vec<String> = Vec::new();
    for item in raw {
        if item.trim().is_empty() {
            continue;
        }
        let name = clean_domain(item)?;
        if !out.contains(&name) {
            out.push(name);
        }
    }
    if out.is_empty() {
        return Err(AcmeError::Config("at least one name is needed".into()));
    }
    if out.len() > MAX_DOMAINS {
        return Err(AcmeError::Config(format!("at most {MAX_DOMAINS} names")));
    }
    Ok(out)
}

/// ZeroSSL style external account binding.
pub struct Eab<'a> {
    pub kid: &'a str,
    pub hmac: &'a str,
}

pub struct IssueRequest<'a> {
    pub ca: Ca,
    pub domains: &'a [String],
    pub account: &'a AccountKey,
    pub contact: Option<&'a str>,
    pub eab: Option<Eab<'a>>,
    pub provider: ProviderAccess<'a>,
    /// Progress lines for the dashboard.
    pub progress: &'a (dyn Fn(&str) + Sync),
}

pub struct Issued {
    pub cert_pem: String,
    pub key_pem: String,
    /// Konto-URL bei der CA.
    pub account_url: String,
}

/// DER of the first PEM block labelled `label`.
fn pem_block(pem: &str, label: &str) -> Option<Vec<u8>> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let start = pem.find(&begin)? + begin.len();
    let stop = start + pem[start..].find(&end)?;
    let body: String = pem[start..stop].split_whitespace().collect();
    jws::decode_b64_lenient(&body)
}

/// Issuing CA of a leaf, from the issuer name bytes.
pub fn ca_of(cert_pem: &str) -> Option<Ca> {
    let der = pem_block(cert_pem, "CERTIFICATE")?;
    let has = |needle: &[u8]| der.windows(needle.len()).any(|w| w == needle);
    if has(b"(STAGING)") {
        Some(Ca::LetsEncryptStaging)
    } else if has(b"Let's Encrypt") {
        Some(Ca::LetsEncrypt)
    } else if has(b"ZeroSSL") {
        Some(Ca::ZeroSsl)
    } else {
        None
    }
}

/// Revocation reason cessationOfOperation (RFC 5280).
const REASON_CESSATION: u8 = 5;
/// Revocation waits less than issuance: the dashboard is waiting.
const REVOKE_TIMEOUT: Duration = Duration::from_secs(30);

/// Revoke a certificate at `ca`, signed with its own key (works without the
/// account that ordered it; CAs may log it as key compromise). Already
/// revoked counts as done.
pub fn revoke(ca: Ca, cert_pem: &str, key_pem: &str) -> Result<(), AcmeError> {
    let cert = pem_block(cert_pem, "CERTIFICATE")
        .ok_or_else(|| AcmeError::Config("certificate unreadable".into()))?;
    let key = zeroize::Zeroizing::new(
        pem_block(key_pem, "PRIVATE KEY")
            .ok_or_else(|| AcmeError::Config("certificate key is not PKCS#8".into()))?,
    );
    let key = AccountKey::from_pkcs8(&key)
        .map_err(|_| AcmeError::Config("certificate key is not P-256".into()))?;
    let http = Http::with_timeout(REVOKE_TIMEOUT);
    let mut client = client::Client::connect(http, ca.directory(), key)?;
    client.revoke(&cert, None)?;
    info!(ca = ca.key(), "JustACME: certificate revoked (certificate key)");
    Ok(())
}

/// Revoke via the ordering account (reason cessationOfOperation). A CA
/// refusal (other account, e.g. new ZeroSSL EAB) falls back to the
/// certificate key; network errors do not.
pub fn revoke_as_account(
    ca: Ca,
    account: &AccountKey,
    contact: Option<&str>,
    eab: Option<Eab>,
    cert_pem: &str,
    key_pem: &str,
) -> Result<(), AcmeError> {
    let cert = pem_block(cert_pem, "CERTIFICATE")
        .ok_or_else(|| AcmeError::Config("certificate unreadable".into()))?;
    let http = Http::with_timeout(REVOKE_TIMEOUT);
    let key = AccountKey::from_pkcs8(account.pkcs8())?;
    let mut client = client::Client::connect(http, ca.directory(), key)?;
    let result = client
        .account(contact, eab.as_ref().map(|e| (e.kid, e.hmac)))
        .and_then(|_| client.revoke(&cert, Some(REASON_CESSATION)));
    match result {
        Ok(()) => {
            info!(ca = ca.key(), "JustACME: certificate revoked");
            Ok(())
        }
        Err(AcmeError::Ca(message)) => {
            warn!(ca = ca.key(), %message, "JustACME: account may not revoke, using certificate key");
            revoke(ca, cert_pem, key_pem)
        }
        Err(error) => Err(error),
    }
}

/// Konto anlegen oder nachschlagen, ohne Zertifikat. Gibt die Konto-URL.
pub fn register(
    ca: Ca,
    account: &AccountKey,
    contact: Option<&str>,
    eab: Option<Eab>,
) -> Result<String, AcmeError> {
    let http = Http::with_timeout(ca.http_timeout());
    let key = AccountKey::from_pkcs8(account.pkcs8())?;
    let mut client = client::Client::connect(http, ca.directory(), key)?;
    client.account(contact, eab.as_ref().map(|e| (e.kid, e.hmac)))
}

/// Run one full order: account, DNS-01 for every name, finalize, download.
pub fn issue(req: IssueRequest) -> Result<Issued, AcmeError> {
    let http = Http::with_timeout(req.ca.http_timeout());
    let key = AccountKey::from_pkcs8(req.account.pkcs8())?;
    let mut client = client::Client::connect(http.clone(), req.ca.directory(), key)?;
    (req.progress)("account");
    let eab = req.eab.as_ref().map(|e| (e.kid, e.hmac));
    let account_url = client.account(req.contact, eab)?;

    (req.progress)("order");
    let (order_url, order) = client.new_order(req.domains)?;
    let mut pending = Vec::new();
    for url in &order.authorizations {
        let authz = client.authorization(url)?;
        if authz.status == "valid" {
            continue;
        }
        let challenge = authz
            .challenges
            .iter()
            .find(|c| c.kind == "dns-01")
            .ok_or_else(|| AcmeError::Ca(format!("no DNS-01 for {}", authz.identifier.value)))?;
        let fqdn = format!("_acme-challenge.{}", authz.identifier.value);
        let value = jws::dns01_value(&challenge.token, client.key());
        pending.push((url.clone(), challenge.url.clone(), fqdn, value));
    }

    let mut placed: Vec<Placed> = Vec::new();
    let result = run_challenges(&mut client, &http, &req, &pending, &mut placed);
    for record in &placed {
        if let Err(error) = providers::cleanup(&http, &req.provider, record) {
            warn!(fqdn = %record.fqdn, %error, "JustACME: TXT cleanup failed");
        }
    }
    result?;

    (req.progress)("finalize");
    // ZeroSSL setzt `ready` teils verzoegert: sonst orderNotReady.
    let current = client.wait_order(&order_url, req.ca.order_timeout())?;
    if current.status != "ready" && current.status != "valid" {
        let why = current.error.map(|p| p.message()).unwrap_or(current.status);
        return Err(AcmeError::Ca(format!("order not ready: {why}")));
    }
    let cert_key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
        .map_err(|e| AcmeError::Crypto(e.to_string()))?;
    let mut params = rcgen::CertificateParams::new(req.domains.to_vec())
        .map_err(|e| AcmeError::Config(e.to_string()))?;
    params.distinguished_name = rcgen::DistinguishedName::new();
    let csr = params
        .serialize_request(&cert_key)
        .map_err(|e| AcmeError::Crypto(e.to_string()))?;
    let order = client.finalize(&order.finalize, csr.der())?;
    let order = if order.status == "valid" {
        order
    } else {
        client.wait_order(&order_url, req.ca.order_timeout())?
    };
    if order.status != "valid" {
        let why = order.error.map(|p| p.message()).unwrap_or(order.status);
        return Err(AcmeError::Ca(format!("order not valid: {why}")));
    }
    let cert_url = order
        .certificate
        .ok_or_else(|| AcmeError::Protocol("CA sent no certificate URL".into()))?;
    (req.progress)("download");
    let cert_pem = client.download(&cert_url)?;
    info!(names = ?req.domains, "JustACME: certificate issued");
    Ok(Issued {
        cert_pem,
        key_pem: cert_key.serialize_pem(),
        account_url,
    })
}

fn run_challenges(
    client: &mut client::Client,
    http: &Http,
    req: &IssueRequest,
    pending: &[(String, String, String, String)],
    placed: &mut Vec<Placed>,
) -> Result<(), AcmeError> {
    if pending.is_empty() {
        return Ok(());
    }
    (req.progress)("dns");
    for (_, _, fqdn, value) in pending {
        placed.push(providers::present(http, &req.provider, fqdn, value)?);
    }
    (req.progress)("propagation");
    let mut zones: Vec<&str> = placed.iter().map(|p| p.zone.as_str()).collect();
    zones.sort_unstable();
    zones.dedup();
    for zone in zones {
        let records: Vec<(String, String)> = placed
            .iter()
            .filter(|p| p.zone == zone)
            .map(|p| (p.fqdn.clone(), p.value.clone()))
            .collect();
        match propagation::wait_visible(zone, &records, PROPAGATION_TIMEOUT) {
            Visibility::Visible => {}
            Visibility::TimedOut => {
                warn!(zone, "JustACME: TXT not visible everywhere, trying anyway")
            }
            Visibility::Unknown => std::thread::sleep(BLIND_WAIT),
        }
    }
    (req.progress)("validate");
    for (_, challenge_url, _, _) in pending {
        client.respond(challenge_url)?;
    }
    for (authz_url, _, fqdn, _) in pending {
        let authz = client.wait_authorization(authz_url, req.ca.authz_timeout())?;
        if authz.status != "valid" {
            let why = authz.error().unwrap_or(authz.status);
            return Err(AcmeError::Ca(format!("{fqdn}: {why}")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn self_signed(org: &str) -> (String, String) {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
        let mut params = rcgen::CertificateParams::new(vec!["a.example.com".into()]).unwrap();
        params
            .distinguished_name
            .push(rcgen::DnType::OrganizationName, org);
        let cert = params.self_signed(&key).unwrap();
        (cert.pem(), key.serialize_pem())
    }

    #[test]
    fn ca_from_issuer() {
        assert_eq!(ca_of(&self_signed("ZeroSSL").0), Some(Ca::ZeroSsl));
        assert_eq!(ca_of(&self_signed("Let's Encrypt").0), Some(Ca::LetsEncrypt));
        assert_eq!(
            ca_of(&self_signed("(STAGING) Let's Encrypt").0),
            Some(Ca::LetsEncryptStaging)
        );
        assert_eq!(ca_of(&self_signed("Home CA").0), None);
        assert_eq!(ca_of("no pem"), None);
    }

    #[test]
    fn certificate_key_signs_the_revocation() {
        let (_, key_pem) = self_signed("ZeroSSL");
        let der = pem_block(&key_pem, "PRIVATE KEY").unwrap();
        assert!(AccountKey::from_pkcs8(&der).is_ok());
        assert!(pem_block("-----BEGIN RSA PRIVATE KEY-----
AA==
-----END RSA PRIVATE KEY-----", "PRIVATE KEY").is_none());
    }

    #[test]
    fn domains_are_cleaned() {
        assert_eq!(
            clean_domain(" DNS.Example.com. ").unwrap(),
            "dns.example.com"
        );
        assert_eq!(clean_domain("*.example.com").unwrap(), "*.example.com");
        for bad in [
            "example",
            "a.*.example.com",
            "-a.example.com",
            "a_b.example.com",
            "1.2.3.4",
            "*.",
            "ex ample.com",
        ] {
            assert!(clean_domain(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn list_dedupes_and_caps() {
        let list =
            clean_domains(&["a.example.com".into(), "A.example.com".into(), " ".into()]).unwrap();
        assert_eq!(list, vec!["a.example.com"]);
        assert!(clean_domains(&[]).is_err());
        let many: Vec<String> = (0..=MAX_DOMAINS)
            .map(|i| format!("h{i}.example.com"))
            .collect();
        assert!(clean_domains(&many).is_err());
    }

    #[test]
    fn zerossl_waits_longer() {
        assert!(Ca::ZeroSsl.order_timeout() > Ca::LetsEncrypt.order_timeout());
        assert!(Ca::ZeroSsl.authz_timeout() > Ca::LetsEncrypt.authz_timeout());
        assert!(Ca::ZeroSsl.http_timeout() > Ca::LetsEncrypt.http_timeout());
    }

    #[test]
    fn ca_keys_are_distinct() {
        let mut keys: Vec<_> = Ca::ALL.iter().map(|c| c.key()).collect();
        keys.dedup();
        assert_eq!(keys.len(), 3);
    }
}
