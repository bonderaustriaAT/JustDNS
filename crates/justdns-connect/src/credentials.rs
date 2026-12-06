// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Credentials: metadata in [`ConnectStore`], secret in [`SecretStore`].
//!
//! Write order keeps a crash harmless: secret first on create, metadata first
//! on delete. Leftover secrets go with [`prune`].

use serde::Deserialize;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::keys::{self, KeyError};
use crate::model::{Credential, CredentialKind};
use crate::secrets::{Secret, SecretStore};
use crate::store::{ConnectError, ConnectStore, new_id};

const MAX_PASSWORD: usize = 1024;

/// What the user hands in for a new or replaced secret.
#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum NewSecret {
    #[serde(rename_all = "camelCase")]
    ImportKey {
        private_key: String,
        passphrase: Option<String>,
    },
    GenerateKey,
    Password {
        password: String,
    },
}

impl std::fmt::Debug for NewSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NewSecret(..)")
    }
}

fn key_error(e: KeyError) -> ConnectError {
    ConnectError::Invalid(e.to_string())
}

/// Turn the input into the stored secret plus public metadata.
fn prepare(
    input: &NewSecret,
    comment: &str,
) -> Result<(Secret, CredentialKind, Option<String>), ConnectError> {
    match input {
        NewSecret::ImportKey {
            private_key,
            passphrase,
        } => {
            let (stored, info) =
                keys::import(private_key, passphrase.as_deref()).map_err(key_error)?;
            Ok((
                Secret::Key {
                    openssh: stored.to_string(),
                },
                CredentialKind::Key,
                Some(info.public_key),
            ))
        }
        NewSecret::GenerateKey => {
            let (stored, info) = keys::generate(comment);
            Ok((
                Secret::Key {
                    openssh: stored.to_string(),
                },
                CredentialKind::Key,
                Some(info.public_key),
            ))
        }
        NewSecret::Password { password } => {
            if password.is_empty() || password.len() > MAX_PASSWORD {
                return Err(ConnectError::Invalid(
                    "password is empty or too long".into(),
                ));
            }
            Ok((
                Secret::Password {
                    password: password.clone(),
                },
                CredentialKind::Password,
                None,
            ))
        }
    }
}

/// New credential, private when `owner` is set.
pub fn create(
    store: &ConnectStore,
    secrets: &SecretStore,
    name: &str,
    owner: Option<String>,
    input: &NewSecret,
) -> Result<Credential, ConnectError> {
    let (secret, kind, public_key) = prepare(input, &format!("justconnect-{name}"))?;
    let credential = Credential {
        id: new_id(),
        name: name.to_owned(),
        kind,
        owner,
        public_key,
    };
    // Check name etc. before touching the secrets file.
    let mut probe = store.snapshot().as_ref().clone();
    probe.credentials.push(credential.clone());
    probe.validate().map_err(ConnectError::Invalid)?;

    secrets.put(&credential.id, secret)?;
    let pushed = credential.clone();
    if let Err(e) = store.update(move |data| {
        data.credentials.push(pushed);
        Ok(())
    }) {
        let _ = secrets.remove(std::slice::from_ref(&credential.id));
        return Err(e);
    }
    Ok(credential)
}

/// Rename a credential.
pub fn rename(store: &ConnectStore, id: &str, name: &str) -> Result<Credential, ConnectError> {
    store.update(|data| {
        let cred = data
            .credentials
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or(ConnectError::NotFound)?;
        cred.name = name.to_owned();
        Ok(cred.clone())
    })
}

/// New secret for an existing credential. The kind may change.
pub fn replace(
    store: &ConnectStore,
    secrets: &SecretStore,
    id: &str,
    input: &NewSecret,
) -> Result<Credential, ConnectError> {
    let current = store
        .snapshot()
        .credential(id)
        .cloned()
        .ok_or(ConnectError::NotFound)?;
    let (secret, kind, public_key) = prepare(input, &format!("justconnect-{}", current.name))?;
    let old = secrets.get(id)?;
    secrets.put(id, secret)?;
    let res = store.update(|data| {
        let cred = data
            .credentials
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or(ConnectError::NotFound)?;
        cred.kind = kind;
        cred.public_key = public_key;
        Ok(cred.clone())
    });
    if res.is_err() {
        // Secret and metadata stay in step.
        let _ = match old {
            Some(old) => secrets.put(id, old),
            None => secrets.remove(&[id.to_owned()]),
        };
    }
    res
}

