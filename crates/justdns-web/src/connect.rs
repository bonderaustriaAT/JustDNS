// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! JustConnect web API: hosts, folders, credentials, SSH sessions over WebSocket.
//!
//! * Minimum role for `/api/connect` is Viewer; finer rights per host/folder.
//! * Session start: `POST /api/connect/sessions` gives a one-time ticket,
//!   `GET /api/connect/ws?ticket=` upgrades. Same user, same origin, 30 s.
//! * Tokens are refused (see `api_tokens`).

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::ws::{rejection::WebSocketUpgradeRejection, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Json, Response};
use justdns_audit::AuditEntry;
use justdns_auth::Role;
use justdns_connect::credentials::{self, NewSecret};
use justdns_connect::session::{self, Auth, ClientMsg, HostKeyPolicy, Params, ServerMsg, Target};
use justdns_connect::{
    ConnectError, ConnectStore, Credential, CredentialKind, Data, Folder, Grant, Host, Rights, Script, Secret,
    SecretStore, can_own_private, folder_rights, host_rights,
};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tracing::warn;
use zeroize::Zeroizing;

use axum_extra::extract::cookie::CookieJar;

use axum::body::Body;
use tokio_stream::StreamExt;

use super::{AppState, Identity, ReauthNeeds, reauthenticate, record};

const TICKET_TTL: Duration = Duration::from_secs(30);
const MAX_SESSIONS_PER_USER: usize = 8;
const MAX_SESSIONS: usize = 32;
const MAX_TICKETS_PER_USER: usize = 2;
const MAX_WS_MESSAGE: usize = 256 * 1024;
const MAX_INPUT_CHUNK: usize = 64 * 1024;
/// Probe budget per user and minute, so this is no port scanner.
const PROBES_PER_MINUTE: u32 = 240;
const MAX_PROBE_HOSTS: usize = 200;
const PROBE_PARALLEL: usize = 16;
const MAX_SUGGESTIONS: usize = 500;
/// Open sessions re-check user and rights this often.
const RECHECK_EVERY: Duration = Duration::from_secs(30);
/// One TOTP unlock holds this long for the sign-in session.
const UNLOCK_TTL: Duration = Duration::from_secs(12 * 60 * 60);

