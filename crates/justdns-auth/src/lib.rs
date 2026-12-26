// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Authentication: the admin account and login sessions.
//!
//! Slice 3 is a single administrator. The account is stored as Argon2 password
//! hashes in a JSON file next to the configuration, created on first run when
//! nobody has set one up yet. Logins are tracked in memory as opaque session
//! tokens, so a restart simply asks everyone to sign in again — there is no
//! long-lived secret on disk beyond the password hash itself.

pub mod mfa;
pub mod oidc;
mod password;
pub mod remember;
mod role;
mod session;
mod store;
mod token;

/// Argon2id hash (PHC string) of a secret kept outside the user store.
pub fn hash_secret(secret: &str) -> Result<String, String> {
    password::hash(secret)
}

/// Whether `secret` matches a hash from [`hash_secret`].
pub fn verify_secret(secret: &str, hash: &str) -> bool {
    password::verify(secret, hash)
}

pub use role::Role;
pub use session::{DEFAULT_SESSION_TTL, SessionState, SessionStore};
pub use store::{AuthError, AuthSource, Mfa, PendingMfa, RoleSource, TokenAuth, User, UserInfo, UserStore};
pub use token::{
    ApiToken, ApiTokenInfo, MAX_TOKEN_NAME_CHARS, MAX_TOKENS_PER_USER, TOKEN_PREFIX,
    looks_like_token,
};
