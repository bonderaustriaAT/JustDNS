// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! DNS-01 providers: Cloudflare, deSEC, Hetzner (Cloud API), RFC 2136.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hickory_proto::op::{Message, ResponseCode, update_message};
use hickory_proto::rr::rdata::TXT;
use hickory_proto::rr::rdata::tsig::TsigAlgorithm;
use hickory_proto::rr::{Name, RData, Record, RecordSet, RecordType, TSigner};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::AcmeError;
use crate::http::{Http, Method, Reply};
use crate::jws::decode_b64_lenient;

const CLOUDFLARE: &str = "https://api.cloudflare.com/client/v4";
const DESEC: &str = "https://desec.io/api/v1";
const HETZNER: &str = "https://api.hetzner.cloud/v1";
const TXT_TTL: u32 = 60;
const DESEC_MIN_TTL: u64 = 3600;
const RFC2136_TIMEOUT: Duration = Duration::from_secs(10);
const HETZNER_ACTION_WAIT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Cloudflare,
    Desec,
    Hetzner,
    Rfc2136,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TsigAlg {
    #[default]
    HmacSha256,
    HmacSha384,
    HmacSha512,
}

/// Non-secret provider settings. Only RFC 2136 uses them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderSettings {
    /// Primary server, `host` or `host:port`.
    pub server: String,
    /// Zone apex, e.g. `example.com`.
    pub zone: String,
    pub key_name: String,
    pub algorithm: TsigAlg,
}

/// Provider plus its secret (API token or TSIG key).
pub struct ProviderAccess<'a> {
    pub kind: ProviderKind,
    pub settings: &'a ProviderSettings,
    pub secret: &'a str,
}

/// A TXT record put in place, for cleanup.
#[derive(Clone, Debug)]
pub struct Placed {
    /// Zone apex holding the record.
    pub zone: String,
    pub fqdn: String,
    pub value: String,
    /// Provider handle (Cloudflare record id).
    handle: String,
}

/// Validate settings before saving.
pub fn validate(kind: ProviderKind, settings: &ProviderSettings) -> Result<(), AcmeError> {
    if kind != ProviderKind::Rfc2136 {
        return Ok(());
    }
    if settings.server.trim().is_empty() {
        return Err(AcmeError::Config("RFC 2136 needs a server".into()));
    }
    if Name::from_ascii(settings.zone.trim()).is_err() || settings.zone.trim().is_empty() {
        return Err(AcmeError::Config("RFC 2136 needs a valid zone".into()));
    }
    if Name::from_ascii(settings.key_name.trim()).is_err() || settings.key_name.trim().is_empty() {
        return Err(AcmeError::Config("RFC 2136 needs a valid key name".into()));
    }
    Ok(())
}

/// Find the zone for `domain`; doubles as credential check.
pub fn find_zone(http: &Http, access: &ProviderAccess, domain: &str) -> Result<String, AcmeError> {
    let domain = clean(domain);
    match access.kind {
        ProviderKind::Cloudflare => {
            cloudflare_zone(http, access.secret, &domain).map(|(_, name)| name)
        }
        ProviderKind::Desec => desec_zone(http, access.secret, &domain).map(|(name, _)| name),
        ProviderKind::Hetzner => hetzner_zone(http, access.secret, &domain),
        ProviderKind::Rfc2136 => {
            let zone = clean(&access.settings.zone);
            if !inside(&domain, &zone) {
                return Err(AcmeError::NoZone(format!(
                    "{domain} is not inside zone {zone}"
                )));
            }
            Ok(zone)
        }
    }
}

