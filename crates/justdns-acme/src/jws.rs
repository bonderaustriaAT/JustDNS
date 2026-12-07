// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Account key (ECDSA P-256) and JWS signing (RFC 7515, RFC 8555 6.2).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::AcmeError;

/// ACME account key.
pub struct AccountKey {
    pair: EcdsaKeyPair,
    pkcs8: Zeroizing<Vec<u8>>,
}

impl AccountKey {
    pub fn generate() -> Result<Self, AcmeError> {
        let rng = SystemRandom::new();
        let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
            .map_err(|_| AcmeError::Crypto("account key generation failed".into()))?;
        Self::from_pkcs8(doc.as_ref())
    }

    pub fn from_pkcs8(der: &[u8]) -> Result<Self, AcmeError> {
        let pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, der, &SystemRandom::new())
                .map_err(|_| AcmeError::Crypto("account key unreadable".into()))?;
        Ok(Self {
            pair,
            pkcs8: Zeroizing::new(der.to_vec()),
        })
    }

    /// PKCS#8 DER, for the sealed secret store.
    pub fn pkcs8(&self) -> &[u8] {
        &self.pkcs8
    }

    fn xy(&self) -> (String, String) {
        // Uncompressed point: 0x04 || x || y.
        let point = self.pair.public_key().as_ref();
        (B64.encode(&point[1..33]), B64.encode(&point[33..65]))
    }

    pub fn jwk(&self) -> Value {
        let (x, y) = self.xy();
        json!({ "crv": "P-256", "kty": "EC", "x": x, "y": y })
    }

    /// RFC 7638 thumbprint, base64url.
    pub fn thumbprint(&self) -> String {
        let (x, y) = self.xy();
        let canonical = format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#);
        B64.encode(ring::digest::digest(
            &ring::digest::SHA256,
            canonical.as_bytes(),
        ))
    }

    /// Flattened JWS. `payload` None = POST-as-GET (empty payload).
    pub fn sign(&self, protected: &Value, payload: Option<&Value>) -> Result<Value, AcmeError> {
        let protected = B64.encode(serde_json::to_vec(protected).unwrap_or_default());
        let payload = match payload {
            Some(value) => B64.encode(serde_json::to_vec(value).unwrap_or_default()),
            None => String::new(),
        };
        let signature = self
            .pair
            .sign(
                &SystemRandom::new(),
                format!("{protected}.{payload}").as_bytes(),
            )
            .map_err(|_| AcmeError::Crypto("signing failed".into()))?;
        Ok(json!({
            "protected": protected,
            "payload": payload,
            "signature": B64.encode(signature.as_ref()),
        }))
    }
}

/// DNS-01 TXT value for a challenge token (RFC 8555 8.4).
pub fn dns01_value(token: &str, key: &AccountKey) -> String {
    let authorization = format!("{token}.{}", key.thumbprint());
    B64.encode(ring::digest::digest(
        &ring::digest::SHA256,
        authorization.as_bytes(),
    ))
}

/// base64url without padding.
pub fn b64(data: &[u8]) -> String {
    B64.encode(data)
}

/// Decode base64url or standard base64, padding optional.
pub fn decode_b64_lenient(input: &str) -> Option<Vec<u8>> {
    let cleaned: String = input
        .trim()
        .trim_end_matches('=')
        .chars()
        .map(|c| match c {
            '+' => '-',
            '/' => '_',
            other => other,
        })
        .collect();
    B64.decode(cleaned).ok()
}

/// External account binding (RFC 8555 7.3.4), HS256.
pub fn eab(kid: &str, hmac_key: &str, url: &str, jwk: &Value) -> Result<Value, AcmeError> {
    let key_bytes = Zeroizing::new(
        decode_b64_lenient(hmac_key)
            .filter(|bytes| !bytes.is_empty())
            .ok_or_else(|| AcmeError::Config("EAB HMAC key is not valid base64".into()))?,
    );
    let protected = B64.encode(
        serde_json::to_vec(&json!({ "alg": "HS256", "kid": kid, "url": url })).unwrap_or_default(),
    );
    let payload = B64.encode(serde_json::to_vec(jwk).unwrap_or_default());
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &key_bytes);
    let tag = ring::hmac::sign(&key, format!("{protected}.{payload}").as_bytes());
    Ok(json!({
        "protected": protected,
        "payload": payload,
        "signature": B64.encode(tag.as_ref()),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_roundtrip_keeps_thumbprint() {
        let key = AccountKey::generate().unwrap();
        let again = AccountKey::from_pkcs8(key.pkcs8()).unwrap();
        assert_eq!(key.thumbprint(), again.thumbprint());
        assert_eq!(key.thumbprint().len(), 43);
    }

    #[test]
    fn signature_verifies() {
        let key = AccountKey::generate().unwrap();
        let jws = key
            .sign(&json!({"alg":"ES256"}), Some(&json!({"a":1})))
            .unwrap();
        let input = format!(
            "{}.{}",
            jws["protected"].as_str().unwrap(),
            jws["payload"].as_str().unwrap()
        );
        let sig = B64.decode(jws["signature"].as_str().unwrap()).unwrap();
        let public = ring::signature::UnparsedPublicKey::new(
            &ring::signature::ECDSA_P256_SHA256_FIXED,
            key.pair.public_key().as_ref(),
        );
        public.verify(input.as_bytes(), &sig).unwrap();
    }

    #[test]
    fn post_as_get_has_empty_payload() {
        let key = AccountKey::generate().unwrap();
        let jws = key.sign(&json!({"alg":"ES256"}), None).unwrap();
        assert_eq!(jws["payload"], "");
    }

    #[test]
    fn lenient_base64_accepts_both_alphabets() {
        assert_eq!(decode_b64_lenient("-_8="), decode_b64_lenient("+/8"));
        assert!(decode_b64_lenient("!!").is_none());
    }

    #[test]
    fn eab_requires_valid_key() {
        let jwk = json!({});
        assert!(eab("kid", "%%%", "https://x", &jwk).is_err());
        let ok = eab("kid", "c2VjcmV0", "https://x", &jwk).unwrap();
        assert_eq!(ok["signature"].as_str().unwrap().len(), 43);
    }
}
