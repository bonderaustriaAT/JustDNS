// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! OIDC login flow: Discovery, PKCE authorization redirect, callback with
//! token exchange. Lightweight implementation using ureq (already a dependency)
//! instead of a heavy OIDC crate.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Json, Redirect, Response};
use axum_extra::extract::CookieJar;
use ring::rand::SecureRandom;
use serde::{Deserialize, Serialize};

use justdns_auth::oidc::{OidcPending, OidcProvider, OidcProviderInfo};
use justdns_auth::Role;

use crate::{AppState, AuditEntry, blocking, record, session_cookie, is_https};

/// OIDC pending states, keyed by the `state` parameter. Short-lived (10 min).
pub struct OidcStateStore {
    pending: Mutex<HashMap<String, OidcPending>>,
}

impl OidcStateStore {
    pub fn new() -> Self {
        Self {
            pending: Mutex::new(HashMap::new()),
        }
    }

    fn insert(&self, state: String, pending: OidcPending) {
        let mut map = self.pending.lock().expect("oidc state lock");
        // GC abgelaufene Eintraege
        let cutoff = Instant::now() - Duration::from_secs(600);
        map.retain(|_, v| v.created_at > cutoff);
        map.insert(state, pending);
    }

    fn take(&self, state: &str) -> Option<OidcPending> {
        self.pending.lock().expect("oidc state lock").remove(state)
    }
}

/// OIDC Discovery document (nur die Felder die wir brauchen).
#[derive(Deserialize)]
struct Discovery {
    authorization_endpoint: String,
    token_endpoint: String,
    #[serde(default)]
    userinfo_endpoint: Option<String>,
}

/// Token-Response vom Provider.
#[derive(Deserialize)]
struct TokenResponse {
    id_token: Option<String>,
    access_token: String,
    #[allow(dead_code)]
    token_type: Option<String>,
}

/// Decoded ID-Token claims (nur die Felder die wir brauchen).
#[derive(Deserialize)]
struct IdTokenClaims {
    sub: String,
    #[serde(default)]
    preferred_username: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    nonce: Option<String>,
    // Gruppen koennen in verschiedenen Claims stecken
    #[serde(default)]
    groups: Option<Vec<String>>,
    #[serde(default)]
    roles: Option<Vec<String>>,
}

// ---- Routes ----------------------------------------------------------------

/// GET /api/auth/oidc/providers — aktive Provider fuer die Login-Seite.
pub async fn oidc_providers(State(state): State<AppState>) -> Json<Vec<OidcProviderInfo>> {
    let providers = state
        .users
        .oidc_providers_enabled()
        .iter()
        .map(OidcProviderInfo::from)
        .collect();
    Json(providers)
}

/// GET /api/auth/oidc/:id/login — Redirect zum Provider.
pub async fn oidc_login(
    State(state): State<AppState>,
    Path(provider_id): Path<String>,
) -> Result<Response, (StatusCode, String)> {
    let provider = state
        .users
        .oidc_provider(&provider_id)
        .filter(|p| p.enabled)
        .ok_or((StatusCode::NOT_FOUND, "unknown provider".into()))?;

    let discovery = fetch_discovery(&provider.issuer_url).map_err(|e| {
        tracing::warn!(provider = %provider_id, "OIDC Discovery fehlgeschlagen: {e}");
        (
            StatusCode::BAD_GATEWAY,
            "OIDC-Provider nicht erreichbar".into(),
        )
    })?;

    let (verifier, challenge) = pkce_pair();
    let oidc_state = random_string(32);
    let nonce = random_string(32);

    state.oidc_states.insert(
        oidc_state.clone(),
        OidcPending {
            provider_id: provider_id.clone(),
            pkce_verifier: verifier,
            nonce: nonce.clone(),
            created_at: Instant::now(),
        },
    );

    let mut scopes = vec!["openid".to_owned()];
    scopes.extend(provider.scopes.iter().cloned());
    let scope = scopes.join(" ");

    let redirect_uri = format!("/api/auth/oidc/{provider_id}/callback");

    let url = format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&nonce={}&code_challenge={}&code_challenge_method=S256",
        discovery.authorization_endpoint,
        urlencoded(&provider.client_id),
        urlencoded(&redirect_uri),
        urlencoded(&scope),
        urlencoded(&oidc_state),
        urlencoded(&nonce),
        urlencoded(&challenge),
    );

    Ok(Redirect::temporary(&url).into_response())
}