/// Put the TXT value in place.
pub fn present(
    http: &Http,
    access: &ProviderAccess,
    fqdn: &str,
    value: &str,
) -> Result<Placed, AcmeError> {
    let fqdn = clean(fqdn);
    match access.kind {
        ProviderKind::Cloudflare => {
            let (zone_id, zone) = cloudflare_zone(http, access.secret, &fqdn)?;
            let body = json!({
                "type": "TXT",
                "name": fqdn,
                "content": format!("\"{value}\""),
                "ttl": TXT_TTL,
            });
            let reply = cf(
                http,
                access.secret,
                Method::Post,
                &format!("/zones/{zone_id}/dns_records"),
                Some(&body),
            )?;
            let id = reply["result"]["id"]
                .as_str()
                .ok_or_else(|| AcmeError::Provider("Cloudflare sent no record id".into()))?;
            Ok(Placed {
                zone,
                fqdn,
                value: value.to_owned(),
                handle: format!("{zone_id}/{id}"),
            })
        }
        ProviderKind::Desec => {
            let (zone, min_ttl) = desec_zone(http, access.secret, &fqdn)?;
            let sub = relative(&fqdn, &zone);
            let mut records = desec_records(http, access.secret, &zone, &sub)?;
            let quoted = format!("\"{value}\"");
            if !records.contains(&quoted) {
                records.push(quoted);
            }
            let placed = Placed {
                zone,
                fqdn,
                value: value.to_owned(),
                handle: min_ttl.to_string(),
            };
            let put = desec_put(http, access.secret, &placed.zone, &sub, &records, min_ttl);
            settle(http, access, placed, put)
        }
        ProviderKind::Hetzner => {
            let zone = hetzner_zone(http, access.secret, &fqdn)?;
            let sub = relative(&fqdn, &zone);
            let body = json!({ "records": [{ "value": format!("\"{value}\"") }] });
            let added = hetzner_action(http, access.secret, &zone, &sub, "add_records", &body);
            let placed = Placed {
                zone,
                fqdn,
                value: value.to_owned(),
                handle: String::new(),
            };
            settle(http, access, placed, added)
        }
        ProviderKind::Rfc2136 => {
            let zone = find_zone(http, access, &fqdn)?;
            let added = rfc2136(access, &zone, &fqdn, value, false);
            let placed = Placed {
                zone,
                fqdn,
                value: value.to_owned(),
                handle: String::new(),
            };
            settle(http, access, placed, added)
        }
    }
}

/// On error the change may still have landed: remove it, best effort.
fn settle(
    http: &Http,
    access: &ProviderAccess,
    placed: Placed,
    result: Result<(), AcmeError>,
) -> Result<Placed, AcmeError> {
    match result {
        Ok(()) => Ok(placed),
        Err(error) => {
            let _ = cleanup(http, access, &placed);
            Err(error)
        }
    }
}

/// Remove a TXT value placed before.
pub fn cleanup(http: &Http, access: &ProviderAccess, placed: &Placed) -> Result<(), AcmeError> {
    match access.kind {
        ProviderKind::Cloudflare => {
            let path = format!(
                "/zones/{}/dns_records/{}",
                placed.handle.split('/').next().unwrap_or_default(),
                placed.handle.split('/').nth(1).unwrap_or_default()
            );
            cf(http, access.secret, Method::Delete, &path, None).map(|_| ())
        }
        ProviderKind::Desec => {
            let sub = relative(&placed.fqdn, &placed.zone);
            let quoted = format!("\"{}\"", placed.value);
            let records: Vec<String> = desec_records(http, access.secret, &placed.zone, &sub)?
                .into_iter()
                .filter(|r| r != &quoted)
                .collect();
            let min_ttl = placed.handle.parse().unwrap_or(DESEC_MIN_TTL);
            desec_put(http, access.secret, &placed.zone, &sub, &records, min_ttl)
        }
        ProviderKind::Hetzner => {
            let sub = relative(&placed.fqdn, &placed.zone);
            let body = json!({ "records": [{ "value": format!("\"{}\"", placed.value) }] });
            hetzner_action(
                http,
                access.secret,
                &placed.zone,
                &sub,
                "remove_records",
                &body,
            )
        }
        ProviderKind::Rfc2136 => rfc2136(access, &placed.zone, &placed.fqdn, &placed.value, true),
    }
}

/// Lowercase, no trailing dot.
fn clean(name: &str) -> String {
    name.trim().trim_end_matches('.').to_ascii_lowercase()
}

fn inside(name: &str, zone: &str) -> bool {
    name == zone || name.ends_with(&format!(".{zone}"))
}

/// Name relative to the zone; `@` for the apex.
fn relative(fqdn: &str, zone: &str) -> String {
    if fqdn == zone {
        return "@".into();
    }
    fqdn.strip_suffix(&format!(".{zone}"))
        .unwrap_or(fqdn)
        .to_owned()
}

/// Parent names to try as zone, longest first, without `_` labels.
fn candidates(name: &str) -> Vec<String> {
    let labels: Vec<&str> = name.split('.').collect();
    (0..labels.len().saturating_sub(1))
        .map(|i| labels[i..].join("."))
        .filter(|c| !c.starts_with('_'))
        .collect()
}

