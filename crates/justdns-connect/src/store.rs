// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `justconnect.json`: load, validate, write atomically.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use tracing::warn;

use crate::model::{Data, Script};

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("{0}")]
    Invalid(String),
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Secrets(String),
    #[error("could not write {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

pub struct ConnectStore {
    path: PathBuf,
    data: RwLock<Arc<Data>>,
    write: Mutex<()>,
    clean: bool,
    /// File exists but could not be read: never overwrite it.
    locked: bool,
}

impl ConnectStore {
    /// Missing file = empty. Invalid file: repaired, else moved aside. A file
    /// that exists but cannot be read stays untouched and writes are refused.
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let (data, clean, locked) = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Data>(&bytes)
                .map_err(|e| e.to_string())
                .and_then(|mut d| {
                    d.repair();
                    d.validate().map(|()| d)
                }) {
                Ok(data) => (data, true, false),
                Err(error) => {
                    let aside = path.with_extension(format!("json.broken-{}", now_ms()));
                    warn!(%error, aside = %aside.display(), "JustConnect file unreadable, moved aside");
                    let _ = std::fs::rename(&path, &aside);
                    (Data::default(), false, false)
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => (Data::default(), true, false),
            Err(error) => {
                warn!(%error, path = %path.display(), "JustConnect file cannot be read, left as it is");
                (Data::default(), false, true)
            }
        };
        Self {
            path,
            data: RwLock::new(Arc::new(data)),
            write: Mutex::new(()),
            clean,
            locked,
        }
    }

    /// Loaded from a good file or none at all. False after a fallback.
    pub fn loaded_cleanly(&self) -> bool {
        self.clean
    }

