// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! JustACME: providers, orders, renewal loop and dashboard API.
//!
//! Everything lives in one sealed file (`justacme.json`): provider tokens,
//! account keys and the ZeroSSL HMAC key are secrets. Status is node-local and
//! never synced. Only the primary orders and renews; certificates reach the
//! other nodes through the certificate store sync.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use justdns_acme::{
    AccountKey, AcmeError, Ca, Eab, Http, IssueRequest, MAX_DOMAINS, ProviderAccess, ProviderKind,
    ProviderSettings, RENEW_DAYS, clean_domain, clean_domains, find_zone, validate_provider,
};
use justdns_audit::AuditEntry;
use justdns_config::ConfigStore;
use justdns_secret::{Sealer, is_sealed};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use zeroize::Zeroizing;

use super::{AppState, Identity, record};

const PURPOSE: &str = "justacme-v1";
const MAX_PROVIDERS: usize = 20;
const MAX_ORDERS: usize = 50;
const MAX_NAME: usize = 64;
const MAX_SECRET: usize = 4096;
const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);
const RETRY_BASE_MS: u64 = 60 * 60 * 1000;
const RETRY_MAX_MS: u64 = 24 * 60 * 60 * 1000;
const MS_PER_DAY: i64 = 24 * 60 * 60 * 1000;
/// Least gap after a success, against re-issue loops.
const SETTLE_MS: u64 = 12 * 60 * 60 * 1000;

fn now_ms() -> u64 {
    super::now_ms()
}

/// One DNS provider with its secret (API token or TSIG key, base64).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcmeProvider {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    #[serde(default)]
    pub settings: ProviderSettings,
    #[serde(default)]
    pub secret: String,
}

/// One certificate to keep valid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcmeOrder {
    pub id: String,
    pub name: String,
    pub domains: Vec<String>,
    #[serde(default)]
    pub ca: Ca,
    pub provider_id: String,
    /// Certificate store id once issued.
    #[serde(default)]
    pub cert_id: Option<String>,
    #[serde(default)]
    pub created_ms: u64,
    /// Renew automatically before expiry.
    #[serde(default = "yes")]
    pub auto_renew: bool,
}

fn yes() -> bool {
    true
}

/// Shared account settings with their secrets.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcmeSettings {
    pub email: String,
    pub zerossl_kid: String,
    pub zerossl_hmac: String,
    /// Account key per CA, PKCS#8 base64.
    pub accounts: BTreeMap<String, String>,
}

/// Node-local status of one order.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OrderStatus {
    pub last_attempt_ms: u64,
    pub last_success_ms: u64,
    pub last_error: Option<String>,
    pub failures: u32,
    pub next_try_ms: u64,
}

/// What goes into a backup and the sealed file (minus status for backups).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcmeBackup {
    pub settings: AcmeSettings,
    pub providers: Vec<AcmeProvider>,
    pub orders: Vec<AcmeOrder>,
}

/// Node-lokaler Kontostatus je CA (nie synchronisiert).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountStatus {
    /// Konto-URL bei der CA.
    pub url: String,
    pub registered_ms: u64,
    pub checked_ms: u64,
    pub last_error: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    #[serde(flatten)]
    data: AcmeBackup,
    status: BTreeMap<String, OrderStatus>,
    account_status: BTreeMap<String, AccountStatus>,
}

pub type AcmeApiError = (StatusCode, String);