/// Unlock key: hash of the session cookie, never the cookie itself.
fn session_key(jar: &CookieJar) -> Option<String> {
    let cookie = jar.get(super::SESSION_COOKIE)?;
    let digest = ring::digest::digest(&ring::digest::SHA256, cookie.value().as_bytes());
    Some(digest.as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// JustConnect in a backup: data plus every key and password in clear text.
/// Only ever written into a password-sealed backup.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectBackup {
    #[serde(flatten)]
    pub data: Data,
    #[serde(default)]
    pub secrets: BTreeMap<String, Secret>,
}

struct Ticket {
    user: String,
    host: String,
    cols: u16,
    rows: u16,
    expires: Instant,
}

pub struct ConnectService {
    pub(crate) store: ConnectStore,
    pub(crate) secrets: SecretStore,
    pub(crate) run_history: Arc<justdns_connect::RunHistory>,
    tickets: Mutex<HashMap<String, Ticket>>,
    /// Open sessions per user.
    active: Mutex<HashMap<String, usize>>,
    /// Probe budget: window start and count per user.
    probes: Mutex<HashMap<String, (Instant, u32)>>,
    /// TOTP unlock per sign-in session: session hash -> (user, until).
    unlocks: Mutex<HashMap<String, (String, Instant)>>,
    recordings_dir: PathBuf,
}

impl ConnectService {
    pub fn load(path: impl Into<PathBuf>, secrets_path: impl Into<PathBuf>, runs_path: impl Into<PathBuf>, sealer: justdns_secret::Sealer) -> Arc<Self> {
    pub fn load(path: impl Into<PathBuf>, secrets_path: impl Into<PathBuf>, sealer: justdns_secret::Sealer) -> Arc<Self> {
        let path: PathBuf = path.into();
        let recordings_dir = path.parent().unwrap_or(std::path::Path::new(".")).join("connect-recordings");
        let this = Self {
            store: ConnectStore::load(path),
            secrets: SecretStore::new(secrets_path, sealer),
            run_history: Arc::new(justdns_connect::RunHistory::load(runs_path)),
            tickets: Mutex::new(HashMap::new()),
            active: Mutex::new(HashMap::new()),
            probes: Mutex::new(HashMap::new()),
            unlocks: Mutex::new(HashMap::new()),
            recordings_dir,
        };
        // After a fallback load the secrets stay, the data may come back.
        if !this.store.loaded_cleanly() {
            warn!("JustConnect: data file not loaded, secrets kept as they are");
            return Arc::new(this);
        }
        match credentials::prune(&this.store, &this.secrets) {
            Ok(0) => {}
            Ok(n) => warn!(n, "JustConnect: removed secrets without credential"),
            Err(error) => warn!(%error, "JustConnect: secrets file unreadable"),
        }
        Arc::new(this)
    }

    #[cfg(test)]
    pub(crate) fn store_for_tests(&self) -> &ConnectStore {
        &self.store
    }

    pub fn snapshot(&self) -> Arc<Data> {
        self.store.snapshot()
    }

    /// Data plus secrets, for backups. Fails when credentials exist but the
    /// secrets cannot be read.
    pub fn export(&self) -> Result<ConnectBackup, ConnectError> {
        let data = self.store.snapshot().as_ref().clone();
        let secrets = match self.secrets.all() {
            Ok(secrets) => secrets,
            Err(_) if data.credentials.is_empty() => BTreeMap::new(),
            Err(error) => return Err(error),
        };
        Ok(ConnectBackup { data, secrets })
    }

    /// Like `export`, secrets best effort: a missing secret means "keep yours".
    pub fn export_for_sync(&self) -> ConnectBackup {
        let data = self.store.snapshot().as_ref().clone();
        let secrets = self.secrets.all().unwrap_or_default();
        ConnectBackup { data, secrets }
    }

    /// Take over data and secrets (restore, HA). Dangling references are
    /// repaired first. A credential without an incoming secret keeps the local one.
    pub fn import(&self, backup: ConnectBackup) -> Result<(), ConnectError> {
        let ConnectBackup { mut data, mut secrets } = backup;
        data.repair();
        let local = self.secrets.all().unwrap_or_default();
        for cred in &data.credentials {
            if let (false, Some(secret)) = (secrets.contains_key(&cred.id), local.get(&cred.id)) {
                secrets.insert(cred.id.clone(), secret.clone());
            }
        }
        secrets.retain(|id, _| data.credential(id).is_some());
        self.store.replace(data)?;
        self.secrets.replace_all(secrets)
    }

    fn is_unlocked(&self, session: Option<&str>, user: &str) -> bool {
        let Some(session) = session else { return false };
        let mut unlocks = self.unlocks.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        unlocks.retain(|_, (_, until)| *until > now);
        unlocks.get(session).is_some_and(|(owner, _)| owner == user)
    }

    fn unlock(&self, session: &str, user: &str) {
        let mut unlocks = self.unlocks.lock().unwrap_or_else(PoisonError::into_inner);
        unlocks.insert(session.to_owned(), (user.to_owned(), Instant::now() + UNLOCK_TTL));
    }

    /// A deleted JustDNS user: private hosts, credentials, grants.
    pub fn remove_user(&self, user: &str) {
        self.unlocks.lock().unwrap_or_else(PoisonError::into_inner).retain(|_, (owner, _)| owner != user);
        if let Err(error) = credentials::remove_user(&self.store, &self.secrets, user) {
            warn!(%error, user, "JustConnect: cleanup for deleted user failed");
        }
    }

    /// New ticket within the limits, checked and taken under one lock.
    /// Unused tickets count, at most `MAX_TICKETS_PER_USER` of them.
    fn issue(&self, user: &str, host: &str, cols: u16, rows: u16) -> Option<String> {
        let mut buf = [0u8; 24];
        getrandom::fill(&mut buf).expect("system RNG");
        let id: String = buf.iter().map(|b| format!("{b:02x}")).collect();
        let active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        let mut tickets = self.tickets.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        tickets.retain(|_, t| t.expires > now);
        let my_tickets = tickets.values().filter(|t| t.user == user).count();
        let mine = active.get(user).copied().unwrap_or(0) + my_tickets;
        let all = active.values().sum::<usize>() + tickets.len();
        if my_tickets >= MAX_TICKETS_PER_USER || mine >= MAX_SESSIONS_PER_USER || all >= MAX_SESSIONS {
            return None;
        }
        tickets.insert(
            id.clone(),
            Ticket { user: user.to_owned(), host: host.to_owned(), cols, rows, expires: now + TICKET_TTL },
        );
        Some(id)
    }

    /// Take `n` probes from the user's budget.
    fn take_probes(&self, user: &str, n: u32) -> bool {
        let mut probes = self.probes.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        probes.retain(|_, (start, _)| now.duration_since(*start) < Duration::from_secs(60));
        let (_, used) = probes.entry(user.to_owned()).or_insert((now, 0));
        if *used + n > PROBES_PER_MINUTE {
            return false;
        }
        *used += n;
        true
    }

    fn redeem(&self, id: &str, user: &str) -> Option<Ticket> {
        let mut tickets = self.tickets.lock().unwrap_or_else(PoisonError::into_inner);
        let ticket = tickets.remove(id)?;
        (ticket.user == user && ticket.expires > Instant::now()).then_some(ticket)
    }
}

/// Counts an open session until dropped.
struct ActiveGuard {
    service: Arc<ConnectService>,
    user: String,
}

impl ActiveGuard {
    fn new(service: Arc<ConnectService>, user: &str) -> Self {
        *service
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(user.to_owned())
            .or_default() += 1;
        Self { service, user: user.to_owned() }
    }
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        let mut active = self.service.active.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = active.get_mut(&self.user) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                active.remove(&self.user);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": message.into() }))).into_response()
}

fn store_error(e: ConnectError) -> Response {
    match e {
        ConnectError::Invalid(m) => error(StatusCode::UNPROCESSABLE_ENTITY, m),
        ConnectError::NotFound => error(StatusCode::NOT_FOUND, "not found"),
        ConnectError::Conflict(m) => error(StatusCode::CONFLICT, m),
        ConnectError::Secrets(m) => {
            tracing::warn!("connect secrets error: {m}");
            error(StatusCode::INTERNAL_SERVER_ERROR, "secrets unavailable")
        }
        ConnectError::Io { .. } => error(StatusCode::INTERNAL_SERVER_ERROR, "could not save"),
    }
}

fn forbidden() -> Response {
    error(StatusCode::FORBIDDEN, "not allowed")
}

fn module_on(state: &AppState) -> bool {
    state.config.get().modules.just_connect.enabled
}

fn module_off() -> Response {
    error(StatusCode::CONFLICT, "the JustConnect module is switched off")
}

fn rights_for(data: &Data, host: &Host, identity: &Identity) -> Rights {
    let folder = host.folder.as_deref().and_then(|f| data.folder(f));
    host_rights(host, folder, &identity.username, identity.role)
}

fn audit(state: &AppState, identity: &Identity, action: &str, target: &str) {
    record(state, AuditEntry::success(&identity.username, action).target(target));
}

fn audit_fail(state: &AppState, identity: &Identity, action: &str, target: &str, detail: &str) {
    record(state, AuditEntry::failure(&identity.username, action).target(target).detail(detail));
}

// ---------------------------------------------------------------------------
// View
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderView {
    id: String,
    name: String,
    rights: Rights,
    /// Admins only.
    #[serde(skip_serializing_if = "Option::is_none")]
    grants: Option<Vec<Grant>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CredentialRef {
    id: String,
    name: String,
    kind: CredentialKind,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HostView {
    id: String,
    name: String,
    address: String,
    port: u16,
    username: String,
    folder: Option<String>,
    private: bool,
    credential: Option<CredentialRef>,
    host_key: Option<String>,
    agent_forwarding: bool,
    record_session: bool,
    rights: Rights,
    #[serde(skip_serializing_if = "Option::is_none")]
    grants: Option<Vec<Grant>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CredentialView {
    id: String,
    name: String,
    kind: CredentialKind,
    private: bool,
    public_key: Option<String>,
    used_by: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Me {
    is_admin: bool,
    can_own_private: bool,
    mfa: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConnectView {
    enabled: bool,
    require_totp: bool,
    /// TOTP already given for this sign-in (or not needed).
    unlocked: bool,
    me: Me,
    folders: Vec<FolderView>,
    hosts: Vec<HostView>,
    credentials: Vec<CredentialView>,
}

fn build_view(state: &AppState, identity: &Identity, session: Option<String>) -> ConnectView {
    let data = state.connect.snapshot();
    let admin = identity.role == Role::Admin;
    let settings = state.config.get();

    let hosts: Vec<HostView> = data
        .hosts
        .iter()
        .filter_map(|h| {
            let rights = rights_for(&data, h, identity);
            rights.visible().then(|| HostView {
                id: h.id.clone(),
                name: h.name.clone(),
                address: h.address.clone(),
                port: h.port,
                username: h.username.clone(),
                folder: h.folder.clone(),
                private: h.is_private(),
                credential: h.credential.as_deref().and_then(|c| data.credential(c)).map(|c| CredentialRef {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    kind: c.kind,
                }),
                host_key: h.host_key.clone(),
                agent_forwarding: h.agent_forwarding,
                record_session: h.record_session,
                rights,
                grants: if admin && !h.is_private() { h.grants.clone() } else { None },
                tags: h.tags.clone(),
            })
        })
        .collect();

    let folders: Vec<FolderView> = data
        .folders
        .iter()
        .filter_map(|f| {
            let rights = folder_rights(f, &identity.username, identity.role);
            let has_host = hosts.iter().any(|h| h.folder.as_deref() == Some(f.id.as_str()));
            (rights.visible() || has_host).then(|| FolderView {
                id: f.id.clone(),
                name: f.name.clone(),
                rights,
                grants: admin.then(|| f.grants.clone()),
            })
        })
        .collect();

    let manages_any = admin || folders.iter().any(|f| f.rights.manage);
    let credentials = data
        .credentials
        .iter()
        .filter(|c| match &c.owner {
            Some(owner) => *owner == identity.username,
            None => manages_any,
        })
        .map(|c| CredentialView {
            id: c.id.clone(),
            name: c.name.clone(),
            kind: c.kind,
            private: c.owner.is_some(),
            public_key: c.public_key.clone(),
            used_by: data.hosts.iter().filter(|h| h.credential.as_deref() == Some(c.id.as_str())).count(),
        })
        .collect();

    ConnectView {
        enabled: settings.modules.just_connect.enabled,
        require_totp: settings.modules.just_connect.require_totp,
        unlocked: !settings.modules.just_connect.require_totp
            || state.connect.is_unlocked(session.as_deref(), &identity.username),
        me: Me {
            is_admin: admin,
            can_own_private: can_own_private(identity.role),
            mfa: state.users.mfa_enabled(&identity.username),
        },
        folders,
        hosts,
        credentials,
    }
}

/// `GET /api/connect`
pub(crate) async fn get_view(State(state): State<AppState>, identity: Identity, jar: CookieJar) -> Json<ConnectView> {
    Json(build_view(&state, &identity, session_key(&jar)))
}

#[derive(Deserialize)]
pub(crate) struct UnlockBody {
    #[serde(default)]
    code: Option<String>,
}

/// `POST /api/connect/unlock`: TOTP once per sign-in session.
pub(crate) async fn unlock(
    State(state): State<AppState>,
    identity: Identity,
    jar: CookieJar,
    Json(body): Json<UnlockBody>,
) -> Response {
    let settings = state.config.get().modules.just_connect;
    if !settings.enabled {
        return module_off();
    }
    if !settings.require_totp {
        return StatusCode::NO_CONTENT.into_response();
    }
    let Some(session) = session_key(&jar) else {
        return error(StatusCode::FORBIDDEN, "needs a signed-in session");
    };
    match check_totp(&state, &identity, body.code).await {
        Ok(()) => {
            state.connect.unlock(&session, &identity.username);
            audit(&state, &identity, "connect.unlock", "JustConnect");
            StatusCode::NO_CONTENT.into_response()
        }
        Err((status, message)) => {
            audit_fail(&state, &identity, "connect.unlock", "JustConnect", &message);
            error(status, message)
        }
    }
}

async fn check_totp(state: &AppState, identity: &Identity, code: Option<String>) -> Result<(), (StatusCode, String)> {
    if !state.users.mfa_enabled(&identity.username) {
        return Err((StatusCode::FORBIDDEN, "set up two-factor sign-in first".into()));
    }
    if code.as_deref().unwrap_or("").trim().is_empty() {
        return Err((StatusCode::PRECONDITION_REQUIRED, "two-factor code required".into()));
    }
    reauthenticate(state, &identity.username, None, code, ReauthNeeds::PasswordOrCode)
        .await
        .map_err(|(status, message)| (status, message.to_string()))
}

// ---------------------------------------------------------------------------
// Folders (admins)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FolderBody {
    name: String,
    #[serde(default)]
    grants: Vec<Grant>,
}

/// `POST /api/connect/folders`
pub(crate) async fn create_folder(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<FolderBody>,
) -> Response {
    if identity.role != Role::Admin {
        return forbidden();
    }
    if !module_on(&state) {
        return module_off();
    }
    let folder = Folder { id: justdns_connect::store::new_id(), name: body.name, grants: body.grants };
    let res = state.connect.store.update(|d| {
        d.folders.push(folder.clone());
        Ok(())
    });
    match res {
        Ok(()) => {
            audit(&state, &identity, "connect.folder.create", &folder.name);
            (StatusCode::CREATED, Json(serde_json::json!({ "id": folder.id }))).into_response()
        }
        Err(e) => store_error(e),
    }
}

/// `PUT /api/connect/folders/{id}`
pub(crate) async fn update_folder(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<FolderBody>,
) -> Response {
    if identity.role != Role::Admin {
        return forbidden();
    }
    if !module_on(&state) {
        return module_off();
    }
    let res = state.connect.store.update(|d| {
        let f = d.folders.iter_mut().find(|f| f.id == id).ok_or(ConnectError::NotFound)?;
        f.name = body.name.clone();
        f.grants = body.grants.clone();
        Ok(())
    });
    match res {
        Ok(()) => {
            audit(&state, &identity, "connect.folder.update", &body.name);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => store_error(e),
    }
}

/// `DELETE /api/connect/folders/{id}` (empty folders only)
pub(crate) async fn delete_folder(State(state): State<AppState>, identity: Identity, Path(id): Path<String>) -> Response {
    if identity.role != Role::Admin {
        return forbidden();
    }
    if !module_on(&state) {
        return module_off();
    }
    let res = state.connect.store.update(|d| {
        let name = d.folder(&id).ok_or(ConnectError::NotFound)?.name.clone();
        if d.hosts.iter().any(|h| h.folder.as_deref() == Some(id.as_str())) {
            return Err(ConnectError::Conflict("folder is not empty".into()));
        }
        d.folders.retain(|f| f.id != id);
        Ok(name)
    });
    match res {
        Ok(name) => {
            audit(&state, &identity, "connect.folder.delete", &name);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => store_error(e),
    }
}

// ---------------------------------------------------------------------------
// Hosts
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HostBody {
    name: String,
    address: String,
    #[serde(default = "default_port")]
    port: u16,
    username: String,
    /// Shared host in this folder.
    #[serde(default)]
    folder: Option<String>,
    /// Private host of the caller (ignored on update).
    #[serde(default)]
    private: bool,
    #[serde(default)]
    credential: Option<String>,
    #[serde(default)]
    agent_forwarding: bool,
    #[serde(default)]
    record_session: bool,
    /// Admins only. Missing: keep; `null`: inherit the folder; list: own rights.
    #[serde(default, deserialize_with = "present")]
    grants: Option<Option<Vec<Grant>>>,
    #[serde(default)]
    tags: Vec<String>,
}

/// Tells a missing field (`None`) from an explicit `null` (`Some(None)`).
fn present<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

fn default_port() -> u16 {
    22
}

/// `POST /api/connect/hosts`
pub(crate) async fn create_host(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<HostBody>,
) -> Response {
    if !module_on(&state) {
        return module_off();
    }
    let data = state.connect.snapshot();
    let admin = identity.role == Role::Admin;
    let (folder, owner) = if body.private {
        if !can_own_private(identity.role) {
            return forbidden();
        }
        (None, Some(identity.username.clone()))
    } else {
        let Some(folder) = body.folder.as_deref().and_then(|f| data.folder(f)) else {
            return error(StatusCode::UNPROCESSABLE_ENTITY, "choose a folder");
        };
        if !folder_rights(folder, &identity.username, identity.role).manage {
            return forbidden();
        }
        (Some(folder.id.clone()), None)
    };
    // Shared credentials are attached by admins only.
    if !admin && owner.is_none() && body.credential.is_some() {
        return forbidden();
    }
    let host = Host {
        id: justdns_connect::store::new_id(),
        name: body.name,
        address: body.address.trim().to_owned(),
        port: body.port,
        username: body.username,
        folder,
        owner: owner.clone(),
        credential: body.credential,
        host_key: None,
        grants: if admin && owner.is_none() { body.grants.flatten() } else { None },
        tags: body.tags,
        agent_forwarding: body.agent_forwarding,
        record_session: body.record_session,
    };
    let res = state.connect.store.update(|d| {
        d.hosts.push(host.clone());
        Ok(())
    });
    match res {
        Ok(()) => {
            audit(&state, &identity, "connect.host.create", &host.name);
            (StatusCode::CREATED, Json(serde_json::json!({ "id": host.id }))).into_response()
        }
        Err(e) => store_error(e),
    }
}

/// `PUT /api/connect/hosts/{id}`
pub(crate) async fn update_host(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<HostBody>,
) -> Response {
    if !module_on(&state) {
        return module_off();
    }
    let data = state.connect.snapshot();
    let Some(current) = data.host(&id) else {
        return error(StatusCode::NOT_FOUND, "not found");
    };
    let rights = rights_for(&data, current, &identity);
    if !rights.manage {
        return if rights.visible() { forbidden() } else { error(StatusCode::NOT_FOUND, "not found") };
    }
    let admin = identity.role == Role::Admin;
    let mut next = current.clone();
    if !current.is_private() {
        let Some(folder) = body.folder.as_deref().and_then(|f| data.folder(f)) else {
            return error(StatusCode::UNPROCESSABLE_ENTITY, "choose a folder");
        };
        if current.folder.as_deref() != Some(folder.id.as_str())
            && !folder_rights(folder, &identity.username, identity.role).manage
        {
            return forbidden();
        }
        next.folder = Some(folder.id.clone());
        if admin {
            if let Some(grants) = body.grants {
                next.grants = grants;
            }
        }
    }
    let address = body.address.trim().to_owned();
    if address != current.address || body.port != current.port {
        next.host_key = None;
    }
    // Non-admins never point a shared credential somewhere new.
    let shared_by_other = !admin && !current.is_private();
    if shared_by_other && body.credential.is_some() && body.credential != current.credential {
        return forbidden();
    }
    let moved = address != current.address
        || body.port != current.port
        || body.username != current.username
        || next.folder != current.folder;
    next.name = body.name;
    next.address = address;
    next.port = body.port;
    next.username = body.username;
    next.credential = if shared_by_other && moved { None } else { body.credential };
    next.tags = body.tags;
    next.agent_forwarding = body.agent_forwarding;
    next.record_session = body.record_session;
    let res = state.connect.store.update(|d| {
        let slot = d.hosts.iter_mut().find(|h| h.id == id).ok_or(ConnectError::NotFound)?;
        *slot = next.clone();
        Ok(())
    });
    match res {
        Ok(()) => {
            audit(&state, &identity, "connect.host.update", &next.name);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => store_error(e),
    }
}

fn managed_host(state: &AppState, identity: &Identity, id: &str) -> Result<Host, Response> {
    let data = state.connect.snapshot();
    let host = data.host(id).ok_or_else(|| error(StatusCode::NOT_FOUND, "not found"))?;
    let rights = rights_for(&data, host, identity);
    if !rights.manage {
        return Err(if rights.visible() { forbidden() } else { error(StatusCode::NOT_FOUND, "not found") });
    }
    Ok(host.clone())
}

/// `DELETE /api/connect/hosts/{id}`
pub(crate) async fn delete_host(State(state): State<AppState>, identity: Identity, Path(id): Path<String>) -> Response {
    if !module_on(&state) {
        return module_off();
    }
    let host = match managed_host(&state, &identity, &id) {
        Ok(h) => h,
        Err(r) => return r,
    };
    match state.connect.store.update(|d| {
        d.hosts.retain(|h| h.id != id);
        Ok(())
    }) {
        Ok(()) => {
            audit(&state, &identity, "connect.host.delete", &host.name);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => store_error(e),
    }
}

/// `POST /api/connect/hosts/{id}/forget-key`
pub(crate) async fn forget_host_key(State(state): State<AppState>, identity: Identity, Path(id): Path<String>) -> Response {
    if !module_on(&state) {
        return module_off();
    }
    let host = match managed_host(&state, &identity, &id) {
        Ok(h) => h,
        Err(r) => return r,
    };
    match state.connect.store.update(|d| {
        if let Some(h) = d.hosts.iter_mut().find(|h| h.id == id) {
            h.host_key = None;
        }
        Ok(())
    }) {
        Ok(()) => {
            audit(&state, &identity, "connect.hostkey.forget", &host.name);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => store_error(e),
    }
}

// ---------------------------------------------------------------------------
// Credentials
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CredentialBody {
    name: String,
    #[serde(default)]
    private: bool,
    secret: NewSecret,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CredentialUpdate {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    secret: Option<NewSecret>,
}

fn may_edit_credential(identity: &Identity, cred: &Credential) -> bool {
    match &cred.owner {
        Some(owner) => *owner == identity.username,
        None => identity.role == Role::Admin,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CredentialCreated {
    id: String,
    public_key: Option<String>,
}

/// `POST /api/connect/credentials`
pub(crate) async fn create_credential(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<CredentialBody>,
) -> Response {
    if !module_on(&state) {
        return module_off();
    }
    let owner = if body.private {
        if !can_own_private(identity.role) {
            return forbidden();
        }
        Some(identity.username.clone())
    } else {
        if identity.role != Role::Admin {
            return forbidden();
        }
        None
    };
    let svc = &state.connect;
    match credentials::create(&svc.store, &svc.secrets, &body.name, owner, &body.secret) {
        Ok(c) => {
            audit(&state, &identity, "connect.credential.create", &c.name);
            (StatusCode::CREATED, Json(CredentialCreated { id: c.id, public_key: c.public_key })).into_response()
        }
        Err(e) => {
            audit_fail(&state, &identity, "connect.credential.create", &body.name, &e.to_string());
            store_error(e)
        }
    }
}

/// `PUT /api/connect/credentials/{id}`
pub(crate) async fn update_credential(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<CredentialUpdate>,
) -> Response {
    if !module_on(&state) {
        return module_off();
    }
    let svc = &state.connect;
    let Some(cred) = svc.snapshot().credential(&id).cloned() else {
        return error(StatusCode::NOT_FOUND, "not found");
    };
    if !may_edit_credential(&identity, &cred) {
        return forbidden();
    }
    let mut out = cred.clone();
    if let Some(secret) = &body.secret {
        match credentials::replace(&svc.store, &svc.secrets, &id, secret) {
            Ok(c) => {
                audit(&state, &identity, "connect.credential.replace", &c.name);
                out = c;
            }
            Err(e) => return store_error(e),
        }
    }
    if let Some(name) = &body.name {
        match credentials::rename(&svc.store, &id, name) {
            Ok(c) => {
                audit(&state, &identity, "connect.credential.rename", &c.name);
                out = c;
            }
            Err(e) => return store_error(e),
        }
    }
    Json(CredentialCreated { id: out.id, public_key: out.public_key }).into_response()
}

/// `DELETE /api/connect/credentials/{id}`
pub(crate) async fn delete_credential(State(state): State<AppState>, identity: Identity, Path(id): Path<String>) -> Response {
    if !module_on(&state) {
        return module_off();
    }
    let svc = &state.connect;
    let Some(cred) = svc.snapshot().credential(&id).cloned() else {
        return error(StatusCode::NOT_FOUND, "not found");
    };
    if !may_edit_credential(&identity, &cred) {
        return forbidden();
    }
    match credentials::delete(&svc.store, &svc.secrets, &id) {
        Ok(()) => {
            audit(&state, &identity, "connect.credential.delete", &cred.name);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => store_error(e),
    }
}

// ---------------------------------------------------------------------------
// Suggestions and probes
// ---------------------------------------------------------------------------

/// May add hosts somewhere: admin, own private hosts, or manage on a folder.
fn can_create(data: &Data, identity: &Identity) -> bool {
    identity.role == Role::Admin
        || can_own_private(identity.role)
        || data.folders.iter().any(|f| folder_rights(f, &identity.username, identity.role).manage)
}

#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
struct Suggestion {
    name: String,
    address: String,
    /// `device` (Geräteliste) or `justport`.
    source: &'static str,
}

/// IP of a JustPort target: URL for web, `ip[:port]` otherwise.
fn target_ip(target: &str) -> Option<IpAddr> {
    let rest = target.split_once("://").map_or(target, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = if let Some(inner) = authority.strip_prefix('[') {
        inner.split(']').next().unwrap_or(inner)
    } else if authority.matches(':').count() == 1 {
        authority.split(':').next().unwrap_or(authority)
    } else {
        authority
    };
    host.parse().ok()
}

/// `GET /api/connect/suggestions`: known devices and JustPort targets in the LAN.
/// No port state: the port is the user's to give.
pub(crate) async fn suggestions(State(state): State<AppState>, identity: Identity) -> Response {
    if !module_on(&state) {
        return module_off();
    }
    if !can_create(&state.connect.snapshot(), &identity) {
        return forbidden();
    }
    let mut out: Vec<Suggestion> = Vec::new();
    for device in state.clients.snapshot() {
        if let Ok(ip) = device.target.parse::<IpAddr>() {
            if session::is_private_target(ip) {
                out.push(Suggestion { name: device.name, address: ip.to_string(), source: "device" });
            }
        }
    }
    for entry in state.port.snapshot() {
        if !entry.enabled {
            continue;
        }
        if let Some(ip) = target_ip(&entry.target).filter(|ip| session::is_private_target(*ip)) {
            out.push(Suggestion { name: entry.name, address: ip.to_string(), source: "justport" });
        }
    }
    out.sort();
    out.dedup();
    out.truncate(MAX_SUGGESTIONS);
    Json(serde_json::json!({ "suggestions": out })).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProbeBody {
    /// Saved hosts, by id.
    #[serde(default)]
    hosts: Vec<String>,
    /// A free target from the dialog; needs an explicit port.
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    port: Option<u16>,
}

/// `POST /api/connect/probe`: TCP reachability of saved hosts or one free target.
pub(crate) async fn probe(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<ProbeBody>,
) -> Response {
    if !module_on(&state) {
        return module_off();
    }
    let data = state.connect.snapshot();

    if let Some(address) = body.address {
        let Some(port) = body.port.filter(|p| *p > 0) else {
            return error(StatusCode::UNPROCESSABLE_ENTITY, "port missing");
        };
        let address = address.trim().to_owned();
        if !justdns_connect::model::valid_address(&address) {
            return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid address");
        }
        if !can_create(&data, &identity) {
            return forbidden();
        }
        if !state.connect.take_probes(&identity.username, 1) {
            return error(StatusCode::TOO_MANY_REQUESTS, "too many checks, try again shortly");
        }
        let reach = session::probe(&address, port, session::is_private_target).await;
        return Json(serde_json::json!({ "state": reach })).into_response();
    }

    let mut targets: Vec<(String, String, u16)> = Vec::new();
    for id in body.hosts.iter().take(MAX_PROBE_HOSTS) {
        if targets.iter().any(|(t, _, _)| t == id) {
            continue;
        }
        if let Some(host) = data.host(id) {
            if rights_for(&data, host, &identity).visible() {
                targets.push((host.id.clone(), host.address.clone(), host.port));
            }
        }
    }
    let count = u32::try_from(targets.len()).unwrap_or(u32::MAX);
    if count > 0 && !state.connect.take_probes(&identity.username, count) {
        return error(StatusCode::TOO_MANY_REQUESTS, "too many checks, try again shortly");
    }
    let limit = Arc::new(tokio::sync::Semaphore::new(PROBE_PARALLEL));
    let mut set = tokio::task::JoinSet::new();
    for (id, address, port) in targets {
        let limit = limit.clone();
        set.spawn(async move {
            let _permit = limit.acquire_owned().await;
            (id, session::probe(&address, port, session::is_private_target).await)
        });
    }
    let mut results = HashMap::new();
    while let Some(done) = set.join_next().await {
        if let Ok((id, reach)) = done {
            results.insert(id, reach);
        }
    }
    Json(serde_json::json!({ "results": results })).into_response()
}

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionBody {
    host: String,
    #[serde(default = "default_cols")]
    cols: u16,
    #[serde(default = "default_rows")]
    rows: u16,
    /// TOTP code when the module asks for it.
    #[serde(default)]
    code: Option<String>,
}

fn default_cols() -> u16 {
    80
}

fn default_rows() -> u16 {
    24
}

/// `POST /api/connect/sessions`
pub(crate) async fn create_session(
    State(state): State<AppState>,
    identity: Identity,
    jar: CookieJar,
    Json(body): Json<SessionBody>,
) -> Response {
    let settings = state.config.get().modules.just_connect;
    if !settings.enabled {
        return module_off();
    }
    let data = state.connect.snapshot();
    let Some(host) = data.host(&body.host) else {
        return error(StatusCode::NOT_FOUND, "not found");
    };
    let rights = rights_for(&data, host, &identity);
    if !rights.connect {
        return if rights.visible() { forbidden() } else { error(StatusCode::NOT_FOUND, "not found") };
    }
    if settings.require_totp {
        let session = session_key(&jar);
        if !state.connect.is_unlocked(session.as_deref(), &identity.username) {
            if let Err((status, message)) = check_totp(&state, &identity, body.code).await {
                if status != StatusCode::PRECONDITION_REQUIRED {
                    audit_fail(&state, &identity, "connect.session.open", &host.name, &message);
                }
                return error(status, message);
            }
            if let Some(session) = session {
                state.connect.unlock(&session, &identity.username);
            }
        }
    }
    let Some(ticket) = state.connect.issue(&identity.username, &host.id, body.cols, body.rows) else {
        return error(StatusCode::TOO_MANY_REQUESTS, "too many open sessions");
    };
    Json(serde_json::json!({ "ticket": ticket })).into_response()
}

#[derive(Deserialize)]
pub(crate) struct WsQuery {
    ticket: String,
}

/// Same-origin check for the upgrade (a GET, so the CSRF guard skips it).
fn same_origin(headers: &HeaderMap, uri: &Uri) -> bool {
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if let Some(site) = text("sec-fetch-site") {
        return matches!(site, "same-origin" | "none");
    }
    let Some(origin) = text("origin") else {
        return true;
    };
    let origin_host = origin.split_once("://").map(|(_, rest)| rest.trim_end_matches('/'));
    let matches = |candidate: Option<&str>| {
        candidate.is_some_and(|h| origin_host.is_some_and(|o| o.eq_ignore_ascii_case(h.trim())))
    };
    let forwarded = text("x-forwarded-host").and_then(|v| v.split(',').next());
    matches(text("host")) || matches(uri.authority().map(|a| a.as_str())) || matches(forwarded)
}

/// `GET /api/connect/ws?ticket=`
pub(crate) async fn websocket(
    State(state): State<AppState>,
    identity: Identity,
    headers: HeaderMap,
    uri: Uri,
    Query(query): Query<WsQuery>,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let user = identity.username.as_str();
    let ws = match ws {
        Ok(ws) => ws,
        Err(rejection) => {
            warn!(user, reason = %rejection.body_text(), "JustConnect: no WebSocket upgrade in the request, a reverse proxy in front needs WebSocket support");
            return rejection.into_response();
        }
    };
    if !same_origin(&headers, &uri) {
        let origin = headers.get("origin").and_then(|v| v.to_str().ok()).unwrap_or("-");
        let host = headers.get("host").and_then(|v| v.to_str().ok()).unwrap_or("-");
        warn!(user, origin, host, "JustConnect: WebSocket refused, origin does not match host (reverse proxy?)");
        return error(StatusCode::FORBIDDEN, "cross-site request refused");
    }
    if !module_on(&state) {
        warn!(user, "JustConnect: WebSocket refused, module off");
        return module_off();
    }
    let Some(ticket) = state.connect.redeem(&query.ticket, &identity.username) else {
        warn!(user, "JustConnect: WebSocket refused, ticket invalid or expired (other node or older than 30 s?)");
        return error(StatusCode::FORBIDDEN, "ticket invalid or expired");
    };
    let data = state.connect.snapshot();
    let Some(host) = data.host(&ticket.host).cloned() else {
        warn!(user, host = %ticket.host, "JustConnect: WebSocket refused, host gone");
        return error(StatusCode::NOT_FOUND, "not found");
    };
    let rights = rights_for(&data, &host, &identity);
    if !rights.connect {
        warn!(user, host = %host.name, "JustConnect: WebSocket refused, no connect right");
        return forbidden();
    }
    let auth = match (&host.credential, rights.use_credential) {
        (Some(id), true) => match &credentials::secret_for(&state.connect.store, &state.connect.secrets, id) {
            Ok(Secret::Key { openssh }) => match justdns_connect::keys::load(openssh) {
                Ok(key) => Auth::Key(Box::new(key)),
                Err(e) => {
                    warn!(user, credential = %id, error = %e, "JustConnect: stored key not loadable");
                    return error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
                }
            },
            Ok(Secret::Password { password }) => Auth::Password(Zeroizing::new(password.clone())),
            Err(e) => {
                warn!(user, credential = %id, error = %e, "JustConnect: stored credential not readable");
                return error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
            }
        },
        _ => Auth::Ask,
    };
    let policy = match &host.host_key {
        Some(key) => HostKeyPolicy::Known(key.clone()),
        None => HostKeyPolicy::Unknown { may_trust: rights.manage },
    };
    let params = Params {
        target: Target { address: host.address.clone(), port: host.port, username: host.username.clone() },
        auth,
        host_key: policy,
        cols: ticket.cols,
        rows: ticket.rows,
        allow: session::is_private_target,
        agent_forwarding: host.agent_forwarding,
        record_session: host.record_session,
    };
    let guard = ActiveGuard::new(state.connect.clone(), &identity.username);
    ws.max_message_size(MAX_WS_MESSAGE)
        .on_failed_upgrade(|error| warn!(%error, "JustConnect: WebSocket upgrade failed"))
        .on_upgrade(move |socket| bridge(socket, state, identity, host, params, guard))
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Control {
    Resize { cols: u16, rows: u16 },
    Trust { accept: bool },
    Password { password: String },
    ChallengeResponse { responses: Vec<String> },
    Close,
}

fn control_json(msg: &ServerMsg) -> Option<serde_json::Value> {
    use serde_json::json;
    Some(match msg {
        ServerMsg::HostKey { key } => json!({ "type": "hostKey", "key": key }),
        ServerMsg::HostKeyTrusted { key } => json!({ "type": "hostKeyTrusted", "key": key }),
        ServerMsg::AskPassword { retry } => json!({ "type": "askPassword", "retry": retry }),
        ServerMsg::Challenge { name, instructions, prompts } => json!({
            "type": "challenge",
            "name": name,
            "instructions": instructions,
            "prompts": prompts,
        }),
        ServerMsg::Ready => json!({ "type": "ready" }),
        ServerMsg::Error { code, message } => json!({ "type": "error", "code": code, "message": message }),
        ServerMsg::Closed { exit_status } => json!({ "type": "closed", "exitStatus": exit_status }),
        ServerMsg::Data(_) => return None,
    })
}

async fn bridge(
    mut socket: WebSocket,
    state: AppState,
    identity: Identity,
    host: Host,
    params: Params,
    _guard: ActiveGuard,
) {
    let (to_session, rx) = mpsc::channel::<ClientMsg>(64);
    let (tx, mut from_session) = mpsc::channel::<ServerMsg>(64);
    let mut task = tokio::spawn(session::run(params, rx, tx));
    let started = Instant::now();
    let target = format!("{} ({}:{})", host.name, host.address, host.port);
    let mut opened = false;
    let mut recheck = tokio::time::interval(RECHECK_EVERY);
    recheck.tick().await;

    loop {
        tokio::select! {
            _ = recheck.tick() => {
                if !still_allowed(&state, &identity, &host.id) {
                    let msg = ServerMsg::Error { code: session::ErrorCode::Failed, message: "access revoked".into() };
                    if let Some(json) = control_json(&msg) {
                        let _ = socket.send(Message::Text(json.to_string().into())).await;
                    }
                    break;
                }
            }
            msg = from_session.recv() => {
                let Some(msg) = msg else { break };
                match &msg {
                    ServerMsg::Data(bytes) => {
                        if socket.send(Message::Binary(bytes.clone().into())).await.is_err() {
                            break;
                        }
                        continue;
                    }
                    ServerMsg::HostKeyTrusted { key } => save_host_key(&state, &identity, &host, key),
                    ServerMsg::Ready => {
                        opened = true;
                        record(&state, AuditEntry::success(&identity.username, "connect.session.open").target(&target));
                    }
                    ServerMsg::Error { code, message } => {
                        let detail = format!("{}: {message}", serde_json::to_string(code).unwrap_or_default());
                        audit_fail(&state, &identity, "connect.session.open", &target, &detail);
                    }
                    _ => {}
                }
                let done = matches!(msg, ServerMsg::Error { .. } | ServerMsg::Closed { .. });
                if let Some(json) = control_json(&msg) {
                    if socket.send(Message::Text(json.to_string().into())).await.is_err() {
                        break;
                    }
                }
                if done {
                    break;
                }
            }
            incoming = socket.recv() => {
                let msg = match incoming {
                    Some(Ok(Message::Binary(bytes))) => {
                        if bytes.len() > MAX_INPUT_CHUNK {
                            continue;
                        }
                        ClientMsg::Data(bytes.to_vec())
                    }
                    Some(Ok(Message::Text(text))) => match serde_json::from_str::<Control>(text.as_str()) {
                        Ok(Control::Resize { cols, rows }) => ClientMsg::Resize { cols, rows },
                        Ok(Control::Trust { accept }) => ClientMsg::TrustHostKey(accept),
                        Ok(Control::Password { password }) => ClientMsg::Password(Zeroizing::new(password)),
                        Ok(Control::ChallengeResponse { responses }) => ClientMsg::ChallengeResponse(responses),
                        Ok(Control::Close) => ClientMsg::Close,
                        Err(_) => continue,
                    },
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => ClientMsg::Close,
                };
                let closing = matches!(msg, ClientMsg::Close);
                // Never wait on the session here: it may be waiting on us.
                if let Err(mpsc::error::TrySendError::Full(_)) = to_session.try_send(msg) {
                    let msg = ServerMsg::Error {
                        code: session::ErrorCode::Failed,
                        message: "input faster than the device accepts it".into(),
                    };
                    if let Some(json) = control_json(&msg) {
                        let _ = socket.send(Message::Text(json.to_string().into())).await;
                    }
                    break;
                }
                if closing || to_session.is_closed() {
                    break;
                }
            }
        }
    }
    drop(to_session);
    let recording = match tokio::time::timeout(Duration::from_secs(2), &mut task).await {
        Ok(Ok(rec)) => rec,
        _ => { task.abort(); None }
    };
    let _ = socket.send(Message::Close(None)).await;
    if let Some(jsonl) = recording {
        save_recording(&state, &identity.username, &host.id, &jsonl);
    }
    if opened {
        let minutes = started.elapsed().as_secs() / 60;
        record(
            &state,
            AuditEntry::success(&identity.username, "connect.session.close")
                .target(&target)
                .detail(format!("{minutes} min")),
        );
    }
}

/// Open session still allowed: module on, user exists, connect right on the host.
fn still_allowed(state: &AppState, identity: &Identity, host_id: &str) -> bool {
    if !module_on(state) {
        return false;
    }
    let Some(role) = state.users.role_of(&identity.username) else {
        return false;
    };
    let now = Identity { username: identity.username.clone(), role };
    let data = state.connect.store.snapshot();
    data.host(host_id).is_some_and(|host| rights_for(&data, host, &now).connect)
}

/// Store a key the user trusted, unless the host changed meanwhile.
fn save_host_key(state: &AppState, identity: &Identity, host: &Host, key: &str) {
    let res = state.connect.store.update(|d| {
        if let Some(h) = d.hosts.iter_mut().find(|h| h.id == host.id) {
            if h.address == host.address && h.port == host.port && h.host_key.is_none() {
                h.host_key = Some(key.to_owned());
            }
        }
        Ok(())
    });
    match res {
        Ok(()) => record(
            state,
            AuditEntry::success(&identity.username, "connect.hostkey.trust").target(&host.name).detail(key),
        ),
        Err(error) => warn!(%error, "JustConnect: host key not saved"),
    }
}

fn save_script_host_key(state: &AppState, host_id: &str, key: &str) {
    let res = state.connect.store.update(|d| {
        if let Some(h) = d.hosts.iter_mut().find(|h| h.id == host_id) {
            if h.host_key.is_none() {
                h.host_key = Some(key.to_owned());
            }
        }
        Ok(())
    });
    if let Err(error) = res {
        warn!(%error, "JustConnect: TOFU host key not saved");
// --- Recordings ---

fn save_recording(state: &AppState, username: &str, host_id: &str, jsonl: &str) {
    let dir = &state.connect.recordings_dir;
    if std::fs::create_dir_all(dir).is_err() {
        warn!("JustConnect: could not create recordings directory");
        return;
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let filename = format!("{ts}_{username}_{host_id}.cast");
    let path = dir.join(&filename);
    if let Err(e) = std::fs::write(&path, jsonl) {
        warn!(%e, "JustConnect: recording not saved");
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecordingEntry {
    filename: String,
    username: String,
    host_id: String,
    timestamp: u64,
    size: u64,
}

fn parse_recording_name(name: &str) -> Option<RecordingEntry> {
    let stem = name.strip_suffix(".cast")?;
    let mut parts = stem.splitn(3, '_');
    let ts: u64 = parts.next()?.parse().ok()?;
    let user = parts.next()?;
    let host = parts.next()?;
    Some(RecordingEntry {
        filename: name.to_owned(),
        username: user.to_owned(),
        host_id: host.to_owned(),
        timestamp: ts,
        size: 0,
    })
}

pub(crate) async fn list_recordings(State(state): State<AppState>, identity: Identity) -> Response {
    if !module_on(&state) {
        return forbidden();
    }
    let admin = identity.role == Role::Admin;
    let dir = &state.connect.recordings_dir;
    let entries = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(_) => return Json(serde_json::json!([])).into_response(),
    };
    let mut result = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some(mut rec) = parse_recording_name(&name) {
            if !admin && rec.username != identity.username {
                continue;
            }
            rec.size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            result.push(rec);
        }
    }
    result.sort_by_key(|a| std::cmp::Reverse(a.timestamp));
    Json(serde_json::json!(result)).into_response()
}

pub(crate) async fn get_recording(
    State(state): State<AppState>,
    identity: Identity,
    Path(filename): Path<String>,
) -> Response {
    if !module_on(&state) {
        return forbidden();
    }
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return error(StatusCode::NOT_FOUND, "not found");
    }
    let admin = identity.role == Role::Admin;
    if let Some(rec) = parse_recording_name(&filename) {
        if !admin && rec.username != identity.username {
            return forbidden();
        }
    } else {
        return error(StatusCode::NOT_FOUND, "not found");
    }
    let path = state.connect.recordings_dir.join(&filename);
    match std::fs::read_to_string(&path) {
        Ok(content) => (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, "application/x-ndjson")],
            content,
        ).into_response(),
        Err(_) => error(StatusCode::NOT_FOUND, "not found"),
    }
}

pub(crate) async fn delete_recording(
    State(state): State<AppState>,
    identity: Identity,
    Path(filename): Path<String>,
) -> Response {
    if !module_on(&state) {
        return forbidden();
    }
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return error(StatusCode::NOT_FOUND, "not found");
    }
    let admin = identity.role == Role::Admin;
    if let Some(rec) = parse_recording_name(&filename) {
        if !admin && rec.username != identity.username {
            return forbidden();
        }
    } else {
        return error(StatusCode::NOT_FOUND, "not found");
    }
    let path = state.connect.recordings_dir.join(&filename);
    match std::fs::remove_file(&path) {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(_) => error(StatusCode::NOT_FOUND, "not found"),
    }
}

// --- Scripts ---

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScriptBody {
    name: String,
    #[serde(default)]
    description: String,
    content: String,
    #[serde(default)]
    shell: justdns_connect::ScriptShell,
    #[serde(default = "default_timeout")]
    timeout_secs: u32,
    #[serde(default)]
    parameters: Vec<justdns_connect::ScriptParam>,
    #[serde(default)]
    schedule: Option<justdns_connect::CronSchedule>,
}

fn default_timeout() -> u32 {
    60
}

pub(crate) async fn list_scripts(State(state): State<AppState>, identity: Identity) -> Response {
    if identity.role != Role::Admin {
        return forbidden();
    }
    if !module_on(&state) {
        return module_off();
    }
    let data = state.connect.store.snapshot();
    Json(serde_json::json!({ "scripts": data.scripts })).into_response()
}

pub(crate) async fn create_script(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<ScriptBody>,
) -> Response {
    if identity.role != Role::Admin {
        return forbidden();
    }
    if !module_on(&state) {
        return module_off();
    }
    let script = Script {
        id: justdns_connect::store::new_id(),
        name: body.name,
        description: body.description,
        content: body.content,
        shell: body.shell,
        timeout_secs: body.timeout_secs,
        parameters: body.parameters,
        schedule: body.schedule,
    };
    let id = script.id.clone();
    let name = script.name.clone();
    let res = state.connect.store.update(|d| {
        d.scripts.push(script.clone());
        Ok(())
    });
    match res {
        Ok(()) => {
            audit(&state, &identity, "connect.script.create", &name);
            (StatusCode::CREATED, Json(serde_json::json!({ "id": id }))).into_response()
        }
        Err(e) => store_error(e),
    }
}

pub(crate) async fn update_script(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<ScriptBody>,
) -> Response {
    if identity.role != Role::Admin {
        return forbidden();
    }
    if !module_on(&state) {
        return module_off();
    }
    let res = state.connect.store.update(|d| {
        let s = d.scripts.iter_mut().find(|s| s.id == id).ok_or(ConnectError::NotFound)?;
        s.name = body.name.clone();
        s.description = body.description.clone();
        s.content = body.content.clone();
        s.shell = body.shell;
        s.timeout_secs = body.timeout_secs;
        s.parameters = body.parameters.clone();
        s.schedule = body.schedule.clone();
        Ok(())
    });
    match res {
        Ok(()) => {
            audit(&state, &identity, "connect.script.update", &body.name);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => store_error(e),
    }
}

pub(crate) async fn delete_script(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
) -> Response {
    if identity.role != Role::Admin {
        return forbidden();
    }
    if !module_on(&state) {
        return module_off();
    }
    let name = state.connect.store.snapshot().scripts.iter().find(|s| s.id == id).map(|s| s.name.clone());
    let res = state.connect.store.update(|d| {
        let before = d.scripts.len();
        d.scripts.retain(|s| s.id != id);
        if d.scripts.len() == before {
            return Err(ConnectError::NotFound);
        }
        Ok(())
    });
    match res {
        Ok(()) => {
            let _ = state.connect.run_history.remove_script(&id);
            audit(&state, &identity, "connect.script.delete", name.as_deref().unwrap_or(&id));
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => store_error(e),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RunScriptBody {
    hosts: Vec<String>,
    #[serde(default)]
    parameters: HashMap<String, String>,
}

fn build_script_targets(
    state: &AppState,
    data: &Data,
    host_ids: &[String],
) -> Result<Vec<justdns_connect::script_runner::ScriptTarget>, Response> {
    let mut targets = Vec::new();
    for host_id in host_ids {
        let Some(host) = data.hosts.iter().find(|h| h.id == *host_id) else {
            return Err((StatusCode::BAD_REQUEST, format!("unknown host {host_id}")).into_response());
        };
        let auth = match &host.credential {
            Some(cred_id) => {
                match credentials::secret_for(&state.connect.store, &state.connect.secrets, cred_id) {
                    Ok(Secret::Key { ref openssh }) => {
                        match justdns_connect::keys::load(openssh) {
                            Ok(key) => justdns_connect::script_runner::ScriptAuth::Key(Box::new(key)),
                            Err(e) => {
                                return Err((StatusCode::BAD_REQUEST, format!("bad key for host {}: {e}", host.name)).into_response());
                            }
                        }
                    }
                    Ok(Secret::Password { ref password }) => {
                        justdns_connect::script_runner::ScriptAuth::Password(Zeroizing::new(password.clone()))
                    }
                    Err(e) => {
                        return Err((StatusCode::BAD_REQUEST, format!("no credential for host {}: {e}", host.name)).into_response());
                    }
                }
            }
            None => {
                return Err((StatusCode::BAD_REQUEST, format!("host {} has no credential", host.name)).into_response());
            }
        };
        let target = Target {
            address: host.address.clone(),
            port: host.port,
            username: host.username.clone(),
        };
        targets.push(justdns_connect::script_runner::ScriptTarget {
            host_id: host.id.clone(),
            hostname: host.name.clone(),
            target,
            auth,
            host_key: host.host_key.clone(),
            allow: session::is_private_target,
        });
    }
    Ok(targets)
}

pub(crate) async fn run_script(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<RunScriptBody>,
) -> Response {
    if identity.role != Role::Admin {
        return forbidden();
    }
    if !module_on(&state) {
        return module_off();
    }
    let data = state.connect.store.snapshot();
    let Some(script) = data.scripts.iter().find(|s| s.id == id) else {
        return store_error(ConnectError::NotFound);
    };

    if body.hosts.is_empty() || body.hosts.len() > 50 {
        return (StatusCode::BAD_REQUEST, "1..50 hosts").into_response();
    }

    let targets = match build_script_targets(&state, &data, &body.hosts) {
        Ok(t) => t,
        Err(r) => return r,
    };

    let script_name = script.name.clone();
    let script_id = script.id.clone();
    let script_clone = script.clone();
    drop(data);

    let results = justdns_connect::script_runner::run_script(&script_clone, targets, &body.parameters).await;

    for r in &results {
        if let Some(key) = &r.learned_host_key {
            save_script_host_key(&state, &r.host_id, key);
        }
    }

    let run = justdns_connect::RunHistory::new_run(
        &script_id,
        &script_name,
        justdns_connect::run_history::RunTrigger::Manual,
        &results,
    );
    let _ = state.connect.run_history.record(run.clone());

    audit(&state, &identity, "connect.script.run", &script_name);
    Json(run).into_response()
}

/// SSE: live output from a script run, one JSON line per event.
pub(crate) async fn run_script_stream(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<RunScriptBody>,
) -> Response {
    if identity.role != Role::Admin {
        return forbidden();
    }
    if !module_on(&state) {
        return module_off();
    }
    let data = state.connect.store.snapshot();
    let Some(script) = data.scripts.iter().find(|s| s.id == id) else {
        return store_error(ConnectError::NotFound);
    };

    if body.hosts.is_empty() || body.hosts.len() > 50 {
        return (StatusCode::BAD_REQUEST, "1..50 hosts").into_response();
    }

    let targets = match build_script_targets(&state, &data, &body.hosts) {
        Ok(t) => t,
        Err(r) => return r,
    };

    let script_name = script.name.clone();
    let script_clone = script.clone();
    drop(data);

    audit(&state, &identity, "connect.script.stream", &script_name);

    let (tx, rx) = mpsc::channel::<justdns_connect::script_runner::StreamEvent>(64);

    tokio::spawn(async move {
        justdns_connect::script_runner::run_script_streaming(
            &script_clone,
            targets,
            &body.parameters,
            tx,
        )
        .await;
    });

    let stream = tokio_stream::wrappers::ReceiverStream::new(rx).map(|event| {
        let json = serde_json::to_string(&event).unwrap_or_default();
        Ok::<_, std::convert::Infallible>(format!("data: {json}\n\n"))
    });

    Response::builder()
        .status(200)
        .header("content-type", "text/event-stream")
        .header("cache-control", "no-cache")
        .header("x-accel-buffering", "no")
        .body(Body::from_stream(stream))
        .unwrap()
}

// ---------------------------------------------------------------------------
// SFTP file transfer
// ---------------------------------------------------------------------------

fn sftp_auth(state: &AppState, host: &Host, rights: &Rights) -> Result<session::Auth, Response> {
    match (&host.credential, rights.use_credential) {
        (Some(id), true) => match credentials::secret_for(&state.connect.store, &state.connect.secrets, id) {
            Ok(Secret::Key { ref openssh }) => match justdns_connect::keys::load(openssh) {
                Ok(key) => Ok(session::Auth::Key(Box::new(key))),
                Err(e) => Err(error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
            },
            Ok(Secret::Password { ref password }) => Ok(session::Auth::Password(Zeroizing::new(password.clone()))),
            Err(e) => Err(error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
        },
        _ => Err(error(StatusCode::PRECONDITION_REQUIRED, "SFTP requires a stored credential")),
    }
}

fn sftp_host(state: &AppState, identity: &Identity, host_id: &str) -> Result<(Host, session::Auth), Response> {
    if !module_on(state) {
        return Err(module_off());
    }
    let data = state.connect.snapshot();
    let host = data.host(host_id).cloned().ok_or_else(|| error(StatusCode::NOT_FOUND, "not found"))?;
    let rights = rights_for(&data, &host, identity);
    if !rights.connect {
        return Err(if rights.visible() { forbidden() } else { error(StatusCode::NOT_FOUND, "not found") });
    }
    if host.host_key.is_none() {
        return Err(error(StatusCode::PRECONDITION_REQUIRED, "connect via terminal first to trust the host key"));
    }
    let auth = sftp_auth(state, &host, &rights)?;
    Ok((host, auth))
}

async fn sftp_open(host: &Host, auth: &session::Auth) -> Result<justdns_connect::sftp::SftpHandle, Response> {
    let target = session::Target {
        address: host.address.clone(),
        port: host.port,
        username: host.username.clone(),
    };
    justdns_connect::sftp::open(&target, auth, host.host_key.as_deref().unwrap_or(""), session::is_private_target)
        .await
        .map_err(|e| error(StatusCode::BAD_GATEWAY, e.message))
}

fn validate_path(path: &str) -> Result<(), Response> {
    if path.is_empty() {
        return Err(error(StatusCode::BAD_REQUEST, "path is empty"));
    }
    if path.contains('\0') {
        return Err(error(StatusCode::BAD_REQUEST, "path contains null byte"));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SftpPathQuery {
    path: String,
}

/// `GET /api/connect/hosts/{id}/files?path=/home/user`
pub(crate) async fn sftp_list(
    State(state): State<AppState>,
    identity: Identity,
    Path(host_id): Path<String>,
    Query(query): Query<SftpPathQuery>,
) -> Response {
    let (host, auth) = match sftp_host(&state, &identity, &host_id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(r) = validate_path(&query.path) {
        return r;
    }
    let sftp = match sftp_open(&host, &auth).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    match sftp.list_dir(&query.path).await {
        Ok(entries) => Json(serde_json::json!({ "entries": entries, "path": query.path })).into_response(),
        Err(e) => error(StatusCode::BAD_GATEWAY, e.message),
    }
}

/// `GET /api/connect/hosts/{id}/files/download?path=/home/user/file.txt`
pub(crate) async fn sftp_download(
    State(state): State<AppState>,
    identity: Identity,
    Path(host_id): Path<String>,
    Query(query): Query<SftpPathQuery>,
) -> Response {
    let (host, auth) = match sftp_host(&state, &identity, &host_id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(r) = validate_path(&query.path) {
        return r;
    }
    let max_size = state.config.get().modules.just_connect.sftp_max_file_size;
    let sftp = match sftp_open(&host, &auth).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let data = match sftp.read_file(&query.path, max_size).await {
        Ok(d) => d,
        Err(e) => return error(StatusCode::BAD_GATEWAY, e.message),
    };
    let filename = query.path.rsplit('/').next().unwrap_or("download");
    let content_type = if filename.ends_with(".txt") || filename.ends_with(".log") || filename.ends_with(".conf") || filename.ends_with(".cfg") || filename.ends_with(".sh") || filename.ends_with(".yml") || filename.ends_with(".yaml") || filename.ends_with(".json") || filename.ends_with(".toml") || filename.ends_with(".xml") || filename.ends_with(".csv") || filename.ends_with(".md") {
        "text/plain; charset=utf-8"
    } else {
        "application/octet-stream"
    };
    audit(&state, &identity, "connect.sftp.download", &format!("{}:{}", host.name, query.path));
    Response::builder()
        .status(200)
        .header("content-type", content_type)
        .header("content-disposition", format!("attachment; filename=\"{filename}\""))
        .header("content-length", data.len())
        .body(axum::body::Body::from(data))
        .unwrap()
}

/// `POST /api/connect/hosts/{id}/files/upload?path=/home/user`
pub(crate) async fn sftp_upload(
    State(state): State<AppState>,
    identity: Identity,
    Path(host_id): Path<String>,
    Query(query): Query<SftpPathQuery>,
    mut multipart: axum::extract::Multipart,
) -> Response {
    let (host, auth) = match sftp_host(&state, &identity, &host_id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(r) = validate_path(&query.path) {
        return r;
    }
    let max_size = state.config.get().modules.just_connect.sftp_max_file_size;
    let sftp = match sftp_open(&host, &auth).await {
        Ok(s) => s,
        Err(r) => return r,
    };

    let mut uploaded = Vec::new();
    while let Ok(Some(field)) = multipart.next_field().await {
        let filename = match field.file_name() {
            Some(name) => name.to_owned(),
            None => continue,
        };
        if filename.contains('/') || filename.contains('\\') || filename.contains('\0') {
            return error(StatusCode::BAD_REQUEST, format!("invalid filename: {filename}"));
        }
        let data = match field.bytes().await {
            Ok(b) => b,
            Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
        };
        if data.len() as u64 > max_size {
            return error(
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("{filename} exceeds the {} MB limit", max_size / (1024 * 1024)),
            );
        }
        let remote_path = if query.path.ends_with('/') {
            format!("{}{}", query.path, filename)
        } else {
            format!("{}/{}", query.path, filename)
        };
        if let Err(e) = sftp.write_file(&remote_path, &data).await {
            return error(StatusCode::BAD_GATEWAY, format!("{filename}: {}", e.message));
        }
        audit(&state, &identity, "connect.sftp.upload", &format!("{}:{}", host.name, remote_path));
        uploaded.push(filename);
    }

    Json(serde_json::json!({ "uploaded": uploaded })).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SftpDeleteBody {
    path: String,
    #[serde(default)]
    is_dir: bool,
}

/// `POST /api/connect/hosts/{id}/files/delete`
pub(crate) async fn sftp_delete(
    State(state): State<AppState>,
    identity: Identity,
    Path(host_id): Path<String>,
    Json(body): Json<SftpDeleteBody>,
) -> Response {
    let (host, auth) = match sftp_host(&state, &identity, &host_id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(r) = validate_path(&body.path) {
        return r;
    }
    let sftp = match sftp_open(&host, &auth).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let result = if body.is_dir {
        sftp.remove_dir(&body.path).await
    } else {
        sftp.remove_file(&body.path).await
    };
    match result {
        Ok(()) => {
            audit(&state, &identity, "connect.sftp.delete", &format!("{}:{}", host.name, body.path));
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => error(StatusCode::BAD_GATEWAY, e.message),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SftpRenameBody {
    from: String,
    to: String,
}

/// `POST /api/connect/hosts/{id}/files/rename`
pub(crate) async fn sftp_rename(
    State(state): State<AppState>,
    identity: Identity,
    Path(host_id): Path<String>,
    Json(body): Json<SftpRenameBody>,
) -> Response {
    let (host, auth) = match sftp_host(&state, &identity, &host_id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(r) = validate_path(&body.from) {
        return r;
    }
    if let Err(r) = validate_path(&body.to) {
        return r;
    }
    let sftp = match sftp_open(&host, &auth).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    match sftp.rename(&body.from, &body.to).await {
        Ok(()) => {
            audit(&state, &identity, "connect.sftp.rename", &format!("{}:{} → {}", host.name, body.from, body.to));
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => error(StatusCode::BAD_GATEWAY, e.message),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SftpMkdirBody {
    path: String,
}

/// `POST /api/connect/hosts/{id}/files/mkdir`
pub(crate) async fn sftp_mkdir(
    State(state): State<AppState>,
    identity: Identity,
    Path(host_id): Path<String>,
    Json(body): Json<SftpMkdirBody>,
) -> Response {
    let (host, auth) = match sftp_host(&state, &identity, &host_id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(r) = validate_path(&body.path) {
        return r;
    }
    let sftp = match sftp_open(&host, &auth).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    match sftp.create_dir(&body.path).await {
        Ok(()) => {
            audit(&state, &identity, "connect.sftp.mkdir", &format!("{}:{}", host.name, body.path));
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => error(StatusCode::BAD_GATEWAY, e.message),
    }
}

// --- Run history endpoints ---

pub(crate) async fn get_script_runs(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
) -> Response {
    if identity.role != Role::Admin {
        return forbidden();
    }
    if !module_on(&state) {
        return module_off();
    }
    let runs = state.connect.run_history.runs_for(&id);
    Json(runs).into_response()
}

#[derive(Deserialize)]
pub(crate) struct RunIdPath {
    pub id: String,
    pub run_id: String,
}

pub(crate) async fn get_script_run(
    State(state): State<AppState>,
    identity: Identity,
    Path(p): Path<RunIdPath>,
) -> Response {
    if identity.role != Role::Admin {
        return forbidden();
    }
    if !module_on(&state) {
        return module_off();
    }
    match state.connect.run_history.run_by_id(&p.id, &p.run_id) {
        Some(run) => Json(run).into_response(),
        None => store_error(ConnectError::NotFound),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn justport_target_ip() {
        assert_eq!(target_ip("http://192.168.20.5:8096/web"), "192.168.20.5".parse().ok());
        assert_eq!(target_ip("192.168.20.7:25565"), "192.168.20.7".parse().ok());
        assert_eq!(target_ip("10.0.0.2"), "10.0.0.2".parse().ok());
        assert_eq!(target_ip("http://[fd00::5]:80/"), "fd00::5".parse().ok());
        assert_eq!(target_ip("https://jellyfin.lan/"), None);
    }

    #[test]
    fn origin_rules() {
        let uri: Uri = "/api/connect/ws?ticket=x".parse().unwrap();
        assert!(same_origin(&headers(&[("sec-fetch-site", "same-origin")]), &uri));
        assert!(!same_origin(&headers(&[("sec-fetch-site", "cross-site")]), &uri));
        assert!(same_origin(&headers(&[("host", "dns.lan"), ("origin", "https://dns.lan")]), &uri));
        assert!(!same_origin(&headers(&[("host", "dns.lan"), ("origin", "https://evil.example")]), &uri));
        assert!(same_origin(&headers(&[("host", "dns.lan")]), &uri));
    }
}
