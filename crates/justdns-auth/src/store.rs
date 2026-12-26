// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The persisted account list.
//!
//! Users are kept in a JSON file next to the configuration, each with an Argon2
//! password hash — never a plaintext password — a [`Role`], and optional
//! second-factor ([`Mfa`]) state. Every field added after the first release has
//! a serde default, so an older `auth.json` (a lone admin with no role or MFA)
//! loads unchanged and keeps full control.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use justdns_secret::{Sealer, is_sealed};
use serde::{Deserialize, Serialize};

use crate::mfa;
use crate::oidc::OidcProvider;
use crate::password;
use crate::role::{Role, default_admin};
use crate::token::{self, ApiToken, ApiTokenInfo, MAX_TOKEN_NAME_CHARS, MAX_TOKENS_PER_USER};

/// HKDF purpose label binding the account file's subkey, so it can never be
/// opened with the subkey of another sealed file.
const PURPOSE: &str = "auth-v1";

/// Env switch that lets a plaintext `auth.json` load although a sealed one was
/// seen before (deliberate manual migration only).
const ALLOW_PLAINTEXT_ENV: &str = "JUSTDNS_ALLOW_PLAINTEXT_MIGRATION";

/// Shortest password every entry point accepts.
const MIN_PASSWORD_CHARS: usize = 8;
/// Longest password accepted anywhere. Far beyond any real passphrase, small
/// enough that hashing one stays cheap and a giant submission is refused
/// before it costs anything.
const MAX_PASSWORD_CHARS: usize = 1024;
/// Longest username accepted. Names appear in logs and the audit trail; a
/// bound keeps them sane.
const MAX_NAME_CHARS: usize = 64;

/// Per-user second-factor state. The base32 TOTP `secret` is shared with the
/// user's authenticator app; `confirmed` is false until the user proves they can
/// produce a code; `recovery` holds Argon2 hashes of one-time recovery codes
/// (never the plaintext).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mfa {
    pub secret: String,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub recovery: Vec<String>,
    /// The highest TOTP time-step already accepted for this user, so a code cannot
    /// be replayed within its validity window (RFC 6238 §5.2). `None` until the
    /// first successful verification. Travels with the record across the cluster.
    #[serde(default)]
    pub last_step: Option<u64>,
    /// A re-enrolment waiting for its first code. The active secret above stays in
    /// force until this one is confirmed. Absent in files written before it existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<PendingMfa>,
    /// The session that started the initial (unconfirmed) enrolment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_session: Option<String>,
}

/// A new TOTP secret plus recovery-code hashes, not yet confirmed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingMfa {
    pub secret: String,
    #[serde(default)]
    pub recovery: Vec<String>,
    /// The session token that started this enrolment; only that session may
    /// confirm it, so a second device cannot hijack a re-enrolment in progress.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_session: Option<String>,
}

/// How the account authenticates.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthSource {
    /// Password stored locally (the original and default method).
    #[default]
    Local,
    /// Authenticated via an external OIDC provider.
    Oidc {
        /// The `id` of the [`OidcProvider`] that issued this identity.
        provider: String,
        /// The `sub` claim from the ID token, stable across name changes.
        subject: String,
    },
}

/// Where a user's role comes from.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RoleSource {
    /// Set by a local admin, never overwritten by OIDC claims.
    #[default]
    Manual,
    /// Derived from OIDC group claims on every login.
    Mapped,
}

/// A single account. The hash is a PHC string (algorithm, parameters and salt
/// baked in); the plaintext password is never stored. OIDC accounts have no
/// password hash.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct User {
    /// The login name, compared case-sensitively.
    pub username: String,
    /// The Argon2 PHC hash of the password, `None` for OIDC-only accounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_hash: Option<String>,
    /// What this account may do. Defaults to [`Role::Admin`] for a record written
    /// before roles existed, so the original admin keeps full control.
    #[serde(default = "default_admin")]
    pub role: Role,
    /// Second-factor state, or `None` when the user has not enrolled.
    #[serde(default)]
    pub mfa: Option<Mfa>,
    /// Whether this user is individually required to use MFA. The effective
    /// requirement is this OR the server-wide setting.
    #[serde(default)]
    pub mfa_required: bool,
    /// API tokens (hashes only). Absent in files written before tokens existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tokens: Vec<ApiToken>,
    /// How this account authenticates. Absent (= Local) in older files.
    #[serde(default, skip_serializing_if = "is_local")]
    pub auth_source: AuthSource,
    /// Where the role comes from. Absent (= Manual) in older files.
    #[serde(default, skip_serializing_if = "is_manual")]
    pub role_source: RoleSource,
}

fn is_local(s: &AuthSource) -> bool {
    *s == AuthSource::Local
}
fn is_manual(s: &RoleSource) -> bool {
    *s == RoleSource::Manual
}

/// A request authenticated by an API token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenAuth {
    pub username: String,
    /// min(token role, current account role).
    pub role: Role,
    pub token_id: String,
    pub token_name: String,
}

/// A hash-free view of an account for the management UI and API — never carries
/// the password hash or the TOTP secret.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserInfo {
    pub username: String,
    pub role: Role,
    pub mfa_enabled: bool,
    pub mfa_required: bool,
    pub tokens: usize,
    pub auth_source: AuthSource,
    pub role_source: RoleSource,
}

impl UserInfo {
    fn of(user: &User) -> Self {
        Self {
            username: user.username.clone(),
            role: user.role,
            mfa_enabled: user.mfa.as_ref().is_some_and(|m| m.confirmed),
            mfa_required: user.mfa_required,
            tokens: user.tokens.len(),
            auth_source: user.auth_source.clone(),
            role_source: user.role_source,
        }
    }
}

/// What the stored file deserialises into.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Document {
    #[serde(default)]
    users: Vec<User>,
    /// OIDC identity providers. Absent in files written before OIDC support.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    oidc_providers: Vec<OidcProvider>,
}

/// Things that can go wrong while loading, saving or using the account store.
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("auth io ({path}): {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("auth parse ({path}): {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    /// The account file is sealed but could not be decrypted — a missing or wrong
    /// secret key, or a tampered file. Reported (never treated as "no users") so a
    /// key mishap fails closed instead of silently emptying the account list.
    #[error(
        "auth decrypt ({path}): the secret key is missing or does not match this file \
         (check JUSTDNS_SECRET_KEY_PATH / the key volume)"
    )]
    Decrypt { path: PathBuf },
    /// The account file is plaintext although it was stored sealed before: a
    /// swapped-in file is refused unless the migration switch is set.
    #[error(
        "auth plaintext ({path}): this account file was encrypted before, refusing a \
         plaintext one (set JUSTDNS_ALLOW_PLAINTEXT_MIGRATION=true to migrate on purpose)"
    )]
    PlaintextRefused { path: PathBuf },
    /// Setup was attempted when an administrator already exists.
    #[error("an administrator already exists")]
    AlreadyConfigured,
    /// A username or password failed a basic validity check.
    #[error("{0}")]
    Invalid(String),
    /// A username is already taken.
    #[error("the username \"{0}\" is already taken")]
    Duplicate(String),
    /// No account with the given username exists.
    #[error("no account named \"{0}\"")]
    Unknown(String),
    /// The action would leave the box with no administrator.
    #[error("at least one administrator must remain")]
    LastAdmin,
    /// Hashing the password failed.
    #[error("cannot hash password: {0}")]
    Hash(String),
}