#[derive(Deserialize)]
pub struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// GET /api/auth/oidc/:id/callback — Token-Exchange nach Provider-Redirect.
pub async fn oidc_callback(
    State(state): State<AppState>,
    Path(provider_id): Path<String>,
    Query(params): Query<CallbackParams>,
    jar: CookieJar,
    https: Option<axum::Extension<crate::web_https::ViaHttps>>,
    headers: HeaderMap,
) -> Result<(CookieJar, Response), (StatusCode, String)> {
    let secure = state.cookie_secure || is_https(&https, &headers);

    if let Some(err) = params.error {
        let desc = params.error_description.unwrap_or_default();
        tracing::warn!(provider = %provider_id, "OIDC-Fehler vom Provider: {err}: {desc}");
        return Ok((jar, Redirect::temporary("/?oidc_error=provider_denied").into_response()));
    }

    let code = params
        .code
        .ok_or((StatusCode::BAD_REQUEST, "missing code".into()))?;
    let oidc_state = params
        .state
        .ok_or((StatusCode::BAD_REQUEST, "missing state".into()))?;

    let pending = state
        .oidc_states
        .take(&oidc_state)
        .ok_or((StatusCode::BAD_REQUEST, "unknown or expired state".into()))?;

    if pending.provider_id != provider_id {
        return Err((StatusCode::BAD_REQUEST, "provider mismatch".into()));
    }
    if pending.created_at.elapsed() > Duration::from_secs(600) {
        return Err((StatusCode::BAD_REQUEST, "OIDC state expired".into()));
    }

    let provider = state
        .users
        .oidc_provider(&provider_id)
        .ok_or((StatusCode::NOT_FOUND, "provider removed".into()))?;

    // Token-Exchange im Blocking-Thread (HTTP-Call)
    let prov = provider.clone();
    let verifier = pending.pkce_verifier.clone();
    let nonce = pending.nonce.clone();
    let pid = provider_id.clone();
    let redirect_uri = format!("/api/auth/oidc/{pid}/callback");

    let (claims, groups) = blocking(move || {
        exchange_and_decode(&prov, &code, &verifier, &nonce, &redirect_uri)
    })
    .await?
    .map_err(|e| {
        tracing::warn!(provider = %provider_id, "OIDC Token-Exchange fehlgeschlagen: {e}");
        (StatusCode::BAD_GATEWAY, "token exchange failed".into())
    })?;

    let preferred = claims
        .preferred_username
        .as_deref()
        .or(claims.name.as_deref())
        .or(claims.email.as_deref());

    let username = state
        .users
        .oidc_login(&provider_id, &claims.sub, preferred, &groups)
        .map_err(|e| {
            tracing::warn!(provider = %provider_id, sub = %claims.sub, "OIDC-Login fehlgeschlagen: {e}");
            (StatusCode::FORBIDDEN, e.to_string())
        })?;

    // Portal-Konten nicht via OIDC einloggen
    if state.users.role_of(&username) == Some(Role::Portal) {
        return Err((StatusCode::FORBIDDEN, "portal accounts cannot use OIDC".into()));
    }

    let token = state.sessions.create(&username);
    record(
        &state,
        AuditEntry::success(&username, "login.oidc")
            .target(&username)
            .detail(&provider_id),
    );

    Ok((
        jar.add(session_cookie(token, secure)),
        Redirect::temporary("/").into_response(),
    ))
}

// ---- Admin OIDC-Provider-Management ----------------------------------------

/// GET /api/auth/oidc/admin/providers — alle Provider fuer die Admin-UI.
pub async fn oidc_admin_list(State(state): State<AppState>) -> Json<Vec<OidcProviderSafe>> {
    let providers = state
        .users
        .oidc_providers()
        .into_iter()
        .map(OidcProviderSafe::from)
        .collect();
    Json(providers)
}

/// PUT /api/auth/oidc/admin/providers — Provider anlegen/aktualisieren.
pub async fn oidc_admin_set(
    State(state): State<AppState>,
    Json(provider): Json<OidcProvider>,
) -> Result<StatusCode, (StatusCode, String)> {
    if provider.id.is_empty() || provider.id.len() > 64 {
        return Err((StatusCode::BAD_REQUEST, "id must be 1-64 characters".into()));
    }
    if provider.issuer_url.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "issuer_url is required".into()));
    }
    if provider.client_id.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "client_id is required".into()));
    }
    state
        .users
        .set_oidc_provider(provider)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// DELETE /api/auth/oidc/admin/providers/:id — Provider entfernen.
