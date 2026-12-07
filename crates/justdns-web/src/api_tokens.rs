// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! API tokens: self-service endpoints, admin revoke, and the in-memory
//! "last used" map (not replicated, gone after a restart).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use justdns_audit::AuditEntry;
use justdns_auth::{ApiTokenInfo, Role};
use serde::{Deserialize, Serialize};

use super::{AppState, Identity, ReauthNeeds, auth_error, now_ms, reauthenticate, record};

/// Last use per token id, in memory only.
#[derive(Clone, Default)]
pub(crate) struct TokenSeen(Arc<Mutex<HashMap<String, u64>>>);

impl TokenSeen {
    pub(crate) fn touch(&self, id: &str) {
        let mut map = self.0.lock().expect("token map poisoned");
        if map.len() > 10_000 && !map.contains_key(id) {
            map.clear();
        }
        map.insert(id.to_owned(), now_ms());
    }

    fn get(&self, id: &str) -> Option<u64> {
        self.0.lock().expect("token map poisoned").get(id).copied()
    }

    fn forget(&self, id: &str) {
        self.0.lock().expect("token map poisoned").remove(id);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TokenView {
    #[serde(flatten)]
    info: ApiTokenInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_used_ms: Option<u64>,
}

fn views(state: &AppState, list: Vec<ApiTokenInfo>) -> Vec<TokenView> {
    list.into_iter()
        .map(|info| TokenView {
            last_used_ms: state.token_seen.get(&info.id),
            info,
        })
        .collect()
}

#[derive(Deserialize)]
pub(crate) struct NewToken {
    name: String,
    role: Role,
    /// Re-check: a stolen session alone must not mint a lasting token.
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    code: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreatedToken {
    /// Shown once; only the hash is stored.
    token: String,
    #[serde(flatten)]
    info: ApiTokenInfo,
}

/// `GET /api/account/tokens`: the caller's own tokens.
pub(crate) async fn list_own(
    State(state): State<AppState>,
    identity: Identity,
) -> Json<Vec<TokenView>> {
    Json(views(&state, state.users.list_tokens(&identity.username)))
}

/// `POST /api/account/tokens`: create a token for the caller.
pub(crate) async fn create_own(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<NewToken>,
) -> Result<(StatusCode, Json<CreatedToken>), (StatusCode, String)> {
    if let Err(refused) = reauthenticate(
        &state,
        &identity.username,
        body.password,
        body.code,
        ReauthNeeds::PasswordAndCode,
    )
    .await
    {
        record(
            &state,
            AuditEntry::failure(&identity.username, "token.create").detail(format!(
                "HTTP {}: {}",
                refused.0.as_u16(),
                refused.1
            )),
        );
        return Err(refused);
    }
    let result = state
        .users
        .create_token(&identity.username, &body.name, body.role, now_ms());
    match result {
        Ok((token, info)) => {
            record(
                &state,
                AuditEntry::success(&identity.username, "token.create")
                    .target(&info.name)
                    .detail(role_name(info.role)),
            );
            Ok((StatusCode::CREATED, Json(CreatedToken { token, info })))
        }
        Err(error) => {
            let (status, message) = auth_error(error);
            record(
                &state,
                AuditEntry::failure(&identity.username, "token.create")
                    .detail(format!("HTTP {}: {message}", status.as_u16())),
            );
            Err((status, message))
        }
    }
}

/// `DELETE /api/account/tokens/{id}`: revoke one of the caller's tokens.
pub(crate) async fn revoke_own(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    revoke(&state, &identity, &identity.username, &id)
}

/// `GET /api/users/{username}/tokens` (admin): tokens of an account.
pub(crate) async fn list_for_user(
    State(state): State<AppState>,
    Path(username): Path<String>,
) -> Result<Json<Vec<TokenView>>, (StatusCode, String)> {
    if !state.users.exists(&username) {
        return Err((
            StatusCode::NOT_FOUND,
            format!("no account named \"{username}\""),
        ));
    }
    Ok(Json(views(&state, state.users.list_tokens(&username))))
}

/// `DELETE /api/users/{username}/tokens/{id}` (admin).
pub(crate) async fn revoke_for_user(
    State(state): State<AppState>,
    identity: Identity,
    Path((username, id)): Path<(String, String)>,
) -> Result<StatusCode, (StatusCode, String)> {
    revoke(&state, &identity, &username, &id)
}

fn revoke(
    state: &AppState,
    identity: &Identity,
    owner: &str,
    id: &str,
) -> Result<StatusCode, (StatusCode, String)> {
    let info = state.users.revoke_token(owner, id).map_err(auth_error)?;
    state.token_seen.forget(id);
    let target = if owner == identity.username {
        info.name
    } else {
        format!("{owner}: {}", info.name)
    };
    record(
        state,
        AuditEntry::success(&identity.username, "token.revoke").target(target),
    );
    Ok(StatusCode::NO_CONTENT)
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Admin => "admin",
        Role::Editor => "editor",
        Role::Viewer => "viewer",
        Role::Portal => "portal",
    }
}

/// Paths a token may not use: account and user management, HA changes (sync
/// key, peers carry the account store) and backups stay session-only, so a
/// leaked token cannot mint tokens, change passwords or MFA, or copy accounts.
/// Exception: starting the cluster update (admin, same as a single update).
pub(crate) fn blocked_for_token(method: &axum::http::Method, path: &str) -> bool {
    let under = |root: &str| path == root || path.starts_with(&format!("{root}/"));
    let read_own = path == "/api/account" && method == axum::http::Method::GET;
    let cluster_update = path == "/api/ha/cluster-update";
    let ha_write = under("/api/ha") && method != axum::http::Method::GET && !cluster_update;
    ((under("/api/account") || under("/api/users")) && !read_own)
        || ha_write
        || under("/api/backup")
        // SSH sessions and stored credentials: signed-in people only.
        || under("/api/connect")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Method;

    #[test]
    fn tokens_cannot_manage_accounts() {
        assert!(!blocked_for_token(&Method::GET, "/api/account"));
        assert!(blocked_for_token(&Method::GET, "/api/account/tokens"));
        assert!(blocked_for_token(&Method::POST, "/api/account/tokens"));
        assert!(blocked_for_token(&Method::PUT, "/api/account/password"));
        assert!(blocked_for_token(&Method::GET, "/api/users"));
        assert!(blocked_for_token(
            &Method::DELETE,
            "/api/users/bob/tokens/1"
        ));
        assert!(!blocked_for_token(&Method::GET, "/api/stats/day"));
        assert!(!blocked_for_token(&Method::POST, "/api/blocking/pause"));
        assert!(blocked_for_token(&Method::PUT, "/api/ha/key"));
        assert!(!blocked_for_token(&Method::GET, "/api/ha/status"));
        assert!(blocked_for_token(&Method::POST, "/api/backup"));
        assert!(!blocked_for_token(&Method::POST, "/api/ha/cluster-update"));
        assert!(!blocked_for_token(&Method::GET, "/api/ha/cluster-update"));
        assert!(blocked_for_token(&Method::POST, "/api/ha/cluster-update/x"));
        assert!(blocked_for_token(&Method::POST, "/api/ha/nodes/a/update"));
    }
}
