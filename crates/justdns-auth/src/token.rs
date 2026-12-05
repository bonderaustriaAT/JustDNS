// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! API tokens: long-lived bearer secrets for scripts and integrations.
//!
//! Only a SHA-256 hash is stored. The plaintext (`jdns_` + 32 random bytes,
//! base64url) is shown once at creation. High entropy, so a plain hash is enough
//! (no Argon2 needed per request).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::role::Role;

/// Prefix of every token, so it is recognisable in configs and leak scanners.
pub const TOKEN_PREFIX: &str = "jdns_";
/// Random bytes per token.
const TOKEN_BYTES: usize = 32;
/// Characters of the secret shown as a hint in lists (after the prefix).
const HINT_CHARS: usize = 6;
/// Longest token name.
pub const MAX_TOKEN_NAME_CHARS: usize = 64;
/// Most tokens one account may hold.
pub const MAX_TOKENS_PER_USER: usize = 20;
/// Longest bearer value accepted before hashing.
pub const MAX_TOKEN_LEN: usize = 128;

/// One stored token. Travels with its [`crate::User`] (sealed file, HA sync).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiToken {
    pub id: String,
    pub name: String,
    /// Upper bound; the effective role is also capped by the owner's role.
    pub role: Role,
    /// `jdns_` plus the first characters, for recognising a token in a list.
    pub hint: String,
    /// Lowercase hex SHA-256 of the full token.
    pub hash: String,
    pub created_ms: u64,
}

/// A hash-free view of a token for the UI.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiTokenInfo {
    pub id: String,
    pub name: String,
    pub role: Role,
    pub hint: String,
    pub created_ms: u64,
}

impl ApiTokenInfo {
    pub(crate) fn of(token: &ApiToken) -> Self {
        Self {
            id: token.id.clone(),
            name: token.name.clone(),
            role: token.role,
            hint: token.hint.clone(),
            created_ms: token.created_ms,
        }
    }
}

/// A fresh token: plaintext secret plus the record to store.
pub(crate) fn generate(
    name: String,
    role: Role,
    now_ms: u64,
) -> Result<(String, ApiToken), String> {
    let mut raw = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut raw).map_err(|e| format!("no randomness: {e}"))?;
    let secret = format!("{TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(raw));
    let mut id_raw = [0u8; 8];
    getrandom::fill(&mut id_raw).map_err(|e| format!("no randomness: {e}"))?;
    let id = hex(&id_raw);
    let hint = secret
        .chars()
        .take(TOKEN_PREFIX.len() + HINT_CHARS)
        .collect();
    let record = ApiToken {
        id,
        name,
        role,
        hint,
        hash: hash(&secret),
        created_ms: now_ms,
    };
    Ok((secret, record))
}

/// Lowercase hex SHA-256 of a token.
pub(crate) fn hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

/// Constant-time equality of two hex hashes.
pub(crate) fn same_hash(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Whether `value` looks like a token (cheap pre-check before hashing).
pub fn looks_like_token(value: &str) -> bool {
    value.len() <= MAX_TOKEN_LEN && value.starts_with(TOKEN_PREFIX)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_token_matches_only_its_hash() {
        let (secret, rec) = generate("ha".into(), Role::Viewer, 1).unwrap();
        assert!(secret.starts_with(TOKEN_PREFIX));
        assert!(looks_like_token(&secret));
        assert!(same_hash(&hash(&secret), &rec.hash));
        assert!(!same_hash(&hash("jdns_other"), &rec.hash));
        assert!(
            rec.hint.starts_with(TOKEN_PREFIX) && rec.hint.len() == TOKEN_PREFIX.len() + HINT_CHARS
        );
        assert!(!rec.hash.contains(&secret));
        let (other, _) = generate("ha".into(), Role::Viewer, 1).unwrap();
        assert_ne!(secret, other);
    }

    #[test]
    fn rejects_non_tokens() {
        assert!(!looks_like_token("abc"));
        assert!(!looks_like_token(&format!("jdns_{}", "x".repeat(200))));
        assert!(!same_hash("ab", "abc"));
    }
}
