// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Signed remember-me tokens for persistent device login.
//!
//! A token is `hex(username_bytes):expiry_unix:hex(hmac)`. The HMAC covers
//! `username|expiry|password_hash_prefix` so it becomes invalid on password
//! change without any extra state. The signing key is generated once and
//! persisted alongside the account file.

use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use ring::hmac;

/// 30 days in seconds.
pub const REMEMBER_TTL_SECS: u64 = 60 * 60 * 24 * 30;

/// Bytes of the password hash baked into the HMAC payload.
const HASH_PREFIX_LEN: usize = 48;

/// The signing key, loaded from or created at a file next to auth.json.
pub struct RememberKey {
    key: hmac::Key,
}

impl RememberKey {
    /// Load the key from `path`, creating it with 32 bytes of OS randomness
    /// if the file does not exist yet.
    pub fn load_or_create(path: impl Into<PathBuf>) -> Result<Self, io::Error> {
        let path = path.into();
        let raw = match std::fs::read(&path) {
            Ok(bytes) if bytes.len() >= 32 => bytes[..32].to_vec(),
            Ok(_) => {
                let fresh = fresh_key()?;
                std::fs::write(&path, &fresh)?;
                fresh
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let fresh = fresh_key()?;
                std::fs::write(&path, &fresh)?;
                fresh
            }
            Err(e) => return Err(e),
        };
        Ok(Self {
            key: hmac::Key::new(hmac::HMAC_SHA256, &raw),
        })
    }

    /// Mint a remember token for `username`. `password_hash` is the current
    /// Argon2 PHC string; a prefix is baked into the HMAC so a password change
    /// silently invalidates the token.
    pub fn mint(&self, username: &str, password_hash: &str) -> String {
        let expiry = now_secs() + REMEMBER_TTL_SECS;
        let hash_prefix = truncated_hash(password_hash);
        let payload = format!("{username}|{expiry}|{hash_prefix}");
        let tag = hmac::sign(&self.key, payload.as_bytes());
        format!(
            "{}:{}:{}",
            hex_encode(username.as_bytes()),
            expiry,
            hex_encode(tag.as_ref()),
        )
    }

    /// Verify a token. Returns `Some(username)` on success.
    /// `hash_for` looks up the current password hash for a username.
    pub fn verify(&self, token: &str, hash_for: impl Fn(&str) -> Option<String>) -> Option<String> {
        let mut parts = token.splitn(3, ':');
        let user_hex = parts.next()?;
        let expiry_str = parts.next()?;
        let tag_hex = parts.next()?;

        let username = String::from_utf8(hex_decode(user_hex)?).ok()?;
        let expiry: u64 = expiry_str.parse().ok()?;

        if now_secs() > expiry {
            return None;
        }

        let password_hash = hash_for(&username)?;
        let hash_prefix = truncated_hash(&password_hash);
        let payload = format!("{username}|{expiry}|{hash_prefix}");

        let tag_bytes = hex_decode(tag_hex)?;
        hmac::verify(&self.key, payload.as_bytes(), &tag_bytes).ok()?;

        Some(username)
    }
}

fn truncated_hash(phc: &str) -> &str {
    let end = phc.len().min(HASH_PREFIX_LEN);
    &phc[..end]
}

fn fresh_key() -> Result<Vec<u8>, io::Error> {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).map_err(io::Error::other)?;
    Ok(buf.to_vec())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from_digit((*b >> 4) as u32, 16).unwrap());
        out.push(char::from_digit((*b & 0x0f) as u32, 16).unwrap());
    }
    out
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let hi = char::from(bytes[i]).to_digit(16)?;
        let lo = char::from(bytes[i + 1]).to_digit(16)?;
        out.push((hi as u8) << 4 | lo as u8);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn temp_key() -> (RememberKey, tempfile::NamedTempFile) {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        let key_bytes = fresh_key().unwrap();
        f.write_all(&key_bytes).unwrap();
        let key = RememberKey::load_or_create(f.path()).unwrap();
        (key, f)
    }

    #[test]
    fn roundtrip() {
        let (key, _f) = temp_key();
        let hash = "$argon2id$v=19$m=65536,t=3,p=1$salt$longhashvalue";
        let token = key.mint("admin", hash);
        let result = key.verify(&token, |u| {
            assert_eq!(u, "admin");
            Some(hash.to_owned())
        });
        assert_eq!(result.as_deref(), Some("admin"));
    }

    #[test]
    fn wrong_password_hash_rejects() {
        let (key, _f) = temp_key();
        let hash_old = "$argon2id$v=19$m=65536,t=3,p=1$salt$oldhashvalue";
        let hash_new = "$argon2id$v=19$m=65536,t=3,p=1$salt$newhashvalue";
        let token = key.mint("admin", hash_old);
        let result = key.verify(&token, |_| Some(hash_new.to_owned()));
        assert_eq!(result, None);
    }

    #[test]
    fn unknown_user_rejects() {
        let (key, _f) = temp_key();
        let token = key.mint("admin", "hash");
        let result = key.verify(&token, |_| None);
        assert_eq!(result, None);
    }

    #[test]
    fn tampered_token_rejects() {
        let (key, _f) = temp_key();
        let token = key.mint("admin", "hash");
        let tampered = format!("{token}ff");
        let result = key.verify(&tampered, |_| Some("hash".to_owned()));
        assert_eq!(result, None);
    }

    #[test]
    fn creates_key_file_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("remember.key");
        assert!(!path.exists());
        let _key = RememberKey::load_or_create(&path).unwrap();
        assert!(path.exists());
        assert_eq!(std::fs::read(&path).unwrap().len(), 32);
    }
}