    pub fn snapshot(&self) -> Arc<Data> {
        self.data
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Change a copy, validate, write, swap in. Nothing changes on error.
    pub fn update<T>(
        &self,
        change: impl FnOnce(&mut Data) -> Result<T, ConnectError>,
    ) -> Result<T, ConnectError> {
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        if self.locked {
            return Err(ConnectError::Io {
                path: self.path.clone(),
                source: io::Error::other("file could not be read at start, not overwritten"),
            });
        }
        let mut next = self.snapshot().as_ref().clone();
        let out = change(&mut next)?;
        next.normalise();
        next.validate().map_err(ConnectError::Invalid)?;
        if next != *self.snapshot() {
            write_atomic(&self.path, &next)?;
            *self.data.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(next);
        }
        Ok(out)
    }

    /// Replace everything (HA sync, restore).
    pub fn replace(&self, data: Data) -> Result<(), ConnectError> {
        self.update(|current| {
            *current = data;
            Ok(())
        })
    }

    pub fn create_script(&self, mut script: Script) -> Result<String, ConnectError> {
        if script.id.is_empty() {
            script.id = new_id();
        }
        let id = script.id.clone();
        self.update(|data| {
            if data.script(&id).is_some() {
                return Err(ConnectError::Conflict(format!("script {id:?} exists")));
            }
            data.scripts.push(script);
            Ok(id.clone())
        })
    }

    pub fn update_script(
        &self,
        id: &str,
        f: impl FnOnce(&mut Script),
    ) -> Result<(), ConnectError> {
        self.update(|data| {
            let script = data
                .scripts
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or(ConnectError::NotFound)?;
            f(script);
            Ok(())
        })
    }

    pub fn delete_script(&self, id: &str) -> Result<(), ConnectError> {
        self.update(|data| {
            let before = data.scripts.len();
            data.scripts.retain(|s| s.id != id);
            if data.scripts.len() == before {
                return Err(ConnectError::NotFound);
            }
            Ok(())
        })
    }

    /// Drop a deleted user's private hosts, credentials and grants.
    /// Returns the removed credential ids, so their secrets can go too.
    pub fn remove_user(&self, user: &str) -> Result<Vec<String>, ConnectError> {
        self.update(|data| {
            let before: Vec<String> = data.credentials.iter().map(|c| c.id.clone()).collect();
            data.remove_user(user);
            Ok(before
                .into_iter()
                .filter(|id| data.credential(id).is_none())
                .collect())
        })
    }
}

/// New random id, 12 hex chars.
pub fn new_id() -> String {
    let mut buf = [0u8; 6];
    getrandom::fill(&mut buf).expect("system RNG");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn write_atomic(path: &Path, data: &Data) -> Result<(), ConnectError> {
    let bytes = serde_json::to_vec_pretty(data).expect("data serialises");
    write_bytes_atomic(path, &bytes)
}

/// Temp file, fsync, rename.
pub(crate) fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), ConnectError> {
    use std::io::Write;
    fn io_err(path: &Path) -> impl FnOnce(io::Error) -> ConnectError + '_ {
        move |source| ConnectError::Io {
            path: path.to_path_buf(),
            source,
        }
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(io_err(path))?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut file = std::fs::File::create(&tmp).map_err(io_err(&tmp))?;
    file.write_all(bytes).map_err(io_err(&tmp))?;
    file.sync_all().map_err(io_err(&tmp))?;
    drop(file);
    std::fs::rename(&tmp, path).map_err(io_err(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::sample;
    use crate::model::{Folder, Grant};

    fn temp() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("justconnect.json");
        (dir, path)
    }

    #[test]
    fn missing_file_is_empty() {
        let (_dir, path) = temp();
        let store = ConnectStore::load(&path);
        assert_eq!(*store.snapshot(), Data::default());
        assert!(!path.exists());
    }

    #[test]
    fn roundtrip() {
        let (_dir, path) = temp();
        let store = ConnectStore::load(&path);
        store.replace(sample()).unwrap();
        let again = ConnectStore::load(&path);
        assert_eq!(*again.snapshot(), sample());
    }

    #[test]
    fn invalid_change_keeps_old_state() {
        let (_dir, path) = temp();
        let store = ConnectStore::load(&path);
        store.replace(sample()).unwrap();
        let err = store.update(|d| {
            d.hosts[0].port = 0;
            Ok(())
        });
        assert!(matches!(err, Err(ConnectError::Invalid(_))));
        assert_eq!(*store.snapshot(), sample());
        assert_eq!(*ConnectStore::load(&path).snapshot(), sample());
    }

    #[test]
    fn broken_file_moved_aside() {
        let (dir, path) = temp();
        std::fs::write(&path, b"{ not json").unwrap();
        let store = ConnectStore::load(&path);
        assert_eq!(*store.snapshot(), Data::default());
        let aside = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().contains("broken-"));
        assert!(aside);
    }

    #[test]
    fn grants_saved_normalised() {
        let (_dir, path) = temp();
        let store = ConnectStore::load(&path);
        store
            .update(|d| {
                d.folders.push(Folder {
                    id: new_id(),
                    name: "Netz".into(),
                    grants: vec![Grant {
                        user: "a".into(),
                        manage: true,
                        ..Default::default()
                    }],
                });
                Ok(())
            })
            .unwrap();
        let g = &store.snapshot().folders[0].grants[0];
        assert!(g.connect && g.use_credential);
    }

    #[test]
    fn remove_user_reports_credentials() {
        let (_dir, path) = temp();
        let store = ConnectStore::load(&path);
        store.replace(sample()).unwrap();
        assert_eq!(store.remove_user("sabine").unwrap(), vec!["c2".to_owned()]);
        assert!(store.snapshot().host("h2").is_none());
    }

    #[test]
    fn unreadable_file_is_never_overwritten() {
        let (_dir, path) = temp();
        // A directory in its place: read fails, not "not found".
        std::fs::create_dir(&path).unwrap();
        let store = ConnectStore::load(&path);
        assert!(!store.loaded_cleanly());
        assert!(store.replace(sample()).is_err());
        assert!(path.is_dir());
    }

    #[test]
    fn dangling_reference_is_repaired_on_load() {
        let (_dir, path) = temp();
        let mut data = sample();
        data.credentials.retain(|c| c.id != "c1");
        std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        let store = ConnectStore::load(&path);
        assert!(store.loaded_cleanly());
        assert_eq!(store.snapshot().host("h1").unwrap().credential, None);
    }

    #[test]
    fn ids_are_unique_hex() {
        let a = new_id();
        assert_eq!(a.len(), 12);
        assert!(a.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(a, new_id());
    }
}