pub async fn oidc_admin_remove(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    state
        .users
        .remove_oidc_provider(&id)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Provider-Ansicht ohne Secrets fuer die Admin-UI.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OidcProviderSafe {
    pub id: String,
    pub display_name: String,
    pub issuer_url: String,
    pub client_id: String,
    pub has_secret: bool,
    pub scopes: Vec<String>,
    pub groups_claim: String,
    pub role_mapping: Option<justdns_auth::oidc::RoleMapping>,
    pub auto_create_users: bool,
    pub enabled: bool,
}

impl From<OidcProvider> for OidcProviderSafe {
    fn from(p: OidcProvider) -> Self {
        Self {
            id: p.id,
            display_name: p.display_name,
            issuer_url: p.issuer_url,
            client_id: p.client_id,
            has_secret: p.client_secret.is_some(),
            scopes: p.scopes,
            groups_claim: p.groups_claim,
            role_mapping: p.role_mapping,
            auto_create_users: p.auto_create_users,
            enabled: p.enabled,
        }
    }
}

// ---- OIDC-Client Hilfsfunktionen ------------------------------------------

fn read_response_body(resp: ureq::http::Response<ureq::Body>) -> Result<String, String> {
    use std::io::Read;
    let mut body = String::new();
    resp.into_body()
        .into_reader()
        .take(512 * 1024)
        .read_to_string(&mut body)
        .map_err(|e| format!("read body: {e}"))?;
    Ok(body)
}

fn fetch_discovery(issuer_url: &str) -> Result<Discovery, String> {
    let url = format!(
        "{}/.well-known/openid-configuration",
        issuer_url.trim_end_matches('/')
    );
    let body = read_response_body(
        ureq::get(&url)
            .call()
            .map_err(|e| format!("discovery request: {e}"))?,
    )?;
    serde_json::from_str(&body).map_err(|e| format!("discovery parse: {e}"))
}

fn exchange_and_decode(
    provider: &OidcProvider,
    code: &str,
    pkce_verifier: &str,
    expected_nonce: &str,
    redirect_uri: &str,
) -> Result<(IdTokenClaims, Vec<String>), String> {
    let discovery = fetch_discovery(&provider.issuer_url)?;

    let mut form: Vec<(String, String)> = vec![
        ("grant_type".into(), "authorization_code".into()),
        ("code".into(), code.into()),
        ("redirect_uri".into(), redirect_uri.into()),
        ("client_id".into(), provider.client_id.clone()),
        ("code_verifier".into(), pkce_verifier.into()),
    ];
    if let Some(ref secret) = provider.client_secret {
        form.push(("client_secret".into(), secret.clone()));
    }

    let body = read_response_body(
        ureq::post(&discovery.token_endpoint)
            .send_form(form)
            .map_err(|e| format!("token exchange: {e}"))?,
    )?;
    let token_resp: TokenResponse =
        serde_json::from_str(&body).map_err(|e| format!("token parse: {e}"))?;

    let id_token = token_resp
        .id_token
        .as_deref()
        .ok_or("no id_token in response")?;
    let claims = decode_id_token(id_token)?;

    if claims.nonce.as_deref() != Some(expected_nonce) {
        return Err("nonce mismatch".into());
    }

    let mut groups = claims.groups.clone().unwrap_or_default();
    if let Some(ref roles) = claims.roles {
        groups.extend(roles.iter().cloned());
    }

    if groups.is_empty() {
        if let Some(ref userinfo_url) = discovery.userinfo_endpoint {
            if let Ok(extra_groups) =
                fetch_userinfo_groups(userinfo_url, &token_resp.access_token, &provider.groups_claim)
            {
                groups = extra_groups;
            }
        }
    }

    Ok((claims, groups))
}

fn decode_id_token(token: &str) -> Result<IdTokenClaims, String> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return Err("invalid JWT format".into());
    }
    let payload = base64_decode_url(parts[1])?;
    serde_json::from_slice(&payload).map_err(|e| format!("JWT payload parse: {e}"))
}

fn base64_decode_url(input: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(input)
        .map_err(|e| format!("base64: {e}"))
}

fn fetch_userinfo_groups(
    url: &str,
    access_token: &str,
    groups_claim: &str,
) -> Result<Vec<String>, String> {
    let body = read_response_body(
        ureq::get(url)
            .header("Authorization", &format!("Bearer {access_token}"))
            .call()
            .map_err(|e| format!("userinfo: {e}"))?,
    )?;
    let resp: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("userinfo parse: {e}"))?;

    let groups = resp
        .get(groups_claim)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    Ok(groups)
}

// ---- PKCE S256 -------------------------------------------------------------

fn pkce_pair() -> (String, String) {
    let verifier = random_string(43);
    let challenge = sha256_base64url(verifier.as_bytes());
    (verifier, challenge)
}

fn sha256_base64url(input: &[u8]) -> String {
    use ring::digest;
    use base64::Engine;
    let hash = digest::digest(&digest::SHA256, input);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hash.as_ref())
}

fn random_string(len: usize) -> String {
    let rng = ring::rand::SystemRandom::new();
    let mut bytes = vec![0u8; len];
    rng.fill(&mut bytes).expect("OS randomness");
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&bytes)
}

fn urlencoded(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                String::from(b as char)
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}