struct Inner {
    path: PathBuf,
    sealer: Sealer,
    users: RwLock<Vec<User>>,
    oidc_providers: RwLock<Vec<OidcProvider>>,
    /// Whether the "was sealed" markers are known to exist.
    marked: AtomicBool,
}

/// A cheap, cloneable handle to the persistent account list.
#[derive(Clone)]
pub struct UserStore {
    inner: Arc<Inner>,
}

impl UserStore {
    /// Load the account list from `path`. A missing file is treated as "no
    /// users yet" and is not written until the first account is created; a file
    /// that exists but cannot be parsed is reported as an error rather than
    /// silently discarded, so a damaged file never locks everyone out by
    /// looking empty.
    /// The file is encrypted at rest under `sealer`. A legacy plaintext file still
    /// loads — and is re-written encrypted at once, so an existing install upgrades
    /// on the first start of the new version with no action from anyone. A sealed
    /// file that will not decrypt is an error, not an empty list. Once a sealed
    /// file was seen (marker files), a plaintext one is refused
    /// ([`AuthError::PlaintextRefused`]) unless `JUSTDNS_ALLOW_PLAINTEXT_MIGRATION`
    /// is set.
    pub fn load(path: impl Into<PathBuf>, sealer: &Sealer) -> Result<Self, AuthError> {
        let path = path.into();
        let mut needs_migration = false;
        let mut sealed_on_disk = false;
        let users = match std::fs::read(&path) {
            Ok(bytes) => {
                let plain = decode(&path, sealer, &bytes, &mut needs_migration)?;
                sealed_on_disk = !needs_migration;
                if needs_migration
                    && marker_paths(&path, sealer).iter().any(|m| m.exists())
                    && !env_flag(ALLOW_PLAINTEXT_ENV)
                {
                    return Err(AuthError::PlaintextRefused { path });
                }
                let doc: Document =
                    serde_json::from_slice(&plain).map_err(|source| AuthError::Parse {
                        path: path.clone(),
                        source,
                    })?;
                (doc.users, doc.oidc_providers)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), Vec::new()),
            Err(source) => {
                return Err(AuthError::Io {
                    path: path.clone(),
                    source,
                });
            }
        };