/// Delete a credential no host uses.
pub fn delete(store: &ConnectStore, secrets: &SecretStore, id: &str) -> Result<(), ConnectError> {
    store.update(|data| {
        if data.credential(id).is_none() {
            return Err(ConnectError::NotFound);
        }
        let users: Vec<&str> = data
            .hosts
            .iter()
            .filter(|h| h.credential.as_deref() == Some(id))
            .map(|h| h.name.as_str())
            .collect();
        if !users.is_empty() {
            return Err(ConnectError::Conflict(format!(
                "still used by {}",
                users.join(", ")
            )));
        }
        data.credentials.retain(|c| c.id != id);
        Ok(())
    })?;
    secrets.remove(&[id.to_owned()])
}

/// A deleted JustDNS user: private hosts, credentials, secrets, grants.
pub fn remove_user(
    store: &ConnectStore,
    secrets: &SecretStore,
    user: &str,
) -> Result<(), ConnectError> {
    let gone = store.remove_user(user)?;
    secrets.remove(&gone)
}

/// Drop secrets without metadata (crash leftovers, HA replace). Returns the count.
pub fn prune(store: &ConnectStore, secrets: &SecretStore) -> Result<usize, ConnectError> {
    let data = store.snapshot();
    secrets.retain(|id| data.credential(id).is_some())
}