fn api_error(provider: &str, reply: &Reply) -> AcmeError {
    let detail = reply
        .json()
        .ok()
        .and_then(|v| {
            v["errors"][0]["message"]
                .as_str()
                .or(v["error"]["message"].as_str())
                .or(v["detail"].as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| reply.text());
    let hint = match reply.status {
        401 | 403 => " (check the API token and its rights)",
        _ => "",
    };
    AcmeError::Provider(format!("{provider}: HTTP {} {detail}{hint}", reply.status))
}

// Cloudflare

fn cf(
    http: &Http,
    token: &str,
    method: Method,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, AcmeError> {
    let auth = Zeroizing::new(format!("Bearer {}", token.trim()));
    let bytes = body.map(|b| serde_json::to_vec(b).unwrap_or_default());
    let reply = http.request(
        method,
        &format!("{CLOUDFLARE}{path}"),
        &[("Authorization", auth.as_str())],
        bytes.as_deref().map(|b| ("application/json", b)),
    )?;
    if !reply.ok() {
        return Err(api_error("Cloudflare", &reply));
    }
    reply.json()
}

fn cloudflare_zone(http: &Http, token: &str, name: &str) -> Result<(String, String), AcmeError> {
    for candidate in candidates(name) {
        let found = cf(
            http,
            token,
            Method::Get,
            &format!("/zones?name={candidate}"),
            None,
        )?;
        if let Some(id) = found["result"][0]["id"].as_str() {
            return Ok((id.to_owned(), candidate));
        }
    }
    Err(AcmeError::NoZone(format!(
        "Cloudflare: no zone for {name} visible to this token"
    )))
}

// deSEC

fn desec_auth(token: &str) -> Zeroizing<String> {
    Zeroizing::new(format!("Token {}", token.trim()))
}

fn desec_zone(http: &Http, token: &str, name: &str) -> Result<(String, u64), AcmeError> {
    let auth = desec_auth(token);
    let reply = http.request(
        Method::Get,
        &format!("{DESEC}/domains/?owns_qname={name}"),
        &[("Authorization", auth.as_str())],
        None,
    )?;
    if !reply.ok() {
        return Err(api_error("deSEC", &reply));
    }
    let found = reply.json()?;
    let zone = found[0]["name"]
        .as_str()
        .ok_or_else(|| AcmeError::NoZone(format!("deSEC: no domain for {name} in this account")))?;
    let min_ttl = found[0]["minimum_ttl"].as_u64().unwrap_or(DESEC_MIN_TTL);
    Ok((zone.to_owned(), min_ttl))
}

fn desec_records(
    http: &Http,
    token: &str,
    zone: &str,
    sub: &str,
) -> Result<Vec<String>, AcmeError> {
    let auth = desec_auth(token);
    let reply = http.request(
        Method::Get,
        &format!("{DESEC}/domains/{zone}/rrsets/{sub}/TXT/"),
        &[("Authorization", auth.as_str())],
        None,
    )?;
    if reply.status == 404 {
        return Ok(Vec::new());
    }
    if !reply.ok() {
        return Err(api_error("deSEC", &reply));
    }
    Ok(reply.json()?["records"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| r.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

fn desec_put(
    http: &Http,
    token: &str,
    zone: &str,
    sub: &str,
    records: &[String],
    min_ttl: u64,
) -> Result<(), AcmeError> {
    let auth = desec_auth(token);
    let url = format!("{DESEC}/domains/{zone}/rrsets/{sub}/TXT/");
    let reply = if records.is_empty() {
        http.request(
            Method::Delete,
            &url,
            &[("Authorization", auth.as_str())],
            None,
        )?
    } else {
        let subname = if sub == "@" { "" } else { sub };
        let body = serde_json::to_vec(&json!({
            "subname": subname,
            "type": "TXT",
            "ttl": min_ttl.max(DESEC_MIN_TTL),
            "records": records,
        }))
        .unwrap_or_default();
        http.request(
            Method::Put,
            &url,
            &[("Authorization", auth.as_str())],
            Some(("application/json", &body)),
        )?
    };
    if reply.ok() || (records.is_empty() && reply.status == 404) {
        Ok(())
    } else {
        Err(api_error("deSEC", &reply))
    }
}

// Hetzner Cloud API

fn hetzner(
    http: &Http,
    token: &str,
    method: Method,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, AcmeError> {
    let auth = Zeroizing::new(format!("Bearer {}", token.trim()));
    let bytes = body.map(|b| serde_json::to_vec(b).unwrap_or_default());
    let reply = http.request(
        method,
        &format!("{HETZNER}{path}"),
        &[("Authorization", auth.as_str())],
        bytes.as_deref().map(|b| ("application/json", b)),
    )?;
    if !reply.ok() {
        return Err(api_error("Hetzner", &reply));
    }
    reply.json()
}

fn hetzner_zone(http: &Http, token: &str, name: &str) -> Result<String, AcmeError> {
    for candidate in candidates(name) {
        let found = hetzner(
            http,
            token,
            Method::Get,
            &format!("/zones?name={candidate}"),
            None,
        )?;
        if let Some(zone) = found["zones"][0]["name"].as_str() {
            return Ok(zone.to_owned());
        }
    }
    Err(AcmeError::NoZone(format!(
        "Hetzner: no zone for {name} in this project"
    )))
}

fn hetzner_action(
    http: &Http,
    token: &str,
    zone: &str,
    sub: &str,
    action: &str,
    body: &Value,
) -> Result<(), AcmeError> {
    let path = format!("/zones/{zone}/rrsets/{sub}/TXT/actions/{action}");
    let reply = hetzner(http, token, Method::Post, &path, Some(body))?;
    let Some(id) = reply["action"]["id"].as_u64() else {
        return Ok(());
    };
    let start = Instant::now();
    let mut status = reply["action"]["status"]
        .as_str()
        .unwrap_or("running")
        .to_owned();
    while status == "running" && start.elapsed() < HETZNER_ACTION_WAIT {
        std::thread::sleep(Duration::from_secs(2));
        let polled = hetzner(
            http,
            token,
            Method::Get,
            &format!("/zones/actions/{id}"),
            None,
        )?;
        status = polled["action"]["status"]
            .as_str()
            .unwrap_or("running")
            .to_owned();
        if status == "error" {
            let message = polled["action"]["error"]["message"]
                .as_str()
                .unwrap_or("action failed");
            return Err(AcmeError::Provider(format!("Hetzner: {message}")));
        }
    }
    match status.as_str() {
        "error" => Err(AcmeError::Provider("Hetzner: action failed".into())),
        "running" => Err(AcmeError::Provider("Hetzner: action still running".into())),
        _ => Ok(()),
    }
}

// RFC 2136

fn rfc2136(
    access: &ProviderAccess,
    zone: &str,
    fqdn: &str,
    value: &str,
    delete: bool,
) -> Result<(), AcmeError> {
    let settings = access.settings;
    let bad = |what: &str| AcmeError::Config(format!("RFC 2136: invalid {what}"));
    let zone_name = Name::from_ascii(format!("{zone}.")).map_err(|_| bad("zone"))?;
    let name = Name::from_ascii(format!("{fqdn}.")).map_err(|_| bad("name"))?;
    if !zone_name.zone_of(&name) {
        return Err(bad("zone"));
    }
    let record = Record::from_rdata(
        name.clone(),
        TXT_TTL,
        RData::TXT(TXT::try_new(vec![value.as_bytes().to_vec().into_boxed_slice()].into_iter()).expect("valid TXT")),
    );
    let mut rrset = RecordSet::new(name, RecordType::TXT, 0);
    rrset.insert(record, 0);
    let mut message = if delete {
        update_message::delete_by_rdata(rrset, zone_name, false)
    } else {
        update_message::append(rrset, zone_name, false, false)
    };
    let key = Zeroizing::new(
        decode_b64_lenient(access.secret)
            .filter(|k| !k.is_empty())
            .ok_or_else(|| bad("TSIG secret"))?,
    );
    let algorithm = match settings.algorithm {
        TsigAlg::HmacSha256 => TsigAlgorithm::HmacSha256,
        TsigAlg::HmacSha384 => TsigAlgorithm::HmacSha384,
        TsigAlg::HmacSha512 => TsigAlgorithm::HmacSha512,
    };
    let key_name = Name::from_ascii(settings.key_name.trim()).map_err(|_| bad("key name"))?;
    let signer =
        TSigner::new(key.to_vec(), algorithm, key_name, 300).map_err(|_| bad("TSIG key"))?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let verifier = message
        .finalize(&signer, now)
        .map_err(|e| AcmeError::Provider(format!("RFC 2136: signing failed: {e}")))?;
    let wire = message
        .to_vec()
        .map_err(|e| AcmeError::Provider(format!("RFC 2136: {e}")))?;
    let reply = tcp_exchange(&settings.server, &wire)?;
    let answer = Message::from_vec(&reply)
        .map_err(|_| AcmeError::Provider("RFC 2136: unreadable answer".into()))?;
    if answer.metadata.id != message.metadata.id {
        return Err(AcmeError::Provider("RFC 2136: answer id mismatch".into()));
    }
    match answer.metadata.response_code {
        // Success only counts when signed with the same key.
        ResponseCode::NoError => match verifier {
            Some(mut verifier) => verifier
                .verify(&reply)
                .map(|_| ())
                .map_err(|_| AcmeError::Provider("RFC 2136: answer signature invalid".into())),
            None => Ok(()),
        },
        code => Err(AcmeError::Provider(format!(
            "RFC 2136: server answered {code} (check key, algorithm and update policy)"
        ))),
    }
}

/// `host`, `host:port`, `ip`, `[v6]:port` → `host:port`, default port 53.
fn server_target(server: &str) -> String {
    let server = server.trim();
    if server.parse::<std::net::SocketAddr>().is_ok() {
        return server.to_owned();
    }
    if let Ok(ip) = server.parse::<std::net::IpAddr>() {
        return std::net::SocketAddr::new(ip, 53).to_string();
    }
    match server.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && port.parse::<u16>().is_ok() => {
            server.to_owned()
        }
        _ => format!("{server}:53"),
    }
}

/// One DNS message over TCP (RFC 1035 4.2.2 length prefix).
fn tcp_exchange(server: &str, wire: &[u8]) -> Result<Vec<u8>, AcmeError> {
    let target = server_target(server);
    let net = |e: std::io::Error| AcmeError::Network(format!("RFC 2136 server {target}: {e}"));
    let addr = target
        .to_socket_addrs()
        .map_err(net)?
        .next()
        .ok_or_else(|| AcmeError::Network(format!("RFC 2136 server {target} not found")))?;
    let mut stream = TcpStream::connect_timeout(&addr, RFC2136_TIMEOUT).map_err(net)?;
    stream
        .set_read_timeout(Some(RFC2136_TIMEOUT))
        .map_err(net)?;
    stream
        .set_write_timeout(Some(RFC2136_TIMEOUT))
        .map_err(net)?;
    let len = u16::try_from(wire.len())
        .map_err(|_| AcmeError::Provider("RFC 2136: message too large".into()))?;
    let mut out = len.to_be_bytes().to_vec();
    out.extend_from_slice(wire);
    stream.write_all(&out).map_err(net)?;
    let mut len = [0u8; 2];
    stream.read_exact(&mut len).map_err(net)?;
    let mut reply = vec![0u8; u16::from_be_bytes(len) as usize];
    stream.read_exact(&mut reply).map_err(net)?;
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_skip_underscore_labels() {
        assert_eq!(
            candidates("_acme-challenge.www.example.com"),
            vec!["www.example.com", "example.com"]
        );
        assert!(candidates("com").is_empty());
    }

    #[test]
    fn relative_names() {
        assert_eq!(
            relative("_acme-challenge.example.com", "example.com"),
            "_acme-challenge"
        );
        assert_eq!(relative("example.com", "example.com"), "@");
    }

    #[test]
    fn server_targets() {
        assert_eq!(server_target("10.0.0.1"), "10.0.0.1:53");
        assert_eq!(server_target("10.0.0.1:5353"), "10.0.0.1:5353");
        assert_eq!(server_target("fd00::1"), "[fd00::1]:53");
        assert_eq!(server_target("[fd00::1]:54"), "[fd00::1]:54");
        assert_eq!(server_target("ns1.example.com"), "ns1.example.com:53");
        assert_eq!(server_target("ns1.example.com:54"), "ns1.example.com:54");
    }

    #[test]
    fn rfc2136_needs_fields() {
        let mut s = ProviderSettings::default();
        assert!(validate(ProviderKind::Rfc2136, &s).is_err());
        s.server = "10.0.0.1".into();
        s.zone = "example.com".into();
        s.key_name = "acme-key".into();
        assert!(validate(ProviderKind::Rfc2136, &s).is_ok());
        assert!(validate(ProviderKind::Cloudflare, &ProviderSettings::default()).is_ok());
    }

    #[test]
    fn rfc2136_rejects_outside_zone() {
        let settings = ProviderSettings {
            server: "127.0.0.1".into(),
            zone: "example.com".into(),
            key_name: "k".into(),
            algorithm: TsigAlg::HmacSha256,
        };
        let access = ProviderAccess {
            kind: ProviderKind::Rfc2136,
            settings: &settings,
            secret: "c2VjcmV0",
        };
        assert!(find_zone(&Http::new(), &access, "_acme-challenge.other.org").is_err());
        assert_eq!(
            find_zone(&Http::new(), &access, "_acme-challenge.a.example.com").unwrap(),
            "example.com"
        );
    }
}
