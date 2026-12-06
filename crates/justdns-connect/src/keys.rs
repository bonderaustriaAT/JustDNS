// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! SSH private keys: import, generate, load.
//!
//! Stored form is always unencrypted OpenSSH PEM (inside the sealed file).

use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::{Algorithm, HashAlg, PrivateKey, decode_secret_key};
use serde::Serialize;
use zeroize::Zeroizing;

const MAX_PEM: usize = 16 * 1024;
const MAX_PASSPHRASE: usize = 1024;
const MIN_RSA_BITS: u32 = 2048;

/// Public facts about a key, safe to show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyInfo {
    /// OpenSSH line, e.g. `ssh-ed25519 AAAA… comment`.
    pub public_key: String,
    /// `SHA256:…`
    pub fingerprint: String,
    pub algorithm: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum KeyError {
    #[error("key is too large")]
    TooLarge,
    #[error("key could not be read or the passphrase is wrong")]
    Unreadable,
    #[error("key type {0} is not supported")]
    Unsupported(String),
    #[error("RSA keys need at least {MIN_RSA_BITS} bits")]
    WeakRsa,
}

fn info(key: &PrivateKey) -> KeyInfo {
    KeyInfo {
        public_key: key.public_key().to_openssh().unwrap_or_default(),
        fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        algorithm: key.algorithm().as_str().to_owned(),
    }
}

fn check_algorithm(key: &PrivateKey) -> Result<(), KeyError> {
    match key.algorithm() {
        Algorithm::Ed25519 | Algorithm::Ecdsa { .. } => Ok(()),
        Algorithm::Rsa { .. } => {
            let bits = key.key_data().rsa().map_or(0, |k| k.key_size());
            if bits >= MIN_RSA_BITS {
                Ok(())
            } else {
                Err(KeyError::WeakRsa)
            }
        }
        other => Err(KeyError::Unsupported(other.as_str().to_owned())),
    }
}

fn store_form(key: &PrivateKey) -> Result<Zeroizing<String>, KeyError> {
    key.to_openssh(LineEnding::LF)
        .map_err(|_| KeyError::Unreadable)
}

/// Read a pasted private key (OpenSSH, PEM, PKCS#8, PuTTY), decrypt with
/// `passphrase` if needed. Returns the stored form and its public facts.
pub fn import(
    pem: &str,
    passphrase: Option<&str>,
) -> Result<(Zeroizing<String>, KeyInfo), KeyError> {
    if pem.len() > MAX_PEM || passphrase.is_some_and(|p| p.len() > MAX_PASSPHRASE) {
        return Err(KeyError::TooLarge);
    }
    let passphrase = passphrase.filter(|p| !p.is_empty());
    let key = decode_secret_key(pem, passphrase).map_err(|_| KeyError::Unreadable)?;
    let key = if key.is_encrypted() {
        key.decrypt(passphrase.ok_or(KeyError::Unreadable)?)
            .map_err(|_| KeyError::Unreadable)?
    } else {
        key
    };
    check_algorithm(&key)?;
    Ok((store_form(&key)?, info(&key)))
}

/// New ed25519 key. `comment` ends up in the public key line.
pub fn generate(comment: &str) -> (Zeroizing<String>, KeyInfo) {
    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::fill(seed.as_mut()).expect("system RNG");
    let mut key = PrivateKey::from(Ed25519Keypair::from_seed(&seed));
    let comment: String = comment
        .chars()
        .filter(|c| c.is_ascii_graphic())
        .take(64)
        .collect();
    key.set_comment(comment);
    let stored = store_form(&key).expect("fresh ed25519 key encodes");
    (stored, info(&key))
}

/// Parse the stored form back into a key for authentication.
pub fn load(stored: &str) -> Result<PrivateKey, KeyError> {
    PrivateKey::from_openssh(stored).map_err(|_| KeyError::Unreadable)
}

/// Public facts of a stored key.
pub fn describe(stored: &str) -> Result<KeyInfo, KeyError> {
    load(stored).map(|k| info(&k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_roundtrip() {
        let (stored, info) = generate("JustConnect test!");
        assert!(stored.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"));
        assert!(info.public_key.starts_with("ssh-ed25519 AAAA"));
        assert!(info.public_key.ends_with("JustConnecttest!"));
        assert!(info.fingerprint.starts_with("SHA256:"));
        assert_eq!(describe(&stored).unwrap(), info);
        let (other, _) = generate("x");
        assert_ne!(*stored, *other);
    }

    #[test]
    fn import_own_export() {
        let (stored, info) = generate("a");
        let (again, info2) = import(&stored, None).unwrap();
        assert_eq!(info, info2);
        assert_eq!(*again, *stored);
    }

    #[test]
    fn import_encrypted_needs_passphrase() {
        let (stored, info) = generate("enc");
        let key = load(&stored).unwrap();
        let mut rng = TestRng;
        let encrypted = key.encrypt(&mut rng, "geheim").unwrap();
        let pem = encrypted.to_openssh(LineEnding::LF).unwrap();
        assert_eq!(import(&pem, None).unwrap_err(), KeyError::Unreadable);
        assert_eq!(
            import(&pem, Some("falsch")).unwrap_err(),
            KeyError::Unreadable
        );
        let (plain, got) = import(&pem, Some("geheim")).unwrap();
        assert_eq!(got, info);
        assert!(!load(&plain).unwrap().is_encrypted());
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(import("hallo", None).unwrap_err(), KeyError::Unreadable);
        assert_eq!(
            import(&"A".repeat(MAX_PEM + 1), None).unwrap_err(),
            KeyError::TooLarge
        );
    }

    /// Test RNG from getrandom.
    struct TestRng;

    impl russh::keys::ssh_key::rand_core::TryRng for TestRng {
        type Error = core::convert::Infallible;
        fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
            let mut b = [0u8; 4];
            getrandom::fill(&mut b).unwrap();
            Ok(u32::from_le_bytes(b))
        }
        fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
            let mut b = [0u8; 8];
            getrandom::fill(&mut b).unwrap();
            Ok(u64::from_le_bytes(b))
        }
        fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
            getrandom::fill(dst).unwrap();
            Ok(())
        }
    }

    impl russh::keys::ssh_key::rand_core::TryCryptoRng for TestRng {}
}
