// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `justconnect-secrets.json`: keys and passwords, sealed as one file with the
//! node master key. Decrypted only on demand, never cached.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use justdns_secret::{Sealer, is_sealed};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::store::{ConnectError, write_bytes_atomic};

const PURPOSE: &str = "justconnect-secrets-v1";

/// One stored secret.
#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Secret {
    /// Unencrypted OpenSSH private key.
    Key {
        openssh: String,
    },
    Password {
        password: String,
    },
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Secret::Key { .. } => f.write_str("Secret::Key(..)"),
            Secret::Password { .. } => f.write_str("Secret::Password(..)"),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct SecretsFile {
    secrets: BTreeMap<String, Secret>,
}

pub struct SecretStore {
    path: PathBuf,
    sealer: Sealer,
    lock: Mutex<()>,
}

impl SecretStore {
    pub fn new(path: impl Into<PathBuf>, sealer: Sealer) -> Self {
        Self {
            path: path.into(),
            sealer,
            lock: Mutex::new(()),
        }
    }

    fn broken() -> ConnectError {
        ConnectError::Secrets("JustConnect secrets file can not be opened".into())
    }

    /// Missing file = empty. Plaintext, foreign key or damage = error.
    fn read(&self) -> Result<SecretsFile, ConnectError> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(SecretsFile::default()),
            Err(source) => {
                return Err(ConnectError::Io {
                    path: self.path.clone(),
                    source,
                });
            }
        };
        if !is_sealed(&bytes) {
            return Err(Self::broken());
        }
        let plain = Zeroizing::new(self.sealer.open(PURPOSE, &bytes).ok_or_else(Self::broken)?);
        serde_json::from_slice(&plain).map_err(|_| Self::broken())
    }

    fn write(&self, file: &SecretsFile) -> Result<(), ConnectError> {
        let plain = Zeroizing::new(serde_json::to_vec(file).expect("secrets serialise"));
        write_bytes_atomic(&self.path, &self.sealer.seal(PURPOSE, &plain))
    }

    fn change<T>(&self, f: impl FnOnce(&mut SecretsFile) -> T) -> Result<T, ConnectError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut file = self.read()?;
        let out = f(&mut file);
        self.write(&file)?;
        Ok(out)
    }

    pub fn get(&self, id: &str) -> Result<Option<Secret>, ConnectError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self.read()?.secrets.remove(id))
    }

    pub fn put(&self, id: &str, secret: Secret) -> Result<(), ConnectError> {
        self.change(|file| {
            file.secrets.insert(id.to_owned(), secret);
        })
    }

    pub fn remove(&self, ids: &[String]) -> Result<(), ConnectError> {
        if ids.is_empty() {
            return Ok(());
        }
        self.change(|file| {
            for id in ids {
                file.secrets.remove(id);
            }
        })
    }

    /// Every secret, for backup and HA sync.
    pub fn all(&self) -> Result<BTreeMap<String, Secret>, ConnectError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(std::mem::take(&mut self.read()?.secrets))
    }

    /// Replace the whole set (restore, HA sync). A broken file is overwritten.
    /// Unchanged content is not written again.
    pub fn replace_all(&self, secrets: BTreeMap<String, Secret>) -> Result<(), ConnectError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let next = SecretsFile { secrets };
        match self.read() {
            Ok(current) => {
                let same = Zeroizing::new(serde_json::to_vec(&current).expect("secrets serialise"))
                    == Zeroizing::new(serde_json::to_vec(&next).expect("secrets serialise"));
                if same {
                    return Ok(());
                }
            }
            // Unreadable file goes aside, never overwritten.
            Err(_) => {
                let aside = self.path.with_extension(format!("json.broken-{}", crate::store::now_ms()));
                let _ = std::fs::rename(&self.path, aside);
            }
        }
        self.write(&next)
    }

    /// Drop every secret whose id `keep` rejects. Returns how many went.
    pub fn retain(&self, keep: impl Fn(&str) -> bool) -> Result<usize, ConnectError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut file = self.read()?;
        let before = file.secrets.len();
        file.secrets.retain(|id, _| keep(id));
        let gone = before - file.secrets.len();
        if gone > 0 {
            self.write(&file)?;
        }
        Ok(gone)
    }

    #[cfg(test)]
    pub(crate) fn ids(&self) -> Vec<String> {
        self.read().unwrap().secrets.keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, SecretStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = SecretStore::new(
            dir.path().join("justconnect-secrets.json"),
            Sealer::ephemeral(),
        );
        (dir, s)
    }

    #[test]
    fn put_get_remove() {
        let (_d, s) = store();
        assert!(s.get("a").unwrap().is_none());
        s.put(
            "a",
            Secret::Password {
                password: "geheim-123".into(),
            },
        )
        .unwrap();
        match &s.get("a").unwrap() {
            Some(Secret::Password { password }) => assert_eq!(password, "geheim-123"),
            other => panic!("{other:?}"),
        }
        s.remove(&["a".into()]).unwrap();
        assert!(s.get("a").unwrap().is_none());
    }

    #[test]
    fn file_is_sealed_no_plaintext() {
        let (_d, s) = store();
        s.put(
            "a",
            Secret::Password {
                password: "geheim-123".into(),
            },
        )
        .unwrap();
        let raw = std::fs::read(&s.path).unwrap();
        assert!(is_sealed(&raw));
        assert!(!String::from_utf8_lossy(&raw).contains("geheim"));
    }

    #[test]
    fn foreign_key_or_plaintext_refused() {
        let (_d, s) = store();
        s.put(
            "a",
            Secret::Password {
                password: "x".into(),
            },
        )
        .unwrap();
        let other = SecretStore::new(&s.path, Sealer::ephemeral());
        assert!(matches!(other.get("a"), Err(ConnectError::Secrets(_))));
        assert!(matches!(
            other.put(
                "b",
                Secret::Password {
                    password: "y".into()
                }
            ),
            Err(ConnectError::Secrets(_))
        ));
        std::fs::write(&s.path, br#"{"secrets":{}}"#).unwrap();
        assert!(matches!(s.get("a"), Err(ConnectError::Secrets(_))));
    }

    #[test]
    fn retain_prunes() {
        let (_d, s) = store();
        for id in ["a", "b", "c"] {
            s.put(
                id,
                Secret::Password {
                    password: id.into(),
                },
            )
            .unwrap();
        }
        assert_eq!(s.retain(|id| id != "b").unwrap(), 1);
        assert_eq!(s.ids(), vec!["a".to_owned(), "c".to_owned()]);
    }

    #[test]
    fn all_and_replace_all() {
        let (_d, s) = store();
        s.put("a", Secret::Password { password: "x".into() }).unwrap();
        let mut all = s.all().unwrap();
        assert_eq!(all.len(), 1);
        all.insert("b".into(), Secret::Password { password: "y".into() });
        s.replace_all(all).unwrap();
        assert_eq!(s.ids(), vec!["a".to_owned(), "b".to_owned()]);
        // Broken file goes aside, then gets replaced.
        std::fs::write(&s.path, b"kaputt").unwrap();
        assert!(s.all().is_err());
        s.replace_all(BTreeMap::new()).unwrap();
        assert!(s.all().unwrap().is_empty());
        let dir = s.path.parent().unwrap();
        assert!(std::fs::read_dir(dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("broken")));
    }

    #[test]
    fn debug_hides_content() {
        let s = Secret::Password {
            password: "geheim".into(),
        };
        assert!(!format!("{s:?}").contains("geheim"));
    }
}