fn bad(message: impl Into<String>) -> AcmeApiError {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn internal(error: impl std::fmt::Display) -> AcmeApiError {
    (StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

pub struct AcmeService {
    path: PathBuf,
    sealer: Sealer,
    config: ConfigStore,
    state: RwLock<Stored>,
    write: Mutex<()>,
    /// Order id → current step, while running.
    running: Mutex<HashMap<String, &'static str>>,
    /// Orders asked for now.
    forced: Mutex<HashSet<String>>,
    wake: (Mutex<bool>, Condvar),
}

impl AcmeService {
    /// Load `path` (missing = empty). An unreadable file is moved aside.
    pub fn load(path: impl Into<PathBuf>, sealer: Sealer, config: ConfigStore) -> Arc<Self> {
        let path = path.into();
        let stored = match std::fs::read(&path) {
            Ok(bytes) => {
                let opened = is_sealed(&bytes)
                    .then(|| sealer.open(PURPOSE, &bytes))
                    .flatten()
                    .map(Zeroizing::new)
                    .and_then(|plain| serde_json::from_slice::<Stored>(&plain).ok());
                match opened {
                    Some(stored) => stored,
                    None => {
                        let aside = path.with_extension(format!("json.broken-{}", now_ms()));
                        warn!(aside = %aside.display(), "JustACME file unreadable, moved aside");
                        let _ = std::fs::rename(&path, &aside);
                        Stored::default()
                    }
                }
            }
            Err(_) => Stored::default(),
        };
        Arc::new(Self {
            path,
            sealer,
            config,
            state: RwLock::new(stored),
            write: Mutex::new(()),
            running: Mutex::new(HashMap::new()),
            forced: Mutex::new(HashSet::new()),
            wake: (Mutex::new(false), Condvar::new()),
        })
    }

    fn enabled(&self) -> bool {
        self.config.get().modules.just_acme.enabled
    }

    /// Change and persist under the write lock. Nothing changes on a failed write.
    fn change<T>(
        &self,
        f: impl FnOnce(&mut Stored) -> Result<T, AcmeApiError>,
    ) -> Result<T, AcmeApiError> {
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = {
            let current = self.state.read().unwrap_or_else(PoisonError::into_inner);
            Stored {
                data: current.data.clone(),
                status: current.status.clone(),
                account_status: current.account_status.clone(),
            }
        };
        let out = f(&mut next)?;
        write_sealed(&self.path, &self.sealer, &next).map_err(internal)?;
        *self.state.write().unwrap_or_else(PoisonError::into_inner) = next;
        Ok(out)
    }

    pub(crate) fn snapshot(&self) -> AcmeBackup {
        self.state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .data
            .clone()
    }

    fn status_of(&self, id: &str) -> OrderStatus {
        self.state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .status
            .get(id)
            .cloned()
            .unwrap_or_default()
    }

    /// Everything for backup and HA sync, secrets included.
    pub fn export(&self) -> AcmeBackup {
        self.snapshot()
    }

    /// Replace config from a restore or HA merge. Status stays local.
    pub fn import(&self, data: AcmeBackup) -> Result<(), String> {
        if self.snapshot() == data {
            return Ok(());
        }
        self.change(|stored| {
            let keep: HashSet<&str> = data.orders.iter().map(|o| o.id.as_str()).collect();
            stored.status.retain(|id, _| keep.contains(id.as_str()));
            stored
                .account_status
                .retain(|ca, _| data.settings.accounts.contains_key(ca));
            stored.data = data;
            Ok(())
        })
        .map_err(|(_, message)| message)
    }

    /// Run the loop now.
    fn nudge(&self) {
        let (lock, cvar) = &self.wake;
        *lock.lock().unwrap_or_else(PoisonError::into_inner) = true;
        cvar.notify_all();
    }

    fn wait(&self, timeout: Duration) {
        let (lock, cvar) = &self.wake;
        let mut woken = lock.lock().unwrap_or_else(PoisonError::into_inner);
        if !*woken {
            woken = cvar
                .wait_timeout(woken, timeout)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        *woken = false;
    }
}

impl PartialEq for AcmeBackup {
    fn eq(&self, other: &Self) -> bool {
        self.settings == other.settings
            && self.providers == other.providers
            && self.orders == other.orders
    }
}

fn write_sealed(path: &FsPath, sealer: &Sealer, stored: &Stored) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let plain = Zeroizing::new(serde_json::to_vec(stored).map_err(std::io::Error::other)?);
    let sealed = sealer.seal(PURPOSE, &plain);
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(&sealed)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

fn new_id() -> String {
    let mut bytes = [0u8; 6];
    let _ = getrandom::fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// Renewal
// ---------------------------------------------------------------------------

/// Cluster without a designated primary: no node orders, else all would.
fn needs_primary(state: &AppState) -> bool {
    let role = super::cluster_role(state);
    role.primary_node_id.is_none() && state.ha.enabled() && !state.ha.peers().is_empty()
}

/// This node orders and renews.
fn may_order(state: &AppState) -> bool {
    super::cluster_role(state).is_primary && !needs_primary(state)
}

/// Start the renewal thread. Idle unless the module is on and this node is
/// the primary.
pub(crate) fn spawn_renewer(state: AppState) {
    super::liveness::spawn_supervised("justacme", None, move || {
        std::thread::sleep(Duration::from_secs(30));
        move || {
            let service = state.acme.clone();
            if service.enabled() && may_order(&state) && state.certs.is_some() {
                for order in service.snapshot().orders {
                    if due(&state, &order) {
                        run_order(&state, &order.id);
                    }
                }
            }
            service.wait(CHECK_EVERY);
        }
    });
}

/// Whether an order needs a (new) certificate now.
fn due(state: &AppState, order: &AcmeOrder) -> bool {
    let service = &state.acme;
    let forced = service
        .forced
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(&order.id);
    if forced {
        return true;
    }
    if service.status_of(&order.id).next_try_ms > now_ms() {
        return false;
    }
    let Some(store) = &state.certs else {
        return false;
    };
    let Some(info) = order.cert_id.as_deref().and_then(|id| store.info(id)) else {
        return true;
    };
    let remaining = info.not_after_ms - now_ms() as i64;
    // Short-lived certificates renew at a third of their lifetime.
    let lifetime = info.not_after_ms - info.not_before_ms;
    let window = (RENEW_DAYS * MS_PER_DAY).min(lifetime / 3);
    if order.auto_renew && remaining < window {
        return true;
    }
    let mut have: Vec<String> = info.sans.iter().map(|s| s.to_ascii_lowercase()).collect();
    let mut want = order.domains.clone();
    have.sort();
    want.sort();
    have != want
}

fn run_order(state: &AppState, id: &str) {
    let service = state.acme.clone();
    service
        .forced
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(id);
    let data = service.snapshot();
    let Some(order) = data.orders.iter().find(|o| o.id == id).cloned() else {
        return;
    };
    {
        let mut running = service
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if running.contains_key(id) {
            return;
        }
        running.insert(id.to_owned(), "account");
    }
    let started = now_ms();
    let result = issue_order(state, &data, &order);
    // Edited or removed while running: the result is stale.
    let unchanged = |stored: &Stored| {
        stored.data.orders.iter().any(|o| {
            o.id == order.id
                && o.domains == order.domains
                && o.ca == order.ca
                && o.provider_id == order.provider_id
        })
    };
    service
        .running
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(id);

    match result {
        Ok(cert_id) => {
            if let Some(reload) = &state.cert_reload {
                reload();
            }
            let _ = service.change(|stored| {
                if !unchanged(stored) {
                    return Ok(());
                }
                if let Some(o) = stored.data.orders.iter_mut().find(|o| o.id == order.id) {
                    o.cert_id = Some(cert_id.clone());
                }
                stored.status.insert(
                    order.id.clone(),
                    OrderStatus {
                        last_attempt_ms: started,
                        last_success_ms: now_ms(),
                        next_try_ms: now_ms().saturating_add(SETTLE_MS),
                        ..OrderStatus::default()
                    },
                );
                Ok(())
            });
            // Order now points at its certificate.
            state.port.reload_certs();
            info!(order = %order.name, "JustACME: certificate stored");
            justdns_journal::ok(justdns_journal::Area::Tls, "acme-issued")
                .detail(format!("{} ({})", order.name, order.domains.join(", ")))
                .record();
        }
        Err(message) => {
            warn!(order = %order.name, %message, "JustACME: order failed");
            justdns_journal::fail(justdns_journal::Area::Tls, "acme-failed")
                .detail(format!("{}: {message}", order.name))
                .record();
            let mut failures = 0;
            let _ = service.change(|stored| {
                if !unchanged(stored) {
                    return Ok(());
                }
                let status = stored.status.entry(order.id.clone()).or_default();
                status.failures = status.failures.saturating_add(1);
                status.last_attempt_ms = started;
                status.last_error = Some(message.clone());
                let backoff = RETRY_BASE_MS
                    .saturating_mul(1u64 << status.failures.saturating_sub(1).min(5))
                    .min(RETRY_MAX_MS);
                status.next_try_ms = now_ms().saturating_add(backoff);
                failures = status.failures;
                Ok(())
            });
            if failures == 1 {
                notify_failure(state, &order.name, &message);
            }
        }
    }
}

fn notify_failure(state: &AppState, name: &str, message: &str) {
    let settings = state.config.get();
    let cfg = settings.notifications;
    if !cfg.enabled || !cfg.on_cert_expiry {
        return;
    }
    let title = "JustDNS: certificate renewal failed";
    let body = format!(
        "[{}] JustACME could not renew \"{name}\": {message}",
        settings.instance_name
    );
    let started = std::time::Instant::now();
    let result = super::notify::send(&cfg, "acme_failed", title, &body);
    super::notify::journal_send(&cfg, title, &result, started);
}

fn issue_order(state: &AppState, data: &AcmeBackup, order: &AcmeOrder) -> Result<String, String> {
    let service = &state.acme;
    let store = state.certs.clone().ok_or("no certificate store")?;
    let provider = data
        .providers
        .iter()
        .find(|p| p.id == order.provider_id)
        .ok_or("DNS provider was removed")?;
    let account = account_key(service, order.ca)?;
    let eab = eab_for(data, order.ca)?;
    let progress = |step: &str| {
        let step: &'static str = match step {
            "account" => "account",
            "order" => "order",
            "dns" => "dns",
            "propagation" => "propagation",
            "validate" => "validate",
            "finalize" => "finalize",
            _ => "download",
        };
        service
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(order.id.clone(), step);
    };
    let issued = justdns_acme::issue(IssueRequest {
        ca: order.ca,
        domains: &order.domains,
        account: &account,
        contact: Some(data.settings.email.as_str()),
        eab,
        provider: ProviderAccess {
            kind: provider.kind,
            settings: &provider.settings,
            secret: &provider.secret,
        },
        progress: &progress,
    })
    .map_err(|e| e.to_string())?;
    note_account(service, order.ca, Ok(&issued.account_url));
    let key_pem = Zeroizing::new(issued.key_pem);
    store
        .store_acme(
            order.cert_id.as_deref(),
            &order.name,
            &issued.cert_pem,
            &key_pem,
        )
        .map_err(|e| format!("certificate store: {e}"))
}

/// EAB-Daten fuer `ca` (nur ZeroSSL).
fn eab_for(data: &AcmeBackup, ca: Ca) -> Result<Option<Eab<'_>>, String> {
    if ca != Ca::ZeroSsl {
        return Ok(None);
    }
    if data.settings.zerossl_kid.trim().is_empty() || data.settings.zerossl_hmac.is_empty() {
        return Err("ZeroSSL needs EAB credentials".into());
    }
    Ok(Some(Eab {
        kid: data.settings.zerossl_kid.trim(),
        hmac: &data.settings.zerossl_hmac,
    }))
}

/// Ergebnis einer Kontoanmeldung merken.
fn note_account(service: &AcmeService, ca: Ca, result: Result<&str, &str>) {
    let now = now_ms();
    let _ = service.change(|stored| {
        // EAB inzwischen geaendert (Schluessel weg): altes Ergebnis verwerfen.
        if !stored.data.settings.accounts.contains_key(ca.key()) {
            return Ok(());
        }
        let status = stored
            .account_status
            .entry(ca.key().to_owned())
            .or_default();
        status.checked_ms = now;
        match result {
            Ok(url) => {
                if status.url != url || status.registered_ms == 0 {
                    status.registered_ms = now;
                }
                status.url = url.to_owned();
                status.last_error = None;
            }
            Err(message) => status.last_error = Some(message.to_owned()),
        }
        Ok(())
    });
}

/// The stored account key for `ca`, created and saved on first use.
fn account_key(service: &AcmeService, ca: Ca) -> Result<AccountKey, String> {
    let stored = service.snapshot().settings.accounts.get(ca.key()).cloned();
    if let Some(encoded) = stored {
        let der = Zeroizing::new(B64.decode(encoded).map_err(|_| "account key unreadable")?);
        return AccountKey::from_pkcs8(&der).map_err(|e| e.to_string());
    }
    let key = AccountKey::generate().map_err(|e| e.to_string())?;
    let encoded = B64.encode(key.pkcs8());
    service
        .change(|stored| {
            stored
                .data
                .settings
                .accounts
                .entry(ca.key().to_owned())
                .or_insert(encoded);
            Ok(())
        })
        .map_err(|(_, m)| m)?;
    // Re-read: a concurrent writer may have stored one first.
    let encoded = service
        .snapshot()
        .settings
        .accounts
        .get(ca.key())
        .cloned()
        .ok_or("account key missing")?;
    let der = Zeroizing::new(B64.decode(encoded).map_err(|_| "account key unreadable")?);
    AccountKey::from_pkcs8(&der).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Dashboard API
// ---------------------------------------------------------------------------

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": message.into() }))).into_response()
}

fn api(result: Result<impl Serialize, AcmeApiError>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err((status, message)) => error(status, message),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProviderView {
    id: String,
    name: String,
    kind: ProviderKind,
    settings: ProviderSettings,
    secret_set: bool,
    /// Orders using it.
    used_by: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CertView {
    id: String,
    not_after_ms: i64,
    sans: Vec<String>,
    expired: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OrderView {
    id: String,
    name: String,
    domains: Vec<String>,
    ca: Ca,
    provider_id: String,
    auto_renew: bool,
    cert: Option<CertView>,
    /// Current step while running.
    step: Option<&'static str>,
    #[serde(flatten)]
    status: OrderStatus,
}

/// Konto je CA fuer die Statuskarte.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountView {
    ca: Ca,
    /// Kontoschluessel vorhanden.
    key_set: bool,
    /// ZeroSSL: EAB-Daten gespeichert; sonst immer true.
    credentials_set: bool,
    /// Ausgestellte Zertifikate dieser CA.
    certs: usize,
    /// Auftraege dieser CA.
    orders: usize,
    #[serde(flatten)]
    status: AccountStatus,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AcmeView {
    enabled: bool,
    is_primary: bool,
    needs_primary: bool,
    certs_available: bool,
    renew_days: i64,
    max_domains: usize,
    email: String,
    zerossl_kid: String,
    zerossl_hmac_set: bool,
    accounts: Vec<AccountView>,
    providers: Vec<ProviderView>,
    orders: Vec<OrderView>,
}

fn view(state: &AppState) -> AcmeView {
    let service = &state.acme;
    let data = service.snapshot();
    let (status, account_status) = {
        let stored = service.state.read().unwrap_or_else(PoisonError::into_inner);
        (stored.status.clone(), stored.account_status.clone())
    };
    let accounts = [Ca::LetsEncrypt, Ca::ZeroSsl, Ca::LetsEncryptStaging]
        .into_iter()
        .filter(|ca| {
            *ca != Ca::LetsEncryptStaging
                || data.orders.iter().any(|o| o.ca == *ca)
                || data.settings.accounts.contains_key(ca.key())
        })
        .map(|ca| AccountView {
            ca,
            key_set: data.settings.accounts.contains_key(ca.key()),
            credentials_set: ca != Ca::ZeroSsl
                || (!data.settings.zerossl_kid.is_empty()
                    && !data.settings.zerossl_hmac.is_empty()),
            certs: data
                .orders
                .iter()
                .filter(|o| o.ca == ca && o.cert_id.is_some())
                .count(),
            orders: data.orders.iter().filter(|o| o.ca == ca).count(),
            status: account_status.get(ca.key()).cloned().unwrap_or_default(),
        })
        .collect();
    let running = service
        .running
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let forced = service
        .forced
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let providers = data
        .providers
        .iter()
        .map(|p| ProviderView {
            id: p.id.clone(),
            name: p.name.clone(),
            kind: p.kind,
            settings: p.settings.clone(),
            secret_set: !p.secret.is_empty(),
            used_by: data.orders.iter().filter(|o| o.provider_id == p.id).count(),
        })
        .collect();
    let orders = data
        .orders
        .iter()
        .map(|o| {
            let cert = o
                .cert_id
                .as_deref()
                .and_then(|id| state.certs.as_ref().and_then(|s| s.info(id)))
                .map(|info| CertView {
                    id: info.id,
                    not_after_ms: info.not_after_ms,
                    sans: info.sans,
                    expired: info.expired,
                });
            OrderView {
                id: o.id.clone(),
                name: o.name.clone(),
                domains: o.domains.clone(),
                ca: o.ca,
                provider_id: o.provider_id.clone(),
                auto_renew: o.auto_renew,
                cert,
                step: running
                    .get(&o.id)
                    .copied()
                    .or_else(|| forced.contains(&o.id).then_some("queued")),
                status: status.get(&o.id).cloned().unwrap_or_default(),
            }
        })
        .collect();
    AcmeView {
        enabled: service.enabled(),
        is_primary: may_order(state),
        needs_primary: needs_primary(state),
        certs_available: state.certs.is_some(),
        renew_days: RENEW_DAYS,
        max_domains: MAX_DOMAINS,
        email: data.settings.email,
        zerossl_kid: data.settings.zerossl_kid,
        zerossl_hmac_set: !data.settings.zerossl_hmac.is_empty(),
        accounts,
        providers,
        orders,
    }
}

pub(crate) async fn get_view(State(state): State<AppState>) -> Json<AcmeView> {
    Json(view(&state))
}

fn require_on(state: &AppState) -> Result<(), AcmeApiError> {
    if state.acme.enabled() {
        Ok(())
    } else {
        Err((StatusCode::CONFLICT, "JustACME is off".to_owned()))
    }
}

fn clean_name(raw: &str) -> Result<String, AcmeApiError> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(bad("name must be 1 to 64 characters"));
    }
    Ok(name.to_owned())
}

/// Secret update: absent = keep, empty = clear.
fn next_secret(current: &str, incoming: Option<String>) -> Result<String, AcmeApiError> {
    match incoming {
        None => Ok(current.to_owned()),
        Some(value) => {
            let value = value.trim().to_owned();
            if value.len() > MAX_SECRET || value.chars().any(char::is_control) {
                return Err(bad("secret is too long or contains control characters"));
            }
            Ok(value)
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettingsBody {
    #[serde(default)]
    email: String,
    #[serde(default)]
    zerossl_kid: String,
    #[serde(default)]
    zerossl_hmac: Option<String>,
}

fn valid_email(email: &str) -> bool {
    if email.is_empty() {
        return true;
    }
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && email.len() <= 254
        && !email
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == ',')
        && clean_domain(domain).is_ok()
}

pub(crate) async fn put_settings(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<SettingsBody>,
) -> Response {
    let result = (|| -> Result<AcmeView, AcmeApiError> {
        require_on(&state)?;
        let email = body.email.trim().to_owned();
        if !valid_email(&email) {
            return Err(bad("invalid e-mail address"));
        }
        let kid = body.zerossl_kid.trim().to_owned();
        if kid.len() > 256 || kid.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(bad("invalid EAB key id"));
        }
        state.acme.change(|stored| {
            let settings = &mut stored.data.settings;
            let hmac = next_secret(&settings.zerossl_hmac, body.zerossl_hmac)?;
            if !hmac.is_empty() && justdns_acme_b64_ok(&hmac).is_none() {
                return Err(bad("EAB HMAC key is not valid base64"));
            }
            // Neue EAB-Daten: neues ZeroSSL-Konto, alter Schluessel ist ans alte gebunden.
            if settings.zerossl_kid != kid || settings.zerossl_hmac != hmac {
                settings.accounts.remove(Ca::ZeroSsl.key());
                stored.account_status.remove(Ca::ZeroSsl.key());
            }
            let settings = &mut stored.data.settings;
            settings.email = email;
            settings.zerossl_kid = kid;
            settings.zerossl_hmac = hmac;
            Ok(())
        })?;
        record(
            &state,
            AuditEntry::success(&identity.username, "acme.settings"),
        );
        Ok(view(&state))
    })();
    api(result)
}

fn justdns_acme_b64_ok(value: &str) -> Option<()> {
    let cleaned: String = value
        .trim_end_matches('=')
        .chars()
        .map(|c| match c {
            '+' => '-',
            '/' => '_',
            other => other,
        })
        .collect();
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(cleaned)
        .ok()
        .filter(|b| !b.is_empty())
        .map(|_| ())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderBody {
    name: String,
    kind: ProviderKind,
    #[serde(default)]
    settings: ProviderSettings,
    /// Absent = keep (update), required on create.
    #[serde(default)]
    secret: Option<String>,
}

fn clean_provider(
    body: ProviderBody,
    id: String,
    current_secret: &str,
) -> Result<AcmeProvider, AcmeApiError> {
    let name = clean_name(&body.name)?;
    let mut settings = body.settings;
    if body.kind == ProviderKind::Rfc2136 {
        settings.server = settings.server.trim().to_owned();
        settings.zone = settings
            .zone
            .trim()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        settings.key_name = settings.key_name.trim().to_owned();
    } else {
        settings = ProviderSettings::default();
    }
    validate_provider(body.kind, &settings).map_err(|e| bad(e.to_string()))?;
    if body.kind == ProviderKind::Rfc2136 && clean_domain(&settings.zone).is_err() {
        return Err(bad("RFC 2136 needs a valid zone"));
    }
    let secret = next_secret(current_secret, body.secret)?;
    if secret.is_empty() {
        return Err(bad("API token or TSIG key is required"));
    }
    if body.kind == ProviderKind::Rfc2136 && justdns_acme_b64_ok(&secret).is_none() {
        return Err(bad("TSIG key must be base64"));
    }
    Ok(AcmeProvider {
        id,
        name,
        kind: body.kind,
        settings,
        secret,
    })
}

pub(crate) async fn create_provider(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<ProviderBody>,
) -> Response {
    let result = (|| -> Result<AcmeView, AcmeApiError> {
        require_on(&state)?;
        let provider = clean_provider(body, new_id(), "")?;
        let name = provider.name.clone();
        state.acme.change(|stored| {
            if stored.data.providers.len() >= MAX_PROVIDERS {
                return Err(bad(format!("at most {MAX_PROVIDERS} providers")));
            }
            stored.data.providers.push(provider);
            Ok(())
        })?;
        record(
            &state,
            AuditEntry::success(&identity.username, "acme.provider.create").target(&name),
        );
        Ok(view(&state))
    })();
    api(result)
}

pub(crate) async fn update_provider(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<ProviderBody>,
) -> Response {
    let result = (|| -> Result<AcmeView, AcmeApiError> {
        require_on(&state)?;
        let name = state.acme.change(|stored| {
            let slot = stored
                .data
                .providers
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or((StatusCode::NOT_FOUND, "unknown provider".to_owned()))?;
            let next = clean_provider(body, id.clone(), &slot.secret)?;
            let name = next.name.clone();
            *slot = next;
            Ok(name)
        })?;
        record(
            &state,
            AuditEntry::success(&identity.username, "acme.provider.update").target(&name),
        );
        Ok(view(&state))
    })();
    api(result)
}

pub(crate) async fn delete_provider(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
) -> Response {
    let result = (|| -> Result<AcmeView, AcmeApiError> {
        require_on(&state)?;
        let name = state.acme.change(|stored| {
            if stored.data.orders.iter().any(|o| o.provider_id == id) {
                return Err((
                    StatusCode::CONFLICT,
                    "provider is used by a certificate".to_owned(),
                ));
            }
            let index = stored
                .data
                .providers
                .iter()
                .position(|p| p.id == id)
                .ok_or((StatusCode::NOT_FOUND, "unknown provider".to_owned()))?;
            Ok(stored.data.providers.remove(index).name)
        })?;
        record(
            &state,
            AuditEntry::success(&identity.username, "acme.provider.delete").target(&name),
        );
        Ok(view(&state))
    })();
    api(result)
}

#[derive(Deserialize)]
pub(crate) struct TestBody {
    domain: String,
}

#[derive(Serialize)]
struct TestView {
    zone: String,
}

/// `POST /api/acme/providers/{id}/test`: find the zone with the stored token.
pub(crate) async fn test_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<TestBody>,
) -> Response {
    if let Err((status, message)) = require_on(&state) {
        return error(status, message);
    }
    let domain = match clean_domain(&body.domain) {
        Ok(domain) => domain.trim_start_matches("*.").to_owned(),
        Err(e) => return error(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()),
    };
    let Some(provider) = state
        .acme
        .snapshot()
        .providers
        .into_iter()
        .find(|p| p.id == id)
    else {
        return error(StatusCode::NOT_FOUND, "unknown provider");
    };
    let found = tokio::task::spawn_blocking(move || {
        let access = ProviderAccess {
            kind: provider.kind,
            settings: &provider.settings,
            secret: &provider.secret,
        };
        find_zone(&Http::new(), &access, &format!("_acme-challenge.{domain}"))
    })
    .await;
    match found {
        Ok(Ok(zone)) => Json(TestView { zone }).into_response(),
        Ok(Err(e)) => error(StatusCode::BAD_GATEWAY, e.to_string()),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "test failed"),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OrderBody {
    name: String,
    domains: Vec<String>,
    #[serde(default)]
    ca: Ca,
    provider_id: String,
    /// Absent = keep (update), on for new orders.
    #[serde(default)]
    auto_renew: Option<bool>,
}

fn clean_order(
    body: OrderBody,
    data: &AcmeBackup,
    id: String,
    keep: Option<&AcmeOrder>,
) -> Result<AcmeOrder, AcmeApiError> {
    let name = clean_name(&body.name)?;
    let domains = clean_domains(&body.domains).map_err(|e| bad(e.to_string()))?;
    if !data.providers.iter().any(|p| p.id == body.provider_id) {
        return Err(bad("unknown DNS provider"));
    }
    if body.ca == Ca::ZeroSsl
        && (data.settings.zerossl_kid.is_empty() || data.settings.zerossl_hmac.is_empty())
    {
        return Err(bad("ZeroSSL needs EAB credentials under account settings"));
    }
    Ok(AcmeOrder {
        id,
        name,
        domains,
        ca: body.ca,
        provider_id: body.provider_id,
        // A new CA means a new certificate entry.
        cert_id: keep
            .filter(|k| k.ca == body.ca)
            .and_then(|k| k.cert_id.clone()),
        created_ms: keep.map_or_else(now_ms, |k| k.created_ms),
        auto_renew: body
            .auto_renew
            .unwrap_or_else(|| keep.is_none_or(|k| k.auto_renew)),
    })
}

pub(crate) async fn create_order(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<OrderBody>,
) -> Response {
    if state.acme.enabled()
        && let Err((status, message)) = check_zones(&state, &body.provider_id, &body.domains).await
    {
        return error(status, message);
    }
    let result = (|| -> Result<AcmeView, AcmeApiError> {
        require_on(&state)?;
        let name = state.acme.change(|stored| {
            if stored.data.orders.len() >= MAX_ORDERS {
                return Err(bad(format!("at most {MAX_ORDERS} certificates")));
            }
            let order = clean_order(body, &stored.data, new_id(), None)?;
            let name = order.name.clone();
            stored.data.orders.push(order);
            Ok(name)
        })?;
        state.acme.nudge();
        record(
            &state,
            AuditEntry::success(&identity.username, "acme.order.create").target(&name),
        );
        Ok(view(&state))
    })();
    api(result)
}

pub(crate) async fn update_order(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<OrderBody>,
) -> Response {
    let changed = state
        .acme
        .snapshot()
        .orders
        .iter()
        .find(|o| o.id == id)
        .is_some_and(|o| o.domains != body.domains || o.provider_id != body.provider_id);
    if changed
        && state.acme.enabled()
        && let Err((status, message)) = check_zones(&state, &body.provider_id, &body.domains).await
    {
        return error(status, message);
    }
    let result = (|| -> Result<AcmeView, AcmeApiError> {
        require_on(&state)?;
        let name = state.acme.change(|stored| {
            let index = stored
                .data
                .orders
                .iter()
                .position(|o| o.id == id)
                .ok_or((StatusCode::NOT_FOUND, "unknown certificate".to_owned()))?;
            let current = stored.data.orders[index].clone();
            let next = clean_order(body, &stored.data, id.clone(), Some(&current))?;
            let name = next.name.clone();
            if next.domains != current.domains
                || next.ca != current.ca
                || next.provider_id != current.provider_id
            {
                // Changed request: try again right away.
                stored.status.remove(&id);
            }
            stored.data.orders[index] = next;
            Ok(name)
        })?;
        state.acme.nudge();
        record(
            &state,
            AuditEntry::success(&identity.username, "acme.order.update").target(&name),
        );
        Ok(view(&state))
    })();
    api(result)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct DeleteQuery {
    /// Delete even when the CA cannot be reached (no revocation).
    force: bool,
}

impl DeleteQuery {
    pub(crate) fn force(&self) -> bool {
        self.force
    }
}

/// `DELETE /api/acme/orders/{id}`: revoke at the CA, then remove the order
/// and its certificate. A failed revocation stops the delete unless `force`.
pub(crate) async fn delete_order(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Query(query): Query<DeleteQuery>,
) -> Response {
    let checked = (|| -> Result<Option<(AcmeOrder, String)>, AcmeApiError> {
        require_on(&state)?;
        let order = state
            .acme
            .snapshot()
            .orders
            .into_iter()
            .find(|o| o.id == id)
            .ok_or((StatusCode::NOT_FOUND, "unknown certificate".to_owned()))?;
        // A renewal finishing later would store a fresh, unrevoked certificate.
        if state
            .acme
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&id)
        {
            return Err((
                StatusCode::CONFLICT,
                "certificate is being fetched right now, try again shortly".to_owned(),
            ));
        }
        let mut users = super::cert_link_users(&state, |link| {
            link.acme_order_id.as_deref() == Some(id.as_str())
        });
        let cert = order
            .cert_id
            .clone()
            .filter(|cert| state.certs.as_ref().is_some_and(|s| s.exists(cert)));
        if let (Some(cert), Some(store)) = (&cert, &state.certs) {
            // The certificate goes too: nothing may still select it.
            users.extend(super::cert_usage(
                &state.config.get(),
                cert,
                store.default_id().as_deref(),
            ));
            users.extend(super::cert_link_users(&state, |link| {
                link.cert_id.as_deref() == Some(cert.as_str())
            }));
        }
        if !users.is_empty() {
            return Err((
                StatusCode::CONFLICT,
                format!("certificate is linked to {}", users.join(", ")),
            ));
        }
        // Never revoke what cannot be removed afterwards.
        if cert.is_some() && state.certs.as_ref().is_some_and(|s| s.list().len() <= 1) {
            return Err((
                StatusCode::CONFLICT,
                "cannot remove the last certificate".to_owned(),
            ));
        }
        Ok(cert.map(|cert| (order, cert)))
    })();
    let issued = match checked {
        Ok(issued) => issued,
        Err((status, message)) => return error(status, message),
    };

    // Revoke first: a certificate that is gone here must be gone at the CA.
    let mut revoked = "none";
    if let Some((order, cert)) = &issued {
        let store = state.certs.clone();
        let pair = store.as_ref().and_then(|s| s.pair(cert));
        let expired = store
            .as_ref()
            .and_then(|s| s.info(cert))
            .is_some_and(|info| info.expired);
        if let Some((cert_pem, key_pem)) = pair.filter(|_| !expired) {
            let ca = order.ca;
            let key_pem = Zeroizing::new(key_pem);
            let for_task = state.clone();
            let outcome = tokio::task::spawn_blocking(move || {
                let service = &for_task.acme;
                let data = service.snapshot();
                // Ordering account (reason cessationOfOperation), never a new key.
                let account = data.settings.accounts.get(ca.key()).and_then(|encoded| {
                    let der = Zeroizing::new(B64.decode(encoded).ok()?);
                    AccountKey::from_pkcs8(&der).ok()
                });
                let result = match (account, eab_for(&data, ca)) {
                    (Some(account), Ok(eab)) => justdns_acme::revoke_as_account(
                        ca,
                        &account,
                        Some(data.settings.email.as_str()),
                        eab,
                        &cert_pem,
                        &key_pem,
                    ),
                    _ => justdns_acme::revoke(ca, &cert_pem, &key_pem),
                };
                result.map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|_| Err("revocation task failed".to_owned()));
            match outcome {
                Ok(()) => revoked = "revoked",
                Err(message) if query.force => {
                    warn!(order = %order.name, %message, "JustACME: deleted without revocation");
                    revoked = "not revoked";
                }
                Err(message) => {
                    return error(
                        StatusCode::BAD_GATEWAY,
                        format!("revocation failed: {message}"),
                    );
                }
            }
        } else {
            revoked = "expired";
        }
    }

    let result = (|| -> Result<AcmeView, AcmeApiError> {
        let name = state.acme.change(|stored| {
            let index = stored
                .data
                .orders
                .iter()
                .position(|o| o.id == id)
                .ok_or((StatusCode::NOT_FOUND, "unknown certificate".to_owned()))?;
            stored.status.remove(&id);
            Ok(stored.data.orders.remove(index).name)
        })?;
        state
            .acme
            .forced
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        if let (Some((_, cert)), Some(store)) = (&issued, &state.certs) {
            if let Err(e) = store.delete(cert) {
                warn!(%cert, error = %e, "JustACME: certificate kept");
            }
            if let Some(reload) = &state.cert_reload {
                reload();
            }
            state.port.reload_certs();
        }
        record(
            &state,
            AuditEntry::success(&identity.username, "acme.order.delete")
                .target(&name)
                .detail(revoked),
        );
        Ok(view(&state))
    })();
    api(result)
}

/// `POST /api/acme/accounts/{ca}/check`: Konto bei der CA anlegen oder pruefen.
pub(crate) async fn check_account(
    State(state): State<AppState>,
    identity: Identity,
    Path(ca): Path<String>,
) -> Response {
    if let Err((status, message)) = require_on(&state) {
        return error(status, message);
    }
    if !may_order(&state) {
        return error(
            StatusCode::CONFLICT,
            "only the primary node talks to the CA",
        );
    }
    let Some(ca) = Ca::ALL.into_iter().find(|c| c.key() == ca) else {
        return error(StatusCode::NOT_FOUND, "unknown CA");
    };
    let for_task = state.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        let service = &for_task.acme;
        let data = service.snapshot();
        let result = eab_for(&data, ca).and_then(|eab| {
            let key = account_key(service, ca)?;
            let contact = Some(data.settings.email.as_str());
            justdns_acme::register(ca, &key, contact, eab).map_err(|e| e.to_string())
        });
        match &result {
            Ok(url) => note_account(service, ca, Ok(url)),
            Err(message) => note_account(service, ca, Err(message)),
        }
        result
    })
    .await;
    let entry = match &outcome {
        Ok(Ok(_)) => AuditEntry::success(&identity.username, "acme.account.check"),
        Ok(Err(message)) => AuditEntry::failure(&identity.username, "acme.account.check")
            .detail(message.chars().take(200).collect::<String>()),
        Err(_) => AuditEntry::failure(&identity.username, "acme.account.check"),
    };
    record(&state, entry.target(ca.key()));
    if outcome.is_err() {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "check failed");
    }
    Json(view(&state)).into_response()
}

/// Namen liegen in einer Zone des Anbieters? Nur "keine Zone" blockiert,
/// Netzfehler nicht (Anbieter kurz weg).
async fn check_zones(
    state: &AppState,
    provider_id: &str,
    domains: &[String],
) -> Result<(), AcmeApiError> {
    let Some(provider) = state
        .acme
        .snapshot()
        .providers
        .into_iter()
        .find(|p| p.id == provider_id)
    else {
        return Ok(());
    };
    let mut names: Vec<String> = domains
        .iter()
        .filter_map(|d| clean_domain(d).ok())
        .map(|d| d.trim_start_matches("*.").to_owned())
        .collect();
    names.sort_unstable();
    names.dedup();
    tokio::task::spawn_blocking(move || {
        let http = Http::with_timeout(Duration::from_secs(10));
        let access = ProviderAccess {
            kind: provider.kind,
            settings: &provider.settings,
            secret: &provider.secret,
        };
        for name in names {
            match find_zone(&http, &access, &format!("_acme-challenge.{name}")) {
                Err(AcmeError::NoZone(_)) => {
                    return Err(bad(format!(
                        "{name} is not in any zone of DNS provider \"{}\". Check the name for typos.",
                        provider.name
                    )));
                }
                Err(e) => {
                    // Anbieter nicht erreichbar: nicht blockieren, nicht weiter warten.
                    warn!(%name, error = %e, "JustACME: zone check skipped");
                    break;
                }
                Ok(_) => {}
            }
        }
        Ok(())
    })
    .await
    .map_err(internal)?
}

/// `POST /api/acme/orders/{id}/issue`: order or renew now.
pub(crate) async fn issue_now(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
) -> Response {
    let result = (|| -> Result<AcmeView, AcmeApiError> {
        require_on(&state)?;
        if state.certs.is_none() {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "certificate store unavailable".to_owned(),
            ));
        }
        let order = state
            .acme
            .snapshot()
            .orders
            .into_iter()
            .find(|o| o.id == id)
            .ok_or((StatusCode::NOT_FOUND, "unknown certificate".to_owned()))?;
        state
            .acme
            .forced
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone());
        state.acme.nudge();
        record(
            &state,
            AuditEntry::success(&identity.username, "acme.order.issue").target(&order.name),
        );
        Ok(view(&state))
    })();
    api(result)
}

// ---------------------------------------------------------------------------
// Certificates for rewrites and zone entries
// ---------------------------------------------------------------------------

/// Suffixes no public CA issues for.
const LOCAL_SUFFIXES: &[&str] = &[
    "lan",
    "local",
    "home",
    "internal",
    "intranet",
    "corp",
    "private",
    "localdomain",
    "localhost",
    "test",
    "invalid",
    "example",
    "arpa",
    "justdns",
];

/// Whether a public CA can issue for `name`.
pub(crate) fn public_name(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    let tld = name.rsplit('.').next().unwrap_or_default();
    let fritz = name == "fritz.box" || name.ends_with(".fritz.box");
    clean_domain(&name).is_ok() && !LOCAL_SUFFIXES.contains(&tld) && !fritz
}

/// Whether certificate name `pattern` covers `name` (one-label wildcards).
pub(crate) fn covers(pattern: &str, name: &str) -> bool {
    let pattern = pattern.trim_end_matches('.').to_ascii_lowercase();
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    if pattern == name {
        return true;
    }
    match (pattern.strip_prefix("*."), name.split_once('.')) {
        (Some(base), Some((first, rest))) => first != "*" && rest == base,
        _ => false,
    }
}

/// Whether the order with `id` exists.
pub(crate) fn has_order(service: &AcmeService, id: &str) -> bool {
    service.snapshot().orders.iter().any(|o| o.id == id)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OptionCert {
    id: String,
    name: String,
    kind: justdns_dns::cert_store::CertKind,
    sans: Vec<String>,
    not_after_ms: i64,
    expired: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OptionOrder {
    id: String,
    name: String,
    domains: Vec<String>,
    /// Issued certificate.
    cert: Option<CertView>,
    step: Option<&'static str>,
    last_error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OptionProvider {
    id: String,
    name: String,
    kind: ProviderKind,
}

/// What the certificate picker of the rewrite and zone dialogs needs.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CertOptions {
    /// Stored certificates not managed by an order.
    certs: Vec<OptionCert>,
    orders: Vec<OptionOrder>,
    /// Caller may request a new certificate here.
    can_request: bool,
    /// Providers with a token, only with `can_request`.
    providers: Vec<OptionProvider>,
}

/// `GET /api/cert-options`
pub(crate) async fn get_cert_options(
    State(state): State<AppState>,
    identity: Identity,
) -> Json<CertOptions> {
    let admin = identity.role.at_least(justdns_auth::Role::Admin);
    let service = &state.acme;
    let data = service.snapshot();
    let store = state.certs.as_ref();
    let managed: HashSet<String> = data
        .orders
        .iter()
        .filter_map(|o| o.cert_id.clone())
        .collect();
    let certs = store
        .map(|s| s.list())
        .unwrap_or_default()
        .into_iter()
        .filter(|info| !managed.contains(&info.id))
        .map(|info| OptionCert {
            id: info.id,
            name: info.name,
            kind: info.kind,
            sans: info.sans,
            not_after_ms: info.not_after_ms,
            expired: info.expired,
        })
        .collect();
    let running = service
        .running
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let status = service
        .state
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .status
        .clone();
    let orders = data
        .orders
        .iter()
        .map(|o| OptionOrder {
            id: o.id.clone(),
            name: o.name.clone(),
            domains: o.domains.clone(),
            cert: o
                .cert_id
                .as_deref()
                .and_then(|id| store.and_then(|s| s.info(id)))
                .map(|info| CertView {
                    id: info.id,
                    not_after_ms: info.not_after_ms,
                    sans: info.sans,
                    expired: info.expired,
                }),
            step: running.get(&o.id).copied(),
            // Provider error text: admins only.
            last_error: admin
                .then(|| status.get(&o.id).and_then(|s| s.last_error.clone()))
                .flatten(),
        })
        .collect();
    let can_request = admin
        && service.enabled()
        && store.is_some()
        && data.providers.iter().any(|p| !p.secret.is_empty());
    let providers = if can_request {
        data.providers
            .iter()
            .filter(|p| !p.secret.is_empty())
            .map(|p| OptionProvider {
                id: p.id.clone(),
                name: p.name.clone(),
                kind: p.kind,
            })
            .collect()
    } else {
        Vec::new()
    };
    Json(CertOptions {
        certs,
        orders,
        can_request,
        providers,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RequestBody {
    domains: Vec<String>,
    #[serde(default)]
    provider_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RequestResult {
    order_id: String,
    /// An existing order already covers the names.
    reused: bool,
}

/// Order to reuse: covers all names, trusted CA, renews, matching provider.
fn reusable(data: &AcmeBackup, domains: &[String], provider: Option<&str>) -> Option<String> {
    data.orders
        .iter()
        .find(|o| {
            o.ca != Ca::LetsEncryptStaging
                && o.auto_renew
                && provider.is_none_or(|p| p == o.provider_id)
                && domains
                    .iter()
                    .all(|d| o.domains.iter().any(|have| covers(have, d)))
        })
        .map(|o| o.id.clone())
}

/// `POST /api/acme/request`: an order for names from a rewrite or zone entry.
/// Reuses an order that covers them all.
pub(crate) async fn request_cert(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<RequestBody>,
) -> Response {
    let result = (|| -> Result<RequestResult, AcmeApiError> {
        require_on(&state)?;
        if state.certs.is_none() {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "certificate store unavailable".to_owned(),
            ));
        }
        let domains = clean_domains(&body.domains).map_err(|e| bad(e.to_string()))?;
        if let Some(local) = domains.iter().find(|d| !public_name(d)) {
            return Err(bad(format!(
                "{local} is not a public name, no CA issues for it"
            )));
        }
        let wanted = body.provider_id.as_deref().filter(|id| !id.is_empty());
        let reuse = |id: String| RequestResult {
            order_id: id,
            reused: true,
        };
        if let Some(id) = reusable(&state.acme.snapshot(), &domains, wanted) {
            return Ok(reuse(id));
        }
        let (result, created) = state.acme.change(|stored| {
            let data = &stored.data;
            if let Some(id) = reusable(data, &domains, wanted) {
                return Ok((reuse(id), None));
            }
            let usable: Vec<&AcmeProvider> = data
                .providers
                .iter()
                .filter(|p| !p.secret.is_empty())
                .collect();
            let provider = match wanted {
                Some(id) => usable
                    .iter()
                    .find(|p| p.id == id)
                    .ok_or_else(|| bad("unknown DNS provider or no token set"))?,
                None => match usable.as_slice() {
                    [only] => only,
                    [] => return Err(bad("no DNS provider with a token")),
                    _ => return Err(bad("choose a DNS provider")),
                },
            };
            if data.orders.len() >= MAX_ORDERS {
                return Err(bad(format!("at most {MAX_ORDERS} certificates")));
            }
            let name: String = domains[0].chars().take(MAX_NAME).collect();
            let order = AcmeOrder {
                id: new_id(),
                name: name.clone(),
                domains: domains.clone(),
                ca: Ca::LetsEncrypt,
                provider_id: provider.id.clone(),
                cert_id: None,
                created_ms: now_ms(),
                auto_renew: true,
            };
            let id = order.id.clone();
            stored.data.orders.push(order);
            Ok((
                RequestResult {
                    order_id: id,
                    reused: false,
                },
                Some(name),
            ))
        })?;
        if let Some(name) = created {
            state.acme.nudge();
            record(
                &state,
                AuditEntry::success(&identity.username, "acme.order.create")
                    .target(&name)
                    .detail(domains.join(", ")),
            );
        }
        Ok(result)
    })();
    api(result)
}

/// Stored certificate a link points at: the id itself or the order's certificate.
pub fn cert_id_of(service: &AcmeService, link: &justdns_rewrite::CertLink) -> Option<String> {
    if let Some(id) = &link.cert_id {
        return Some(id.clone());
    }
    let order = link.acme_order_id.as_deref()?;
    service
        .state
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .data
        .orders
        .iter()
        .find(|o| o.id == order)
        .and_then(|o| o.cert_id.clone())
}

/// Certificate ids an order keeps renewing.
pub(crate) fn managed_cert_ids(service: &AcmeService) -> Vec<(String, String)> {
    service
        .snapshot()
        .orders
        .into_iter()
        .filter_map(|o| o.cert_id.map(|id| (id, o.name)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(dir: &FsPath) -> Arc<AcmeService> {
        let config = ConfigStore::load(
            dir.join("config.json"),
            justdns_config::Settings::default(),
            &Sealer::ephemeral(),
        )
        .unwrap();
        AcmeService::load(dir.join("justacme.json"), Sealer::ephemeral(), config)
    }

    #[test]
    fn account_status_tracks_checks() {
        let dir = tempfile::tempdir().unwrap();
        let svc = service(dir.path());
        // Ohne Schluessel wird nichts gemerkt.
        note_account(&svc, Ca::ZeroSsl, Ok("https://ca/acct/0"));
        assert!(svc.state.read().unwrap().account_status.is_empty());
        svc.change(|stored| {
            stored
                .data
                .settings
                .accounts
                .insert("zerossl".into(), "key".into());
            Ok(())
        })
        .unwrap();
        note_account(&svc, Ca::ZeroSsl, Err("CA: EAB invalid"));
        let st = svc.state.read().unwrap().account_status["zerossl"].clone();
        assert_eq!(st.registered_ms, 0);
        assert!(st.last_error.is_some());
        note_account(&svc, Ca::ZeroSsl, Ok("https://ca/acct/1"));
        let st = svc.state.read().unwrap().account_status["zerossl"].clone();
        assert!(st.registered_ms > 0 && st.last_error.is_none());
        assert_eq!(st.url, "https://ca/acct/1");
        // Alte Datei ohne Kontostatus laedt.
        let old: Stored =
            serde_json::from_str(r#"{"settings":{},"providers":[],"orders":[]}"#).unwrap();
        assert!(old.account_status.is_empty());
    }

    #[test]
    fn eab_only_for_zerossl() {
        let mut data = AcmeBackup::default();
        assert!(eab_for(&data, Ca::LetsEncrypt).unwrap().is_none());
        assert!(eab_for(&data, Ca::ZeroSsl).is_err());
        data.settings.zerossl_kid = "kid".into();
        data.settings.zerossl_hmac = "c2VjcmV0".into();
        assert_eq!(eab_for(&data, Ca::ZeroSsl).unwrap().unwrap().kid, "kid");
    }

    #[test]
    fn email_check() {
        assert!(valid_email(""));
        assert!(valid_email("a@example.com"));
        assert!(!valid_email("a@"));
        assert!(!valid_email("a b@example.com"));
        assert!(!valid_email("a@example.com,b@example.com"));
    }

    #[test]
    fn secret_keep_and_clear() {
        assert_eq!(next_secret("old", None).unwrap(), "old");
        assert_eq!(next_secret("old", Some(" ".into())).unwrap(), "");
        assert_eq!(next_secret("old", Some("new".into())).unwrap(), "new");
    }

    #[test]
    fn file_is_sealed_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let sealer = Sealer::ephemeral();
        let config = ConfigStore::load(
            dir.path().join("c.json"),
            justdns_config::Settings::default(),
            &sealer,
        )
        .unwrap();
        let path = dir.path().join("justacme.json");
        let svc = AcmeService::load(&path, sealer.clone(), config.clone());
        let mut data = AcmeBackup::default();
        data.providers.push(AcmeProvider {
            id: "p1".into(),
            name: "CF".into(),
            kind: ProviderKind::Cloudflare,
            settings: ProviderSettings::default(),
            secret: "token-123".into(),
        });
        svc.import(data.clone()).unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert!(is_sealed(&raw));
        assert!(!String::from_utf8_lossy(&raw).contains("token-123"));
        let again = AcmeService::load(&path, sealer, config);
        assert_eq!(again.export(), data);
    }

    #[test]
    fn import_keeps_status_of_kept_orders() {
        let dir = tempfile::tempdir().unwrap();
        let svc = service(dir.path());
        let order = |id: &str| AcmeOrder {
            id: id.into(),
            name: id.into(),
            domains: vec!["a.example.com".into()],
            ca: Ca::LetsEncrypt,
            provider_id: "p".into(),
            cert_id: None,
            created_ms: 1,
            auto_renew: true,
        };
        let mut data = AcmeBackup {
            orders: vec![order("o1"), order("o2")],
            ..Default::default()
        };
        svc.import(data.clone()).unwrap();
        svc.change(|s| {
            s.status.insert(
                "o1".into(),
                OrderStatus {
                    failures: 2,
                    ..Default::default()
                },
            );
            s.status.insert(
                "o2".into(),
                OrderStatus {
                    failures: 3,
                    ..Default::default()
                },
            );
            Ok(())
        })
        .unwrap();
        data.orders.pop();
        svc.import(data).unwrap();
        assert_eq!(svc.status_of("o1").failures, 2);
        assert_eq!(svc.status_of("o2").failures, 0);
    }

    #[test]
    fn auto_renew_defaults_on_and_is_kept() {
        let old: AcmeOrder = serde_json::from_str(
            r#"{"id":"o","name":"n","domains":["a.example.com"],"providerId":"p"}"#,
        )
        .unwrap();
        assert!(old.auto_renew);
        let mut data = AcmeBackup::default();
        data.providers.push(AcmeProvider {
            id: "p".into(),
            name: "p".into(),
            kind: ProviderKind::Cloudflare,
            settings: ProviderSettings::default(),
            secret: "t".into(),
        });
        let body = |auto| OrderBody {
            name: "n".into(),
            domains: vec!["a.example.com".into()],
            ca: Ca::LetsEncrypt,
            provider_id: "p".into(),
            auto_renew: auto,
        };
        let off = clean_order(body(Some(false)), &data, "o".into(), Some(&old)).unwrap();
        assert!(!off.auto_renew);
        let kept = clean_order(body(None), &data, "o".into(), Some(&off)).unwrap();
        assert!(!kept.auto_renew);
        assert!(
            clean_order(body(None), &data, "o".into(), None)
                .unwrap()
                .auto_renew
        );
    }

    #[test]
    fn broken_file_moves_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("justacme.json");
        std::fs::write(&path, b"{\"plain\":true}").unwrap();
        let svc = service(dir.path());
        assert!(svc.export().orders.is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn cover_and_public_names() {
        assert!(covers("nas.example.com", "NAS.example.com."));
        assert!(covers("*.example.com", "nas.example.com"));
        assert!(!covers("*.example.com", "a.b.example.com"));
        assert!(!covers("*.example.com", "example.com"));
        assert!(!covers("*.example.com", "*.example.com.x"));
        assert!(covers("*.apps.example.com", "web.apps.example.com"));
        assert!(public_name("nas.example.com"));
        assert!(public_name("*.apps.example.com"));
        assert!(!public_name("nas.home.lan"));
        assert!(!public_name("router.home.arpa"));
        assert!(!public_name("nas.fritz.box"));
        assert!(!public_name("nas"));
        assert!(!public_name("kino.justdns"));
    }

    #[test]
    fn provider_validation() {
        let body = |kind, secret: Option<&str>| ProviderBody {
            name: "x".into(),
            kind,
            settings: ProviderSettings {
                server: "10.0.0.1".into(),
                zone: "Example.com.".into(),
                key_name: "acme".into(),
                ..Default::default()
            },
            secret: secret.map(str::to_owned),
        };
        assert!(clean_provider(body(ProviderKind::Cloudflare, None), "i".into(), "").is_err());
        let cf = clean_provider(body(ProviderKind::Cloudflare, Some("t")), "i".into(), "").unwrap();
        assert_eq!(cf.settings, ProviderSettings::default());
        assert!(
            clean_provider(
                body(ProviderKind::Rfc2136, Some("not base64!")),
                "i".into(),
                ""
            )
            .is_err()
        );
        let rfc = clean_provider(
            body(ProviderKind::Rfc2136, Some("c2VjcmV0")),
            "i".into(),
            "",
        )
        .unwrap();
        assert_eq!(rfc.settings.zone, "example.com");
        // Keep secret on update.
        let kept = clean_provider(body(ProviderKind::Cloudflare, None), "i".into(), "old").unwrap();
        assert_eq!(kept.secret, "old");
    }
}