/// The secret for a connect. Caller checks rights first.
pub fn secret_for(
    store: &ConnectStore,
    secrets: &SecretStore,
    id: &str,
) -> Result<Secret, ConnectError> {
    if store.snapshot().credential(id).is_none() {
        return Err(ConnectError::NotFound);
    }
    secrets
        .get(id)?
        .ok_or_else(|| ConnectError::Secrets("secret missing on this node".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Folder, Host};
    use justdns_secret::Sealer;

    struct Env {
        _dir: tempfile::TempDir,
        store: ConnectStore,
        secrets: SecretStore,
    }

    fn env() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let store = ConnectStore::load(dir.path().join("justconnect.json"));
        let secrets = SecretStore::new(
            dir.path().join("justconnect-secrets.json"),
            Sealer::ephemeral(),
        );
        Env {
            _dir: dir,
            store,
            secrets,
        }
    }

    fn password(p: &str) -> NewSecret {
        NewSecret::Password { password: p.into() }
    }

    #[test]
    fn create_generate_key() {
        let e = env();
        let c = create(
            &e.store,
            &e.secrets,
            "homelab",
            None,
            &NewSecret::GenerateKey,
        )
        .unwrap();
        assert_eq!(c.kind, CredentialKind::Key);
        let public = c.public_key.clone().unwrap();
        assert!(public.starts_with("ssh-ed25519 ") && public.ends_with("justconnect-homelab"));
        let secret = secret_for(&e.store, &e.secrets, &c.id).unwrap();
        let Secret::Key { openssh } = &secret else {
            panic!("not a key")
        };
        assert_eq!(keys::describe(openssh).unwrap().public_key, public);
        let json = std::fs::read_to_string(e.store_path()).unwrap();
        assert!(!json.contains("PRIVATE KEY"));
    }

    #[test]
    fn create_import_and_password() {
        let e = env();
        let (pem, info) = keys::generate("x");
        let input = NewSecret::ImportKey {
            private_key: pem.to_string(),
            passphrase: None,
        };
        let c = create(&e.store, &e.secrets, "imported", None, &input).unwrap();
        assert_eq!(c.public_key.as_deref(), Some(info.public_key.as_str()));
        let p = create(
            &e.store,
            &e.secrets,
            "pw",
            Some("sabine".into()),
            &password("geheim"),
        )
        .unwrap();
        assert_eq!(p.kind, CredentialKind::Password);
        assert!(p.public_key.is_none());
    }

    #[test]
    fn invalid_input_leaves_nothing() {
        let e = env();
        assert!(create(&e.store, &e.secrets, "", None, &password("x")).is_err());
        assert!(create(&e.store, &e.secrets, "ok", None, &password("")).is_err());
        let bad = NewSecret::ImportKey {
            private_key: "nope".into(),
            passphrase: None,
        };
        assert!(create(&e.store, &e.secrets, "ok", None, &bad).is_err());
        assert!(e.store.snapshot().credentials.is_empty());
        assert!(e.secrets.ids().is_empty());
    }

    #[test]
    fn replace_changes_kind() {
        let e = env();
        let c = create(&e.store, &e.secrets, "x", None, &password("alt")).unwrap();
        let r = replace(&e.store, &e.secrets, &c.id, &NewSecret::GenerateKey).unwrap();
        assert_eq!(r.kind, CredentialKind::Key);
        assert!(r.public_key.is_some());
        assert!(matches!(
            secret_for(&e.store, &e.secrets, &c.id).unwrap(),
            Secret::Key { .. }
        ));
        assert!(matches!(
            replace(&e.store, &e.secrets, "nope", &password("y")),
            Err(ConnectError::NotFound)
        ));
    }

    #[test]
    fn delete_refuses_in_use() {
        let e = env();
        let c = create(&e.store, &e.secrets, "x", None, &password("p")).unwrap();
        let cid = c.id.clone();
        e.store
            .update(|d| {
                d.folders.push(Folder {
                    id: "f".into(),
                    name: "F".into(),
                    grants: vec![],
                });
                d.hosts.push(Host {
                    id: "h".into(),
                    name: "pve1".into(),
                    address: "10.0.0.1".into(),
                    port: 22,
                    username: "root".into(),
                    folder: Some("f".into()),
                    credential: Some(cid),
                    ..Default::default()
                });
                Ok(())
            })
            .unwrap();
        assert!(matches!(
            delete(&e.store, &e.secrets, &c.id),
            Err(ConnectError::Conflict(_))
        ));
        e.store
            .update(|d| {
                d.hosts.clear();
                Ok(())
            })
            .unwrap();
        delete(&e.store, &e.secrets, &c.id).unwrap();
        assert!(e.secrets.ids().is_empty());
    }

    #[test]
    fn remove_user_and_prune() {
        let e = env();
        let mine = create(
            &e.store,
            &e.secrets,
            "mine",
            Some("sabine".into()),
            &password("p"),
        )
        .unwrap();
        let shared = create(&e.store, &e.secrets, "shared", None, &password("q")).unwrap();
        remove_user(&e.store, &e.secrets, "sabine").unwrap();
        assert_eq!(e.secrets.ids(), vec![shared.id.clone()]);
        assert!(e.store.snapshot().credential(&mine.id).is_none());

        e.secrets
            .put(
                "orphan",
                Secret::Password {
                    password: "o".into(),
                },
            )
            .unwrap();
        assert_eq!(prune(&e.store, &e.secrets).unwrap(), 1);
        assert_eq!(e.secrets.ids(), vec![shared.id]);
    }

    #[test]
    fn rename_keeps_secret() {
        let e = env();
        let c = create(&e.store, &e.secrets, "alt", None, &password("p")).unwrap();
        assert_eq!(rename(&e.store, &c.id, "neu").unwrap().name, "neu");
        assert!(secret_for(&e.store, &e.secrets, &c.id).is_ok());
    }

    #[test]
    fn input_debug_hides_content() {
        assert!(!format!("{:?}", password("geheim")).contains("geheim"));
    }

    impl Env {
        fn store_path(&self) -> std::path::PathBuf {
            self._dir.path().join("justconnect.json")
        }
    }
}