        let (users, oidc_providers) = users;
        let store = Self {
            inner: Arc::new(Inner {
                path,
                sealer: sealer.clone(),
                users: RwLock::new(users),
                oidc_providers: RwLock::new(oidc_providers),
                marked: AtomicBool::new(false),
            }),
        };
        if needs_migration {
            let snapshot = store.read().clone();
            store.persist(&snapshot)?;
        } else if sealed_on_disk {
            store.mark_sealed();
        }
        Ok(store)
    }

    /// Whether at least one account exists. The login screen uses this to decide
    /// between asking for a password and offering first-run setup.
    pub fn is_configured(&self) -> bool {
        !self.read().is_empty()
    }

    /// Create the first administrator. Fails if an account already exists, so
    /// the setup endpoint cannot be used to overwrite the admin once the box is
    /// configured. On success the new list is persisted before returning.
    pub fn create_admin(&self, username: &str, password: &str) -> Result<(), AuthError> {
        let username = validate_username(username)?;
        validate_password(password)?;
        let hash = password::hash(password).map_err(AuthError::Hash)?;

        let mut users = self.write();
        if !users.is_empty() {
            return Err(AuthError::AlreadyConfigured);
        }
        users.push(User {
            username,
            password_hash: Some(hash),
            role: Role::Admin,
            mfa: None,
            mfa_required: false,
            tokens: Vec::new(),
            auth_source: AuthSource::Local,
            role_source: RoleSource::Manual,
        });
        self.persist(&users)
    }

    /// Check a login. Returns the matched username on success so the caller can
    /// start a session, or `None` for an unknown user or a wrong password. The
    /// candidate hash is copied out under the read lock and verified outside it,
    /// so a flood of logins never holds the lock while hashing and an
    /// administrator's change is never stuck behind one. The password is always
    /// verified against *some* hash to keep the timing of a wrong username and
    /// a wrong password alike.
    pub fn verify(&self, username: &str, password: &str) -> Option<String> {
        let candidate = {
            let users = self.read();
            users
                .iter()
                .find(|user| user.username == username)
                .map(|user| (user.username.clone(), user.password_hash.clone()))
        };
        match candidate {
            Some((name, Some(hash))) if password::verify(password, &hash) => Some(name),
            Some(_) => None,
            None => {
                password::verify(password, DUMMY_HASH);
                None
            }
        }
    }

    /// Whether `password` is correct for `username`, for self-service flows
    /// (changing one's own password, disabling one's own MFA).
    pub fn verify_password(&self, username: &str, password: &str) -> bool {
        self.verify(username, password).is_some()
    }

    /// The Argon2 PHC hash of `username`'s password, or `None`.
    pub fn password_hash_of(&self, username: &str) -> Option<String> {
        self.read()
            .iter()
            .find(|u| u.username == username)
            .and_then(|u| u.password_hash.clone())
    }

    // ---- Roles & user management -----------------------------------------

    /// The role of `username`, or `None` if no such account exists. Looked up
    /// live on every request, so a role change takes effect at once.
    pub fn role_of(&self, username: &str) -> Option<Role> {
        self.read()
            .iter()
            .find(|u| u.username == username)
            .map(|u| u.role)
    }

    /// Every account as a hash-free [`UserInfo`], for the management UI.
    pub fn list(&self) -> Vec<UserInfo> {
        self.read().iter().map(UserInfo::of).collect()
    }

    /// Whether an account with this username exists.
    pub fn exists(&self, username: &str) -> bool {
        self.read().iter().any(|u| u.username == username)
    }

    /// Create an account with a role and an initial password. Rejects a
    /// duplicate name or a weak password.
    pub fn add_user(
        &self,
        username: &str,
        password: &str,
        role: Role,
        mfa_required: bool,
    ) -> Result<(), AuthError> {
        let username = validate_username(username)?;
        validate_password(password)?;
        let hash = password::hash(password).map_err(AuthError::Hash)?;

        let mut users = self.write();
        if users.iter().any(|u| u.username == username) {
            return Err(AuthError::Duplicate(username));
        }
        users.push(User {
            username,
            password_hash: Some(hash),
            role,
            mfa: None,
            mfa_required,
            tokens: Vec::new(),
            auth_source: AuthSource::Local,
            role_source: RoleSource::Manual,
        });
        self.persist(&users)
    }

    /// Change a user's role. Refuses to demote the last administrator, so the
    /// box can never be left with nobody who can manage it.
    pub fn set_role(&self, username: &str, role: Role) -> Result<(), AuthError> {
        let mut users = self.write();
        let admin_count = users.iter().filter(|u| u.role == Role::Admin).count();
        let user = find_mut(&mut users, username)?;
        if user.role == Role::Admin && role != Role::Admin && admin_count <= 1 {
            return Err(AuthError::LastAdmin);
        }
        user.role = role;
        self.persist(&users)
    }

    /// Replace a user's password (an admin reset or a self-service change — the
    /// caller is responsible for authorising it). Rejects a weak password.
    pub fn set_password(&self, username: &str, new_password: &str) -> Result<(), AuthError> {
        validate_password(new_password)?;
        let hash = password::hash(new_password).map_err(AuthError::Hash)?;
        let mut users = self.write();
        find_mut(&mut users, username)?.password_hash = Some(hash);
        self.persist(&users)
    }

    /// Set whether a user is individually required to use MFA.
    pub fn set_mfa_required(&self, username: &str, required: bool) -> Result<(), AuthError> {
        let mut users = self.write();
        find_mut(&mut users, username)?.mfa_required = required;
        self.persist(&users)
    }

    /// Delete an account. Refuses to remove the last administrator.
    pub fn remove_user(&self, username: &str) -> Result<(), AuthError> {
        let mut users = self.write();
        let Some(idx) = users.iter().position(|u| u.username == username) else {
            return Err(AuthError::Unknown(username.to_owned()));
        };
        let is_last_admin = users[idx].role == Role::Admin
            && users.iter().filter(|u| u.role == Role::Admin).count() <= 1;
        if is_last_admin {
            return Err(AuthError::LastAdmin);
        }
        users.remove(idx);
        self.persist(&users)
    }

    // ---- API tokens -------------------------------------------------------

    /// Create a token for `username`. Its role may not exceed the account's.
    /// Returns the plaintext once, plus the hash-free view.
    pub fn create_token(
        &self,
        username: &str,
        name: &str,
        role: Role,
        now_ms: u64,
    ) -> Result<(String, ApiTokenInfo), AuthError> {
        let name = name.trim();
        if name.is_empty()
            || name.chars().count() > MAX_TOKEN_NAME_CHARS
            || name.chars().any(char::is_control)
        {
            return Err(AuthError::Invalid(format!(
                "token name must be 1 to {MAX_TOKEN_NAME_CHARS} characters"
            )));
        }
        if role == Role::Portal {
            return Err(AuthError::Invalid(
                "token role must be viewer, editor or admin".into(),
            ));
        }
        let mut users = self.write();
        let user = find_mut(&mut users, username)?;
        if !user.role.at_least(role) {
            return Err(AuthError::Invalid(
                "token role exceeds the account role".into(),
            ));
        }
        if user.tokens.len() >= MAX_TOKENS_PER_USER {
            return Err(AuthError::Invalid(format!(
                "at most {MAX_TOKENS_PER_USER} tokens per account"
            )));
        }
        let (secret, record) =
            token::generate(name.to_owned(), role, now_ms).map_err(AuthError::Hash)?;
        let info = ApiTokenInfo::of(&record);
        user.tokens.push(record);
        self.persist(&users)?;
        Ok((secret, info))
    }

    /// The tokens of `username`, hash-free, oldest first.
    pub fn list_tokens(&self, username: &str) -> Vec<ApiTokenInfo> {
        self.read()
            .iter()
            .find(|u| u.username == username)
            .map(|u| u.tokens.iter().map(ApiTokenInfo::of).collect())
            .unwrap_or_default()
    }

    /// Revoke one token of `username`.
    pub fn revoke_token(&self, username: &str, id: &str) -> Result<ApiTokenInfo, AuthError> {
        let mut users = self.write();
        let user = find_mut(&mut users, username)?;
        let Some(idx) = user.tokens.iter().position(|t| t.id == id) else {
            return Err(AuthError::Unknown(format!("token {id}")));
        };
        let removed = user.tokens.remove(idx);
        self.persist(&users)?;
        Ok(ApiTokenInfo::of(&removed))
    }

    /// Revoke all tokens of `username` (password or MFA reset).
    pub fn clear_tokens(&self, username: &str) -> Result<(), AuthError> {
        let mut users = self.write();
        find_mut(&mut users, username)?.tokens.clear();
        self.persist(&users)
    }

    /// Verify a TOTP code or recovery code against the user's active MFA.
    pub fn verify_second_factor(&self, username: &str, code: &str) -> bool {
        self.verify_totp(username, code) || self.consume_recovery(username, code)
    }

    /// Resolve a bearer token. Checks every stored hash in constant time per
    /// entry; the effective role is capped by the owner's current role.
    pub fn authenticate_token(&self, secret: &str) -> Option<TokenAuth> {
        if !token::looks_like_token(secret) {
            return None;
        }
        let wanted = token::hash(secret);
        let users = self.read();
        let mut found = None;
        for user in users.iter() {
            for t in &user.tokens {
                if token::same_hash(&t.hash, &wanted) && found.is_none() {
                    found = Some(TokenAuth {
                        username: user.username.clone(),
                        role: if user.role.at_least(t.role) {
                            t.role
                        } else {
                            user.role
                        },
                        token_id: t.id.clone(),
                        token_name: t.name.clone(),
                    });
                }
            }
        }
        found
    }

    // ---- HA sync ----------------------------------------------------------

    /// A full copy of every account, for the HA sync snapshot. Carries the
    /// complete records — password hashes and TOTP secrets included — so a peer
    /// can adopt them unchanged; only ever sent over the key-authenticated peer
    /// channel.
    pub fn snapshot(&self) -> Vec<User> {
        self.read().clone()
    }

    /// Replace the whole account list with a merged set from an HA peer. This is a
    /// lockout guard, not an authorisation boundary: whoever can push a snapshot
    /// already holds the sync key, which Stage B trusts with the entire account
    /// database (hashes and TOTP secrets) — see the HA guide. The only thing
    /// refused here is a set with **no** administrator (returns
    /// [`AuthError::LastAdmin`] and keeps the current list), so a bad or hostile
    /// merge can never leave the node with nobody able to log in and manage it.
    /// Structurally invalid records (an empty username or password hash) and
    /// duplicate usernames (the first kept) are dropped first. On success the new
    /// list is persisted.
    pub fn replace(&self, incoming: Vec<User>) -> Result<(), AuthError> {
        let mut seen = std::collections::HashSet::new();
        let cleaned: Vec<User> = incoming
            .into_iter()
            .filter(|u| {
                !u.username.trim().is_empty()
                    && (u.auth_source != AuthSource::Local
                        || u.password_hash.as_ref().is_some_and(|h| !h.trim().is_empty()))
            })
            .filter(|u| seen.insert(u.username.clone()))
            .collect();
        if !cleaned.iter().any(|u| u.role == Role::Admin) {
            return Err(AuthError::LastAdmin);
        }
        let mut users = self.write();
        *users = cleaned;
        self.persist(&users)
    }

    // ---- OIDC providers -----------------------------------------------------

    /// All configured OIDC providers (for the UI and login page).
    pub fn oidc_providers(&self) -> Vec<OidcProvider> {
        self.read_providers().clone()
    }

    /// Enabled OIDC providers only (for the login page).
    pub fn oidc_providers_enabled(&self) -> Vec<OidcProvider> {
        self.read_providers()
            .iter()
            .filter(|p| p.enabled)
            .cloned()
            .collect()
    }

    /// Look up a single OIDC provider by id.
    pub fn oidc_provider(&self, id: &str) -> Option<OidcProvider> {
        self.read_providers().iter().find(|p| p.id == id).cloned()
    }

    /// Add or update an OIDC provider. The id must be unique for a new one.
    /// On update a missing `client_secret` keeps the stored one, an empty one
    /// removes it.
    pub fn set_oidc_provider(&self, mut provider: OidcProvider) -> Result<(), AuthError> {
        {
            let mut providers = self.write_providers();
            let existing = providers.iter_mut().find(|p| p.id == provider.id);
            if provider.client_secret.is_none() {
                provider.client_secret = existing.as_ref().and_then(|p| p.client_secret.clone());
            }
            provider.client_secret = provider.client_secret.filter(|s| !s.is_empty());
            if let Some(existing) = existing {
                *existing = provider;
            } else {
                providers.push(provider);
            }
        }
        let users = self.read().clone();
        self.persist(&users)
    }

    /// Remove an OIDC provider. OIDC users linked to it keep their accounts
    /// but can no longer log in via OIDC (password reset needed).
    pub fn remove_oidc_provider(&self, id: &str) -> Result<(), AuthError> {
        {
            let mut providers = self.write_providers();
            providers.retain(|p| p.id != id);
        }
        let users = self.read().clone();
        self.persist(&users)
    }

    /// Find or create a user for an OIDC login. Returns the username for session
    /// creation. If `auto_create` is true and no matching user exists, a new one
    /// is created with the given role.
    pub fn oidc_login(
        &self,
        provider_id: &str,
        subject: &str,
        preferred_username: Option<&str>,
        groups: &[String],
    ) -> Result<String, AuthError> {
        let provider = self
            .oidc_provider(provider_id)
            .ok_or_else(|| AuthError::Invalid(format!("unknown OIDC provider: {provider_id}")))?;

        let mapped_role = provider.role_mapping.as_ref().map(|m| m.resolve(groups));

        // Suche existierenden User mit diesem Provider+Subject
        {
            let users = self.read();
            if let Some(user) = users.iter().find(|u| {
                matches!(&u.auth_source, AuthSource::Oidc { provider, subject: s }
                    if provider == provider_id && s == subject)
            }) {
                let username = user.username.clone();
                let rs = user.role_source;
                drop(users);

                if let (RoleSource::Mapped, Some(role)) = (rs, mapped_role) {
                    let mut users = self.write();
                    if let Some(u) = users.iter_mut().find(|u| u.username == username) {
                        u.role = role;
                    }
                    let _ = self.persist(&users);
                }
                return Ok(username);
            }
        }

        if !provider.auto_create_users {
            return Err(AuthError::Invalid(
                "automatic account creation is disabled for this provider".into(),
            ));
        }

        // Neuen OIDC-User anlegen
        let base_name = preferred_username
            .filter(|n| !n.is_empty())
            .unwrap_or(subject);
        let username = {
            let users = self.read();
            let mut candidate = base_name.to_owned();
            let mut counter = 1u32;
            while users.iter().any(|u| u.username == candidate) {
                counter += 1;
                candidate = format!("{base_name}_{counter}");
            }
            candidate
        };

        let role = mapped_role.unwrap_or(
            provider
                .role_mapping
                .as_ref()
                .map(|m| m.default_role)
                .unwrap_or(Role::Viewer),
        );
        let role_source = if provider.role_mapping.is_some() {
            RoleSource::Mapped
        } else {
            RoleSource::Manual
        };

        let mut users = self.write();
        users.push(User {
            username: username.clone(),
            password_hash: None,
            role,
            mfa: None,
            mfa_required: false,
            tokens: Vec::new(),
            auth_source: AuthSource::Oidc {
                provider: provider_id.to_owned(),
                subject: subject.to_owned(),
            },
            role_source,
        });
        self.persist(&users)?;
        Ok(username)
    }

    /// OIDC provider snapshot for HA sync.
    pub fn oidc_snapshot(&self) -> Vec<OidcProvider> {
        self.read_providers().clone()
    }

    /// Replace OIDC providers from HA sync.
    pub fn replace_oidc_providers(&self, providers: Vec<OidcProvider>) -> Result<(), AuthError> {
        {
            let mut current = self.write_providers();
            *current = providers;
        }
        let users = self.read().clone();
        self.persist(&users)
    }

    // ---- MFA --------------------------------------------------------------

    /// Store a freshly generated (still unconfirmed) secret and the hashes of its
    /// recovery codes. Without active MFA it replaces any enrolment in progress;
    /// with active MFA the confirmed secret stays and the new one is kept as
    /// pending until confirmed. Recovery codes are stored hashed only.
    pub fn begin_mfa(
        &self,
        username: &str,
        secret: &str,
        recovery_plaintext: &[String],
        session_id: Option<&str>,
    ) -> Result<(), AuthError> {
        let recovery = hash_recovery(recovery_plaintext)?;
        let bound = session_id.map(str::to_owned);
        let mut users = self.write();
        let user = find_mut(&mut users, username)?;
        match user.mfa.as_mut() {
            Some(active) if active.confirmed => {
                active.pending = Some(PendingMfa {
                    secret: secret.to_owned(),
                    recovery,
                    bound_session: bound,
                });
            }
            _ => {
                user.mfa = Some(Mfa {
                    secret: secret.to_owned(),
                    confirmed: false,
                    recovery,
                    last_step: None,
                    pending: None,
                    bound_session: bound,
                });
            }
        }
        self.persist(&users)
    }

    /// Mark a user's in-progress enrolment confirmed without a code check (tests,
    /// tooling). A pending re-enrolment replaces the active secret. User-facing
    /// flows use [`confirm_enrollment`](Self::confirm_enrollment).
    pub fn confirm_mfa(&self, username: &str) -> Result<(), AuthError> {
        let mut users = self.write();
        let user = find_mut(&mut users, username)?;
        match user.mfa.as_mut() {
            Some(m) => {
                if let Some(p) = m.pending.take() {
                    m.secret = p.secret;
                    m.recovery = p.recovery;
                    m.last_step = None;
                }
                m.confirmed = true;
            }
            None => return Err(AuthError::Invalid("no enrolment to confirm".into())),
        }
        self.persist(&users)
    }

    /// Confirm the enrolment in progress with a code from the NEW secret: the
    /// pending re-enrolment if there is one, else the unconfirmed first secret.
    /// `Ok(false)` for a wrong or replayed code; an error when nothing waits.
    /// When `session_id` is `Some`, the bound session must match — a different
    /// session cannot hijack a re-enrolment started elsewhere.
    pub fn confirm_enrollment(
        &self,
        username: &str,
        code: &str,
        session_id: Option<&str>,
    ) -> Result<bool, AuthError> {
        let mut users = self.write();
        let user = find_mut(&mut users, username)?;
        let Some(m) = user.mfa.as_mut() else {
            return Err(AuthError::Invalid("no enrolment to confirm".into()));
        };
        if let Some(pending) = m.pending.as_ref() {
            if let (Some(sid), Some(bound)) = (session_id, &pending.bound_session) {
                if sid != bound {
                    return Err(AuthError::Invalid(
                        "enrolment must be confirmed by the session that started it".into(),
                    ));
                }
            }
            let Some(step) = mfa::verify_totp_step(&pending.secret, code) else {
                return Ok(false);
            };
            let pending = m.pending.take().expect("checked above");
            m.secret = pending.secret;
            m.recovery = pending.recovery;
            m.last_step = Some(step);
            m.confirmed = true;
        } else if !m.confirmed {
            if let (Some(sid), Some(bound)) = (session_id, &m.bound_session) {
                if sid != bound {
                    return Err(AuthError::Invalid(
                        "enrolment must be confirmed by the session that started it".into(),
                    ));
                }
            }
            let Some(step) = mfa::verify_totp_step(&m.secret, code) else {
                return Ok(false);
            };
            if m.last_step.is_some_and(|last| step <= last) {
                return Ok(false);
            }
            m.last_step = Some(step);
            m.confirmed = true;
        } else {
            return Err(AuthError::Invalid("no enrolment to confirm".into()));
        }
        m.bound_session = None;
        self.persist(&users)?;
        Ok(true)
    }

    /// Remove a user's MFA entirely (an admin reset after a lost device, or a
    /// self-service disable). If MFA is still required for them they must
    /// re-enrol before regaining access.
    pub fn clear_mfa(&self, username: &str) -> Result<(), AuthError> {
        let mut users = self.write();
        find_mut(&mut users, username)?.mfa = None;
        self.persist(&users)
    }

    /// Replace a user's recovery codes (regenerate). Only valid once MFA exists.
    pub fn replace_recovery(
        &self,
        username: &str,
        recovery_plaintext: &[String],
    ) -> Result<(), AuthError> {
        let recovery = hash_recovery(recovery_plaintext)?;
        let mut users = self.write();
        let user = find_mut(&mut users, username)?;
        match user.mfa.as_mut() {
            Some(m) => m.recovery = recovery,
            None => return Err(AuthError::Invalid("MFA is not set up".into())),
        }
        self.persist(&users)
    }

    /// Whether MFA is enrolled and confirmed for `username`.
    pub fn mfa_enabled(&self, username: &str) -> bool {
        self.read()
            .iter()
            .find(|u| u.username == username)
            .and_then(|u| u.mfa.as_ref())
            .is_some_and(|m| m.confirmed)
    }

    /// The user's individual MFA-required flag (the server-wide setting is
    /// combined with this by the caller).
    pub fn mfa_required_flag(&self, username: &str) -> bool {
        self.read()
            .iter()
            .find(|u| u.username == username)
            .is_some_and(|u| u.mfa_required)
    }

    /// Verify a TOTP `code` against the user's active (confirmed) secret. An
    /// unconfirmed or pending secret never authenticates; enrolment goes through
    /// [`confirm_enrollment`](Self::confirm_enrollment).
    pub fn verify_totp(&self, username: &str, code: &str) -> bool {
        let mut users = self.write();
        let Some(mfa) = users
            .iter_mut()
            .find(|u| u.username == username)
            .and_then(|u| u.mfa.as_mut())
            .filter(|m| m.confirmed)
        else {
            return false;
        };
        let Some(step) = mfa::verify_totp_step(&mfa.secret, code) else {
            return false;
        };
        // Reject a replay: the same (or an earlier) time-step must not pass twice.
        if mfa.last_step.is_some_and(|last| step <= last) {
            return false;
        }
        mfa.last_step = Some(step);
        // Persist the advanced step best-effort: a failed write only means the
        // replay guard falls back to in-memory until the next restart, so a valid
        // code must still be accepted.
        let _ = self.persist(&users);
        true
    }

    /// Check a recovery `code` against the active MFA; on a match remove it
    /// (single use) and persist. Returns whether a code was consumed. Hashes are
    /// copied and verified without the lock; the match is removed under it only
    /// if still present, so a racing use cannot spend it twice.
    pub fn consume_recovery(&self, username: &str, code: &str) -> bool {
        let candidate = mfa::normalise_recovery(code);
        if candidate.is_empty() {
            return false;
        }
        let hashes = {
            let users = self.read();
            match users
                .iter()
                .find(|u| u.username == username)
                .and_then(|u| u.mfa.as_ref())
                .filter(|m| m.confirmed)
            {
                Some(m) => m.recovery.clone(),
                None => return false,
            }
        };
        let Some(matched) = hashes
            .into_iter()
            .find(|hash| password::verify(&candidate, hash))
        else {
            return false;
        };
        let mut users = self.write();
        let Some(m) = users
            .iter_mut()
            .find(|u| u.username == username)
            .and_then(|u| u.mfa.as_mut())
        else {
            return false;
        };
        let Some(pos) = m.recovery.iter().position(|hash| *hash == matched) else {
            return false;
        };
        m.recovery.remove(pos);
        // Persist the consumption; a failed write leaves the code usable, which
        // is safer than losing it.
        let _ = self.persist(&users);
        true
    }

    // ---- internals --------------------------------------------------------

    fn read(&self) -> std::sync::RwLockReadGuard<'_, Vec<User>> {
        self.inner.users.read().expect("user lock poisoned")
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, Vec<User>> {
        self.inner.users.write().expect("user lock poisoned")
    }

    fn read_providers(&self) -> std::sync::RwLockReadGuard<'_, Vec<OidcProvider>> {
        self.inner
            .oidc_providers
            .read()
            .expect("oidc lock poisoned")
    }

    fn write_providers(&self) -> std::sync::RwLockWriteGuard<'_, Vec<OidcProvider>> {
        self.inner
            .oidc_providers
            .write()
            .expect("oidc lock poisoned")
    }

    fn persist(&self, users: &[User]) -> Result<(), AuthError> {
        let providers = self.read_providers().clone();
        let doc = Document {
            users: users.to_vec(),
            oidc_providers: providers,
        };
        let json = serde_json::to_vec_pretty(&doc).map_err(|source| AuthError::Parse {
            path: self.inner.path.clone(),
            source,
        })?;
        let sealed = self.inner.sealer.seal(PURPOSE, &json);
        write_atomic(&self.inner.path, &sealed)?;
        self.mark_sealed();
        Ok(())
    }

    /// Best-effort: write the "was sealed" markers (key dir and next to the file).
    fn mark_sealed(&self) {
        if self.inner.marked.load(Ordering::Relaxed) {
            return;
        }
        let mut all = true;
        for marker in marker_paths(&self.inner.path, &self.inner.sealer) {
            if !marker.exists() && std::fs::write(&marker, b"sealed\n").is_err() {
                all = false;
            }
        }
        if all {
            self.inner.marked.store(true, Ordering::Relaxed);
        }
    }
}

