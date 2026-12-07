// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! ACME protocol client (RFC 8555), blocking.

use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::AcmeError;
use crate::http::{Http, Method, Reply};
use crate::jws::{AccountKey, eab};

const JOSE: &str = "application/jose+json";
const BAD_NONCE: &str = "urn:ietf:params:acme:error:badNonce";
const POLL_STEP: Duration = Duration::from_secs(3);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Directory {
    new_nonce: String,
    new_account: String,
    new_order: String,
    #[serde(default)]
    revoke_cert: Option<String>,
    #[serde(default)]
    meta: DirectoryMeta,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DirectoryMeta {
    #[serde(default)]
    external_account_required: bool,
}

/// RFC 7807 problem document.
#[derive(Debug, Default, Deserialize)]
pub struct Problem {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub subproblems: Vec<Problem>,
}

impl Problem {
    pub fn message(&self) -> String {
        let short = self
            .kind
            .rsplit(':')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("error");
        // Boulder repeats the same text per name: keep the first, drop prefixes.
        let tail = |d: &str| d.rsplit(" :: ").next().unwrap_or(d).trim().to_owned();
        let mut parts: Vec<String> = Vec::new();
        for detail in
            std::iter::once(&self.detail).chain(self.subproblems.iter().map(|p| &p.detail))
        {
            let detail = tail(detail);
            if !detail.is_empty() && !parts.contains(&detail) {
                parts.push(detail);
            }
        }
        let mut text = if parts.is_empty() {
            short.to_owned()
        } else {
            format!("{short}: {}", parts.join("; "))
        };
        if text.chars().count() > MAX_MESSAGE {
            text = text.chars().take(MAX_MESSAGE).collect::<String>() + " …";
        }
        text
    }
}

const MAX_MESSAGE: usize = 240;

#[derive(Debug, Deserialize)]
pub struct Order {
    pub status: String,
    #[serde(default)]
    pub authorizations: Vec<String>,
    pub finalize: String,
    #[serde(default)]
    pub certificate: Option<String>,
    #[serde(default)]
    pub error: Option<Problem>,
}

#[derive(Debug, Deserialize)]
pub struct Identifier {
    pub value: String,
}

#[derive(Debug, Deserialize)]
pub struct Challenge {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub error: Option<Problem>,
}

#[derive(Debug, Deserialize)]
pub struct Authorization {
    pub identifier: Identifier,
    pub status: String,
    #[serde(default)]
    pub challenges: Vec<Challenge>,
}

impl Authorization {
    /// First challenge error, if the CA reported one.
    pub fn error(&self) -> Option<String> {
        self.challenges
            .iter()
            .find_map(|c| c.error.as_ref())
            .map(Problem::message)
    }
}

pub struct Client {
    http: Http,
    dir: Directory,
    key: AccountKey,
    kid: Option<String>,
    nonce: Option<String>,
}

impl Client {
    pub fn connect(http: Http, directory_url: &str, key: AccountKey) -> Result<Self, AcmeError> {
        let reply = http.request(Method::Get, directory_url, &[], None)?;
        if !reply.ok() {
            return Err(AcmeError::Protocol(format!(
                "CA directory not reachable (HTTP {})",
                reply.status
            )));
        }
        let dir: Directory = serde_json::from_slice(&reply.body)
            .map_err(|_| AcmeError::Protocol("CA directory unreadable".into()))?;
        Ok(Self {
            http,
            dir,
            key,
            kid: None,
            nonce: None,
        })
    }

    pub fn key(&self) -> &AccountKey {
        &self.key
    }

    pub fn eab_required(&self) -> bool {
        self.dir.meta.external_account_required
    }

    fn fresh_nonce(&mut self) -> Result<String, AcmeError> {
        if let Some(nonce) = self.nonce.take() {
            return Ok(nonce);
        }
        let url = self.dir.new_nonce.clone();
        let reply = self.http.request(Method::Head, &url, &[], None)?;
        reply
            .nonce
            .ok_or_else(|| AcmeError::Protocol("CA sent no nonce".into()))
    }

    /// Signed POST; `payload` None = POST-as-GET.
    fn post(&mut self, url: &str, payload: Option<&Value>) -> Result<Reply, AcmeError> {
        self.post_with(url, payload, None)
    }

    fn post_with(
        &mut self,
        url: &str,
        payload: Option<&Value>,
        jwk_extra: Option<&Value>,
    ) -> Result<Reply, AcmeError> {
        for _ in 0..3 {
            let nonce = self.fresh_nonce()?;
            let mut protected = json!({ "alg": "ES256", "nonce": nonce, "url": url });
            match &self.kid {
                Some(kid) if jwk_extra.is_none() => protected["kid"] = json!(kid),
                _ => protected["jwk"] = self.key.jwk(),
            }
            let body = serde_json::to_vec(&self.key.sign(&protected, payload)?).unwrap_or_default();
            let reply = self
                .http
                .request(Method::Post, url, &[], Some((JOSE, &body)))?;
            self.nonce = reply.nonce.clone();
            if reply.ok() {
                return Ok(reply);
            }
            let problem: Problem = serde_json::from_slice(&reply.body).unwrap_or_default();
            if problem.kind == BAD_NONCE {
                continue;
            }
            return Err(AcmeError::Ca(if problem.kind.is_empty() {
                format!("HTTP {}", reply.status)
            } else {
                problem.message()
            }));
        }
        Err(AcmeError::Ca("CA kept rejecting the nonce".into()))
    }

    /// Create or look up the account for this key. Returns its URL.
    pub fn account(
        &mut self,
        contact: Option<&str>,
        eab_creds: Option<(&str, &str)>,
    ) -> Result<String, AcmeError> {
        let url = self.dir.new_account.clone();
        let mut payload = json!({ "termsOfServiceAgreed": true });
        if let Some(mail) = contact.filter(|m| !m.trim().is_empty()) {
            payload["contact"] = json!([format!("mailto:{}", mail.trim())]);
        }
        if let Some((kid, hmac)) = eab_creds {
            payload["externalAccountBinding"] = eab(kid, hmac, &url, &self.key.jwk())?;
        } else if self.eab_required() {
            return Err(AcmeError::Config(
                "this CA needs EAB credentials (key id and HMAC key)".into(),
            ));
        }
        let jwk = self.key.jwk();
        let reply = self.post_with(&url, Some(&payload), Some(&jwk))?;
        let kid = reply
            .location
            .ok_or_else(|| AcmeError::Protocol("CA sent no account URL".into()))?;
        self.kid = Some(kid.clone());
        Ok(kid)
    }

    /// Revoke `cert_der`: with the account (`kid`) after [`Self::account`],
    /// else signed with the client key as `jwk` (certificate key). Already
    /// revoked counts as done.
    pub fn revoke(&mut self, cert_der: &[u8], reason: Option<u8>) -> Result<(), AcmeError> {
        let url = self
            .dir
            .revoke_cert
            .clone()
            .ok_or_else(|| AcmeError::Protocol("CA offers no revocation".into()))?;
        let mut payload = json!({ "certificate": crate::jws::b64(cert_der) });
        if let Some(reason) = reason {
            payload["reason"] = json!(reason);
        }
        let result = if self.kid.is_some() {
            self.post(&url, Some(&payload))
        } else {
            let jwk = self.key.jwk();
            self.post_with(&url, Some(&payload), Some(&jwk))
        };
        match result {
            Ok(_) => Ok(()),
            Err(AcmeError::Ca(message)) if message.starts_with("alreadyRevoked") => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn new_order(&mut self, domains: &[String]) -> Result<(String, Order), AcmeError> {
        let identifiers: Vec<Value> = domains
            .iter()
            .map(|d| json!({ "type": "dns", "value": d }))
            .collect();
        let url = self.dir.new_order.clone();
        let reply = self.post(&url, Some(&json!({ "identifiers": identifiers })))?;
        let location = reply
            .location
            .clone()
            .ok_or_else(|| AcmeError::Protocol("CA sent no order URL".into()))?;
        Ok((location, parse(&reply)?))
    }

    pub fn authorization(&mut self, url: &str) -> Result<Authorization, AcmeError> {
        let reply = self.post(url, None)?;
        parse(&reply)
    }

    /// Tell the CA the challenge is ready.
    pub fn respond(&mut self, challenge_url: &str) -> Result<(), AcmeError> {
        self.post(challenge_url, Some(&json!({})))?;
        Ok(())
    }

    /// Wait for an authorization to leave `pending`.
    pub fn wait_authorization(
        &mut self,
        url: &str,
        timeout: Duration,
    ) -> Result<Authorization, AcmeError> {
        let start = Instant::now();
        loop {
            let authz = self.authorization(url)?;
            if authz.status != "pending" || start.elapsed() > timeout {
                return Ok(authz);
            }
            std::thread::sleep(POLL_STEP);
        }
    }

    pub fn finalize(&mut self, url: &str, csr_der: &[u8]) -> Result<Order, AcmeError> {
        use base64::Engine;
        let csr = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(csr_der);
        let reply = self.post(url, Some(&json!({ "csr": csr })))?;
        parse(&reply)
    }

    pub fn wait_order(&mut self, url: &str, timeout: Duration) -> Result<Order, AcmeError> {
        let start = Instant::now();
        loop {
            let reply = self.post(url, None)?;
            let order: Order = parse(&reply)?;
            let busy = matches!(order.status.as_str(), "pending" | "processing");
            if !busy || start.elapsed() > timeout {
                return Ok(order);
            }
            std::thread::sleep(POLL_STEP);
        }
    }

    pub fn download(&mut self, url: &str) -> Result<String, AcmeError> {
        let reply = self.post(url, None)?;
        let pem = String::from_utf8(reply.body)
            .map_err(|_| AcmeError::Protocol("certificate is not text".into()))?;
        if !pem.contains("-----BEGIN CERTIFICATE-----") {
            return Err(AcmeError::Protocol("CA returned no PEM certificate".into()));
        }
        Ok(pem)
    }
}

fn parse<T: serde::de::DeserializeOwned>(reply: &Reply) -> Result<T, AcmeError> {
    serde_json::from_slice(&reply.body)
        .map_err(|_| AcmeError::Protocol(format!("unexpected CA answer: {}", reply.text())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problem_message_is_short() {
        let p: Problem = serde_json::from_value(json!({
            "type": "urn:ietf:params:acme:error:rateLimited",
            "detail": "too many",
            "subproblems": [{"detail": "a"}]
        }))
        .unwrap();
        assert_eq!(p.message(), "rateLimited: too many; a");
    }

    #[test]
    fn problem_message_drops_repeats() {
        let same = "Error creating new order :: forbidden by policy";
        let p: Problem = serde_json::from_value(json!({
            "type": "urn:ietf:params:acme:error:rejectedIdentifier",
            "detail": same,
            "subproblems": [{"detail": same}, {"detail": same}]
        }))
        .unwrap();
        assert_eq!(p.message(), "rejectedIdentifier: forbidden by policy");
    }

    #[test]
    fn authz_error_from_challenge() {
        let a: Authorization = serde_json::from_value(json!({
            "identifier": {"type":"dns","value":"x.example"},
            "status": "invalid",
            "challenges": [{"type":"dns-01","url":"u","token":"t","error":{"type":"urn:ietf:params:acme:error:unauthorized","detail":"no TXT"}}]
        }))
        .unwrap();
        assert_eq!(a.error().unwrap(), "unauthorized: no TXT");
    }
}