/// Where the "was sealed" markers live: next to the account file and in the key
/// directory (its own volume, so swapping the data volume does not drop it).
fn marker_paths(path: &Path, sealer: &Sealer) -> Vec<PathBuf> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".sealed");
    let mut out = vec![path.with_file_name(name)];
    out.extend(sealer.marker_path(PURPOSE));
    out
}

/// Env switch: set and not `0`/`false`/empty.
fn env_flag(name: &str) -> bool {
    std::env::var(name)
        .map(|v| !matches!(v.trim(), "" | "0" | "false"))
        .unwrap_or(false)
}

/// Turn the raw file bytes into plaintext JSON. A sealed file is decrypted; a
/// legacy plaintext file is returned as-is and flagged for migration.
fn decode(
    path: &Path,
    sealer: &Sealer,
    bytes: &[u8],
    needs_migration: &mut bool,
) -> Result<Vec<u8>, AuthError> {
    if is_sealed(bytes) {
        sealer
            .open(PURPOSE, bytes)
            .ok_or_else(|| AuthError::Decrypt {
                path: path.to_path_buf(),
            })
    } else {
        *needs_migration = true;
        Ok(bytes.to_vec())
    }
}

/// Find a user by name for mutation, or report [`AuthError::Unknown`].
fn find_mut<'a>(users: &'a mut [User], username: &str) -> Result<&'a mut User, AuthError> {
    users
        .iter_mut()
        .find(|u| u.username == username)
        .ok_or_else(|| AuthError::Unknown(username.to_owned()))
}

/// Trim and validate a username; names are compared case-sensitively.
fn validate_username(username: &str) -> Result<String, AuthError> {
    let username = username.trim();
    if username.is_empty() {
        return Err(AuthError::Invalid("username must not be empty".into()));
    }
    if username.len() > MAX_NAME_CHARS {
        return Err(AuthError::Invalid(format!(
            "a username is at most {MAX_NAME_CHARS} characters"
        )));
    }
    Ok(username.to_owned())
}

/// Enforce the password bounds shared by every entry point: at least
/// [`MIN_PASSWORD_CHARS`], at most [`MAX_PASSWORD_CHARS`] — a bound costs a
/// legitimate user nothing and keeps an oversized submission from being hashed
/// wholesale.
fn validate_password(password: &str) -> Result<(), AuthError> {
    if password.len() < MIN_PASSWORD_CHARS {
        return Err(AuthError::Invalid(
            "password must be at least 8 characters".into(),
        ));
    }
    if password.len() > MAX_PASSWORD_CHARS {
        return Err(AuthError::Invalid(format!(
            "a password is at most {MAX_PASSWORD_CHARS} characters"
        )));
    }
    Ok(())
}

/// Hash a batch of recovery codes (normalised) for storage.
fn hash_recovery(codes: &[String]) -> Result<Vec<String>, AuthError> {
    codes
        .iter()
        .map(|code| password::hash(&mfa::normalise_recovery(code)).map_err(AuthError::Hash))
        .collect()
}

/// A valid Argon2 PHC hash (of a random value) used only to equalise the timing
/// of a login for a user that does not exist.
const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$cnxHBvex1fxUfB7TBjNOAw$SNdG2C5F+eV/ccnN/9oCtBZiK+YMaMuFUFeUBIucL1E";

/// Write `bytes` (the sealed account file) to `path` atomically: write a sibling
/// temp file, flush it to disk, then rename over the target — so a crash
/// mid-write leaves either the old or the new file, never a half-written one
/// that could lock everyone out.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), AuthError> {
    let io_err = |source| AuthError::Io {
        path: path.to_path_buf(),
        source,
    };

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(io_err)?;
        }
    }

    let tmp = path.with_extension("json.tmp");
    write_and_sync(&tmp, bytes).map_err(|source| AuthError::Io {
        path: tmp.clone(),
        source,
    })?;
    std::fs::rename(&tmp, path).map_err(io_err)?;
    Ok(())
}

/// Write `bytes` to `path` and flush to disk, leaving the rename to the caller.
fn write_and_sync(path: &Path, bytes: &[u8]) -> Result<(), io::Error> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.json");
        (dir, path)
    }

    fn store() -> (tempfile::TempDir, UserStore) {
        let (dir, path) = temp_path();
        let store = UserStore::load(&path, &Sealer::ephemeral()).unwrap();
        (dir, store)
    }

    #[test]
    fn oidc_update_keeps_secret_unless_replaced_or_cleared() {
        let (_dir, store) = store();
        let provider = |secret: Option<&str>, name: &str| OidcProvider {
            id: "keycloak".into(),
            display_name: name.into(),
            issuer_url: "https://kc.example.com/realms/test".into(),
            client_id: "justdns".into(),
            client_secret: secret.map(str::to_owned),
            scopes: vec![],
            groups_claim: "groups".into(),
            role_mapping: None,
            auto_create_users: true,
            enabled: true,
        };
        let secret = || store.oidc_provider("keycloak").unwrap().client_secret;

        store.set_oidc_provider(provider(Some("alt"), "A")).unwrap();
        store.set_oidc_provider(provider(None, "B")).unwrap();
        assert_eq!(secret().as_deref(), Some("alt"));
        assert_eq!(store.oidc_provider("keycloak").unwrap().display_name, "B");

        store.set_oidc_provider(provider(Some("neu"), "B")).unwrap();
        assert_eq!(secret().as_deref(), Some("neu"));

        store.set_oidc_provider(provider(Some(""), "B")).unwrap();
        assert_eq!(secret(), None);
        assert_eq!(store.oidc_providers().len(), 1);
    }

    #[test]
    fn starts_unconfigured_without_a_file() {
        let (_dir, path) = temp_path();
        let store = UserStore::load(&path, &Sealer::ephemeral()).unwrap();
        assert!(!store.is_configured());
        assert!(!path.exists(), "no file is written until an account exists");
    }

    #[test]
    fn create_admin_persists_encrypted_and_logs_in() {
        let (_dir, path) = temp_path();
        let sealer = Sealer::ephemeral();
        let store = UserStore::load(&path, &sealer).unwrap();
        store.create_admin("admin", "hunter2hunter2").unwrap();
        assert!(store.is_configured());
        assert_eq!(store.role_of("admin"), Some(Role::Admin));

        // The file at rest is sealed: no username, no hash, no password in clear.
        let written = std::fs::read(&path).unwrap();
        assert!(is_sealed(&written), "the account file is encrypted at rest");
        let text = String::from_utf8_lossy(&written);
        assert!(!text.contains("admin"));
        assert!(!text.contains("hunter2hunter2"));
        assert!(!text.contains("$argon2"));

        // Reopening with the same key decrypts and logs in.
        let reopened = UserStore::load(&path, &sealer).unwrap();
        assert_eq!(
            reopened.verify("admin", "hunter2hunter2").as_deref(),
            Some("admin")
        );
        assert_eq!(reopened.verify("admin", "wrong"), None);

        // A wrong key fails closed rather than seeing an empty account list.
        assert!(matches!(
            UserStore::load(&path, &Sealer::ephemeral()),
            Err(AuthError::Decrypt { .. })
        ));
    }

    #[test]
    fn old_plaintext_file_loads_and_is_migrated_to_encrypted() {
        // A pre-encryption auth.json: a user object with only name + hash.
        let (_dir, path) = temp_path();
        let sealer = Sealer::ephemeral();
        let hash = password::hash("hunter2hunter2").unwrap();
        let legacy = format!(r#"{{"users":[{{"username":"root","password_hash":{hash:?}}}]}}"#);
        std::fs::write(&path, legacy).unwrap();

        let store = UserStore::load(&path, &sealer).unwrap();
        assert_eq!(store.role_of("root"), Some(Role::Admin));
        assert!(!store.mfa_enabled("root"));
        assert!(!store.mfa_required_flag("root"));

        // Loading a legacy file upgrades it in place: it is sealed afterwards and
        // reopens cleanly under the same key.
        assert!(
            is_sealed(&std::fs::read(&path).unwrap()),
            "migrated on load"
        );
        let reopened = UserStore::load(&path, &sealer).unwrap();
        assert_eq!(reopened.role_of("root"), Some(Role::Admin));
    }

    #[test]
    fn add_user_with_role_and_reject_duplicates() {
        let (_dir, store) = store();
        store.create_admin("admin", "hunter2hunter2").unwrap();
        store
            .add_user("bob", "viewerpass12", Role::Viewer, false)
            .unwrap();
        assert_eq!(store.role_of("bob"), Some(Role::Viewer));
        assert!(matches!(
            store.add_user("bob", "another1234", Role::Editor, false),
            Err(AuthError::Duplicate(_))
        ));
        assert!(matches!(
            store.add_user("eve", "short", Role::Editor, false),
            Err(AuthError::Invalid(_))
        ));
    }

    #[test]
    fn last_admin_cannot_be_demoted_or_deleted() {
        let (_dir, store) = store();
        store.create_admin("admin", "hunter2hunter2").unwrap();
        store
            .add_user("bob", "viewerpass12", Role::Viewer, false)
            .unwrap();
        assert!(matches!(
            store.set_role("admin", Role::Viewer),
            Err(AuthError::LastAdmin)
        ));
        assert!(matches!(
            store.remove_user("admin"),
            Err(AuthError::LastAdmin)
        ));
        // With a second admin, the first can be demoted.
        store.set_role("bob", Role::Admin).unwrap();
        store.set_role("admin", Role::Editor).unwrap();
        assert_eq!(store.role_of("admin"), Some(Role::Editor));
    }

    #[test]
    fn password_reset_and_self_verify() {
        let (_dir, store) = store();
        store.create_admin("admin", "hunter2hunter2").unwrap();
        assert!(store.verify_password("admin", "hunter2hunter2"));
        store.set_password("admin", "brandnewpass1").unwrap();
        assert!(!store.verify_password("admin", "hunter2hunter2"));
        assert!(store.verify_password("admin", "brandnewpass1"));
    }

    #[test]
    fn mfa_enrolment_confirm_and_recovery() {
        let (_dir, store) = store();
        store.create_admin("admin", "hunter2hunter2").unwrap();
        let secret = mfa::generate_secret();
        let codes = mfa::generate_recovery_codes();
        store.begin_mfa("admin", &secret, &codes, None).unwrap();
        assert!(!store.mfa_enabled("admin"), "unconfirmed yet");
        store.confirm_mfa("admin").unwrap();
        assert!(store.mfa_enabled("admin"));

        // A recovery code works once, then is spent.
        let one = &codes[0];
        assert!(store.consume_recovery("admin", one));
        assert!(!store.consume_recovery("admin", one));
        // A clearly wrong code never matches.
        assert!(!store.consume_recovery("admin", "ZZZZZ-ZZZZZ"));

        store.clear_mfa("admin").unwrap();
        assert!(!store.mfa_enabled("admin"));
    }

    #[test]
    fn a_totp_code_cannot_be_replayed() {
        let (_dir, store) = store();
        store.create_admin("admin", "hunter2hunter2").unwrap();
        let secret = mfa::generate_secret();
        let codes = mfa::generate_recovery_codes();
        store.begin_mfa("admin", &secret, &codes, None).unwrap();
        store.confirm_mfa("admin").unwrap();

        let code = mfa::current_code(&secret);
        assert!(store.verify_totp("admin", &code), "first use is accepted");
        assert!(
            !store.verify_totp("admin", &code),
            "the same code must not pass a second time (replay)"
        );
    }

    #[test]
    fn mfa_required_flag_roundtrips() {
        let (_dir, store) = store();
        store.create_admin("admin", "hunter2hunter2").unwrap();
        assert!(!store.mfa_required_flag("admin"));
        store.set_mfa_required("admin", true).unwrap();
        assert!(store.mfa_required_flag("admin"));
    }

    #[test]
    fn snapshot_and_replace_roundtrip_preserving_mfa() {
        let (_dir, node) = store();
        node.create_admin("admin", "hunter2hunter2").unwrap();
        let secret = mfa::generate_secret();
        let codes = mfa::generate_recovery_codes();
        node.begin_mfa("admin", &secret, &codes, None).unwrap();
        node.confirm_mfa("admin").unwrap();

        let snap = node.snapshot();
        assert_eq!(snap.len(), 1);
        assert!(snap[0].mfa.as_ref().is_some_and(|m| m.confirmed));

        // A peer's set: its own admin plus the MFA-enrolled admin above. Both
        // survive the replace, and the synced MFA record stays confirmed.
        let (_dir2, other) = store();
        other.create_admin("boss", "hunter2hunter2").unwrap();
        let mut incoming = other.snapshot();
        incoming.extend(snap.clone());
        node.replace(incoming).unwrap();
        assert!(node.exists("boss"));
        assert!(
            node.mfa_enabled("admin"),
            "a synced, confirmed MFA record survives a replace"
        );
    }

    #[test]
    fn api_tokens_create_authenticate_revoke() {
        let dir = tempfile::tempdir().unwrap();
        let sealer = Sealer::ephemeral();
        let store = UserStore::load(dir.path().join("auth.json"), &sealer).unwrap();
        store.create_admin("alice", "adminpass12").unwrap();
        store
            .add_user("bob", "viewerpass12", Role::Viewer, false)
            .unwrap();

        // Role above the account is refused.
        assert!(store.create_token("bob", "ha", Role::Admin, 1).is_err());
        assert!(store.create_token("bob", "  ", Role::Viewer, 1).is_err());

        let (secret, info) = store
            .create_token("alice", "Home Assistant", Role::Editor, 5)
            .unwrap();
        assert_eq!(info.role, Role::Editor);
        let auth = store.authenticate_token(&secret).unwrap();
        assert_eq!(auth.username, "alice");
        assert_eq!(auth.role, Role::Editor);
        assert!(store.authenticate_token("jdns_wrong").is_none());
        assert!(store.authenticate_token("not-a-token").is_none());
        assert_eq!(
            store
                .list()
                .iter()
                .find(|u| u.username == "alice")
                .unwrap()
                .tokens,
            1
        );

        // Persisted (sealed) and reloaded.
        let again = UserStore::load(dir.path().join("auth.json"), &sealer).unwrap();
        assert_eq!(again.authenticate_token(&secret).unwrap().username, "alice");
        let raw = std::fs::read(dir.path().join("auth.json")).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains(&secret));

        // Demotion caps the token at once.
        store
            .add_user("carol", "adminpass12", Role::Admin, false)
            .unwrap();
        store.set_role("alice", Role::Viewer).unwrap();
        assert_eq!(
            store.authenticate_token(&secret).unwrap().role,
            Role::Viewer
        );

        // Revoke, and a deleted account takes its tokens along.
        store.revoke_token("alice", &info.id).unwrap();
        assert!(store.authenticate_token(&secret).is_none());
        assert!(store.revoke_token("alice", &info.id).is_err());
        let (s2, _) = store.create_token("alice", "x", Role::Viewer, 6).unwrap();
        store.remove_user("alice").unwrap();
        assert!(store.authenticate_token(&s2).is_none());
    }

    #[test]
    fn old_file_without_tokens_loads() {
        let user: User =
            serde_json::from_str(r#"{"username":"a","password_hash":"x","role":"admin"}"#).unwrap();
        assert!(user.tokens.is_empty());
        let json = serde_json::to_string(&user).unwrap();
        assert!(!json.contains("tokens"));
    }

    #[test]
    fn replace_without_an_admin_is_refused() {
        let (_dir, store) = store();
        store.create_admin("admin", "hunter2hunter2").unwrap();
        let viewer = User {
            username: "bob".into(),
            password_hash: Some(password::hash("viewerpass12").unwrap()),
            role: Role::Viewer,
            mfa: None,
            mfa_required: false,
            tokens: Vec::new(),
            auth_source: AuthSource::Local,
            role_source: RoleSource::Manual,
        };
        // An incoming set with no administrator is rejected and the current
        // admin is left untouched, so a bad merge can never lock the box out.
        assert!(matches!(
            store.replace(vec![viewer]),
            Err(AuthError::LastAdmin)
        ));
        assert_eq!(store.role_of("admin"), Some(Role::Admin));
    }

    #[test]
    fn second_admin_via_setup_is_refused() {
        let (_dir, store) = store();
        store.create_admin("admin", "hunter2hunter2").unwrap();
        assert!(matches!(
            store.create_admin("eve", "hunter2hunter2"),
            Err(AuthError::AlreadyConfigured)
        ));
    }

    #[test]
    fn plaintext_file_is_refused_once_sealed_was_seen() {
        let (_dir, path) = temp_path();
        let sealer = Sealer::ephemeral();
        let store = UserStore::load(&path, &sealer).unwrap();
        store.create_admin("admin", "hunter2hunter2").unwrap();
        drop(store);

        // Swap in a plaintext file with an attacker's hash.
        let hash = password::hash("attackerpass1").unwrap();
        let legacy = format!(r#"{{"users":[{{"username":"evil","password_hash":{hash:?}}}]}}"#);
        std::fs::write(&path, legacy).unwrap();
        assert!(matches!(
            UserStore::load(&path, &sealer),
            Err(AuthError::PlaintextRefused { .. })
        ));
    }

    #[test]
    fn reenrolment_keeps_the_active_secret_until_confirmed() {
        let (_dir, store) = store();
        store.create_admin("admin", "hunter2hunter2").unwrap();
        let old = mfa::generate_secret();
        let codes = mfa::generate_recovery_codes();
        store.begin_mfa("admin", &old, &codes, None).unwrap();
        assert!(
            store
                .confirm_enrollment("admin", &mfa::current_code(&old), None)
                .unwrap()
        );

        // A second begin does not replace the confirmed factor.
        let new = mfa::generate_secret();
        let new_codes = mfa::generate_recovery_codes();
        store.begin_mfa("admin", &new, &new_codes, None).unwrap();
        assert!(store.mfa_enabled("admin"));
        assert!(
            store.consume_recovery("admin", &codes[0]),
            "old codes still valid"
        );
        assert!(
            !store.consume_recovery("admin", &new_codes[0]),
            "pending codes not yet"
        );
        // A code of the old secret cannot confirm the new one.
        assert!(
            !store
                .confirm_enrollment("admin", &mfa::current_code(&old), None)
                .unwrap()
                || old == new
        );
        assert!(
            store
                .confirm_enrollment("admin", &mfa::current_code(&new), None)
                .unwrap()
        );
        assert!(store.consume_recovery("admin", &new_codes[1]));
        assert!(
            !store.consume_recovery("admin", &codes[1]),
            "old codes replaced"
        );
    }

    #[test]
    fn old_mfa_record_without_pending_loads() {
        let raw = r#"{"secret":"JBSWY3DPEHPK3PXP","confirmed":true,"recovery":[]}"#;
        let m: Mfa = serde_json::from_str(raw).unwrap();
        assert!(m.pending.is_none());
        assert!(!serde_json::to_string(&m).unwrap().contains("pending"));
    }

    #[test]
    fn unparseable_file_is_an_error() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, "not json").unwrap();
        assert!(matches!(
            UserStore::load(&path, &Sealer::ephemeral()),
            Err(AuthError::Parse { .. })
        ));
    }
}
