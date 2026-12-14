// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Uebernahme aus Pi-hole und AdGuard Home: Quelle pruefen, Vorschau lesen,
//! Ausgewaehltes ergaenzen.
//!
//! Vier Endpunkte: `probe` erkennt Art und Version, `analyze` liest die Quelle
//! und gibt den Bericht zurueck ohne zu schreiben, `apply` ergaenzt ueber die
//! bestehenden Stores, `report/{id}` gibt den letzten Bericht als Textdatei.
//! Uebernommen werden nur Abos, Block- und Allowzeilen und benannte Geraete.
//!
//! Zugangsdaten der Quelle bleiben im Speicher dieses Laufs: sie stehen in
//! keiner Antwort, keinem Bericht, keinem Audit-Eintrag und keinem Log.

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use justdns_audit::AuditEntry;
use justdns_clients::DeviceKind;
use justdns_import::{
    Import, ImportError, ListKind as ImportListKind, Rule, SkipReason, SkippedItem, SourceInfo,
    SourceKind, Subscription as ImportSubscription, limits, source,
};
use justdns_lists::ListKind;
use serde::{Deserialize, Serialize};
use tracing::warn;
use zeroize::Zeroizing;

use super::{AppState, Identity, cluster_role, record};

/// Hoechstgroesse einer hochgeladenen Datei, roh gerechnet. Eine Grenze fuer
/// Web-Schicht und Crate, damit der Spitzenbedarf je Anfrage feststeht.
pub(crate) const MAX_UPLOAD: usize = limits::MAX_UPLOAD_BYTES as usize;
/// Groesse des Anfragekoerpers: Datei in base64 plus Rahmen.
pub(crate) const MAX_BODY: usize = 96 * 1024 * 1024;
/// Zeitgrenze fuer den ganzen Zugriff auf eine Quelle.
const SOURCE_DEADLINE: Duration = Duration::from_secs(120);
/// Hoechstzahl aufbewahrter Berichte.
const KEEP_REPORTS: usize = 20;
/// Aufbewahrung eines Berichts.
const REPORT_TTL_MS: u64 = 60 * 60 * 1000;
/// Beispielhafte Eintraege je Bereich im Bericht.
const SAMPLES: usize = 20;
/// Vermerk an jedem uebernommenen Eintrag.
const NOTE_PREFIX: &str = "uebernommen aus";

type ApiError = (StatusCode, String);

fn bad(message: &str) -> ApiError {
    (StatusCode::BAD_REQUEST, message.to_owned())
}

/// Die Uebernahme laeuft nur auf der Hauptnode: ein Follower bekommt seine
/// Listen und Geraete ohnehin von dort. Die Pruefung steht hier zusaetzlich zum
/// allgemeinen Schreibschutz, damit sie nicht an einer Pfadliste haengt.
fn require_primary(state: &AppState) -> Result<(), ApiError> {
    if cluster_role(state).is_primary {
        return Ok(());
    }
    Err((
        StatusCode::FORBIDDEN,
        "Uebernahme laeuft nur auf der Hauptnode".to_owned(),
    ))
}

/// Fehler der Quelle auf HTTP abbilden. Die Texte des Crates nennen nie
/// Zugangsdaten.
fn source_error(error: ImportError) -> ApiError {
    let status = match error {
        ImportError::Unauthorized => StatusCode::UNAUTHORIZED,
        ImportError::Unreachable(_) => StatusCode::BAD_GATEWAY,
        ImportError::Status { .. } | ImportError::Malformed { .. } => StatusCode::BAD_GATEWAY,
        ImportError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        ImportError::BadFile(_) | ImportError::BadEndpoint => StatusCode::BAD_REQUEST,
    };
    (status, error.to_string())
}

/// Zugangsdatum der Quelle: Benutzername oder Passwort. Der Wert wird beim
/// Verwerfen genullt, schon im Feld selbst und nicht erst auf einer Kopie, die
/// serde sonst im Klartext liegen liesse.
#[derive(Clone, Default)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visit;
        impl serde::de::Visitor<'_> for Visit {
            type Value = Secret;
            fn expecting(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
                out.write_str("Zeichenkette")
            }
            fn visit_str<E>(self, value: &str) -> Result<Secret, E> {
                Ok(Secret(Zeroizing::new(value.to_owned())))
            }
            fn visit_string<E>(self, value: String) -> Result<Secret, E> {
                Ok(Secret(Zeroizing::new(value)))
            }
        }
        deserializer.deserialize_string(Visit)
    }
}

/// Quelle und Zugang, wie der Assistent sie schickt. Entweder Adresse samt
/// Zugangsdaten oder eine hochgeladene Datei.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRequest {
    /// Art der Quelle; fehlt sie, wird sie erkannt.
    #[serde(default)]
    kind: Option<SourceKind>,
    #[serde(default)]
    url: Option<String>,
    /// Benutzername, nur AdGuard Home.
    #[serde(default)]
    username: Option<Secret>,
    #[serde(default)]
    password: Option<Secret>,
    /// Hochgeladene Datei, base64 (Teleporter, `gravity.db`, `AdGuardHome.yaml`).
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    file_name: Option<String>,
    /// Bereiche fuer `apply`; bei `analyze` nur fuer den Bericht.
    #[serde(default)]
    selected: Selection,
}

/// Abwaehlbare Bereiche.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    #[serde(default = "yes")]
    pub subscriptions: bool,
    #[serde(default = "yes")]
    pub block: bool,
    #[serde(default = "yes")]
    pub allow: bool,
    #[serde(default = "yes")]
    pub devices: bool,
}

fn yes() -> bool {
    true
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            subscriptions: true,
            block: true,
            allow: true,
            devices: true,
        }
    }
}

/// Zahlen eines Bereichs. `created` und `failed` fuellt nur `apply`.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AreaReport {
    /// Posten die es in dieser Instanz noch nicht gibt.
    pub new: usize,
    /// Posten die es schon gibt, werden uebersprungen.
    pub duplicate: usize,
    /// Posten die JustDNS nicht abbilden kann, mit Grund in `skipped`.
    pub rejected: usize,
    /// Tatsaechlich angelegt.
    pub created: usize,
    /// Davon abgeschaltet uebernommen, weil die Quelle sie abgeschaltet fuehrt.
    pub disabled: usize,
    /// Beim Anlegen fehlgeschlagen, Grund in `failures`.
    pub failed: usize,
    /// Erste Eintraege, fuer die Vorschau.
    pub samples: Vec<String>,
}

/// Die vier Bereiche.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Areas {
    pub subscriptions: AreaReport,
    pub block: AreaReport,
    pub allow: AreaReport,
    pub devices: AreaReport,
}

/// Ein nicht uebernommener Posten mit Grund im Klartext.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedOut {
    pub item: SkippedItem,
    pub raw: String,
    pub reason: SkipReason,
    pub reason_text: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Ein nur gezaehlter Bereich zum Nachtragen von Hand.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteOut {
    pub topic: justdns_import::Topic,
    pub count: usize,
    pub items: Vec<String>,
}

/// Warum ein Posten beim Anlegen fehlschlug. Der Schluessel traegt den Grund,
/// damit die Oberflaeche ihn in der gewaehlten Sprache ausgibt; `error` bleibt
/// als Diagnose daneben stehen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FailureKind {
    /// Der Store hat den Eintrag abgelehnt.
    Rejected,
    /// Angelegt, liess sich aber nicht abgeschaltet uebernehmen.
    StaysActive,
    /// Schreibvorgang fehlgeschlagen.
    WriteFailed,
}

/// Ein Posten, den das Anlegen zurueckgewiesen hat.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub item: SkippedItem,
    pub kind: FailureKind,
    pub value: String,
    pub error: String,
}

/// Vorschau- oder Ergebnisbericht eines Laufs.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub id: String,
    /// Wer den Lauf ausgeloest hat. Nur dieser Konto-Name bekommt den Bericht
    /// wieder, damit ein zweiter Administrator keine fremden Laeufe liest.
    #[serde(skip)]
    pub owner: String,
    /// `analyze` oder `apply`.
    pub phase: &'static str,
    pub source: SourceInfo,
    pub at_ms: u64,
    pub selected: Selection,
    pub areas: Areas,
    pub skipped: Vec<SkippedOut>,
    pub notes: Vec<NoteOut>,
    pub failures: Vec<Failure>,
    /// Posten, die ueber die Obergrenze hinaus anfielen und darum nicht
    /// einzeln aufgefuehrt sind.
    pub skipped_over_limit: usize,
    /// Falsch, wenn der Lauf nicht alle ausgewaehlten Bereiche abschliessen
    /// konnte; die Zahlen nennen dann den Stand bis zum Abbruch.
    pub complete: bool,
}

/// Aufbewahrte Berichte, node-lokal und fluechtig.
static REPORTS: LazyLock<Mutex<Vec<Report>>> = LazyLock::new(|| Mutex::new(Vec::new()));

fn keep(report: &Report) {
    let mut reports = REPORTS.lock().unwrap_or_else(PoisonError::into_inner);
    let cutoff = report.at_ms.saturating_sub(REPORT_TTL_MS);
    reports.retain(|old| old.at_ms >= cutoff);
    reports.push(report.clone());
    let excess = reports.len().saturating_sub(KEEP_REPORTS);
    if excess > 0 {
        reports.drain(..excess);
    }
}

/// Bericht zu `id`, aber nur fuer den Ersteller und nur solange er gilt. Die
/// Ablaufzeit wird auch beim Abruf geprueft, nicht nur beim Anlegen.
fn stored(id: &str, actor: &str, now_ms: u64) -> Option<Report> {
    REPORTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|report| {
            report.id == id
                && report.owner == actor
                && now_ms.saturating_sub(report.at_ms) < REPORT_TTL_MS
        })
        .cloned()
}

/// Kennung eines Berichts. Faellt die Zufallsquelle aus, kommt die Kennung aus
/// Uhrzeit und einem laufenden Zaehler, nie aus lauter Nullen: zwei Laeufe
/// haetten sonst dieselbe Kennung.
fn new_id() -> String {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let step = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos() as u64);
        bytes = (now ^ step.rotate_left(32) ^ 0x9e37_79b9_7f4a_7c15).to_be_bytes();
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Quelle pruefen: Art und Version erkennen, Anmeldung testen. Liest keine
/// Inhalte und schreibt nichts.
pub(crate) async fn probe(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<SourceRequest>,
) -> Result<Json<SourceInfo>, ApiError> {
    require_primary(&state)?;
    let actor = identity.username.clone();
    let result = detect(request).await;
    match &result {
        Ok(info) => record(
            &state,
            AuditEntry::success(&actor, "import.probe")
                .target(origin_of(info))
                .detail(describe(info)),
        ),
        Err((status, _)) => record(
            &state,
            AuditEntry::failure(&actor, "import.probe").detail(format!("HTTP {}", status.as_u16())),
        ),
    }
    result.map(Json)
}

/// Quelle lesen und den Vorschau-Bericht zurueckgeben. Schreibt nichts.
pub(crate) async fn analyze(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<SourceRequest>,
) -> Result<Json<Report>, ApiError> {
    require_primary(&state)?;
    let actor = identity.username.clone();
    let selected = request.selected;
    let result = read(request).await;
    let import = match result {
        Ok(import) => import,
        Err(error) => {
            record(
                &state,
                AuditEntry::failure(&actor, "import.analyze")
                    .detail(format!("HTTP {}", error.0.as_u16())),
            );
            return Err(error);
        }
    };
    let existing = Existing::read(&state);
    let mut report = plan(&import, selected, &existing, "analyze", &actor);
    report.complete = true;
    keep(&report);
    record(
        &state,
        AuditEntry::success(&actor, "import.analyze")
            .target(origin_of(&report.source))
            .detail(summary(&report)),
    );
    Ok(Json(report))
}

/// Den freigegebenen Plan ausfuehren: nur ergaenzen, nie ueberschreiben.
/// Die Quelle wird erneut gelesen und erneut gegen den aktuellen Stand
/// geprueft, damit eine Aenderung zwischendurch nichts verliert.
pub(crate) async fn apply(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<SourceRequest>,
) -> Result<Json<Report>, ApiError> {
    require_primary(&state)?;
    let actor = identity.username.clone();
    let selected = request.selected;
    let import = match read(request).await {
        Ok(import) => import,
        Err(error) => {
            record(
                &state,
                AuditEntry::failure(&actor, "import.apply")
                    .detail(format!("HTTP {}", error.0.as_u16())),
            );
            return Err(error);
        }
    };
    let state_for_write = state.clone();
    let owner = actor.clone();
    let report =
        tokio::task::spawn_blocking(move || write_all(&state_for_write, &import, selected, &owner))
            .await
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Uebernahme abgebrochen".to_owned(),
                )
            })?;
    keep(&report);
    record(
        &state,
        AuditEntry::success(&actor, "import.apply")
            .target(origin_of(&report.source))
            .detail(summary(&report)),
    );
    Ok(Json(report))
}

/// Bericht als Textdatei, fuer die Posten zum Nachtragen.
pub(crate) async fn download(
    identity: Identity,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let report = stored(&id, &identity.username, super::now_ms()).ok_or((
        StatusCode::NOT_FOUND,
        "kein Bericht unter dieser Kennung".to_owned(),
    ))?;
    let name = format!("justdns-import-{}.txt", report.id);
    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        render(&report),
    )
        .into_response())
}

/// Woher gelesen wurde, fuer Audit und Bericht; nie mit Zugangsdaten.
fn origin_of(info: &SourceInfo) -> String {
    info.origin.clone().unwrap_or_else(|| "Datei".to_owned())
}

fn describe(info: &SourceInfo) -> String {
    match &info.version {
        Some(version) => format!("{} {version}", info.kind.label()),
        None => info.kind.label().to_owned(),
    }
}

/// Kurzfassung fuer den Audit-Eintrag: Art, Version und Zahlen je Bereich.
fn summary(report: &Report) -> String {
    let area = |name: &str, a: &AreaReport| {
        format!(
            "{name} {} neu/{} Dublette/{} abgelehnt/{} angelegt/{} abgeschaltet/{} fehlgeschlagen",
            a.new, a.duplicate, a.rejected, a.created, a.disabled, a.failed
        )
    };
    format!(
        "{}; {}; {}; {}; {}{}",
        describe(&report.source),
        area("Abos", &report.areas.subscriptions),
        area("Block", &report.areas.block),
        area("Allow", &report.areas.allow),
        area("Geraete", &report.areas.devices),
        if report.complete { "" } else { "; abgebrochen" }
    )
}

/// Art und Version einer Quelle bestimmen, ohne Inhalte zu lesen.
async fn detect(request: SourceRequest) -> Result<SourceInfo, ApiError> {
    if let Some(file) = request.file.clone() {
        let name = request.file_name.clone();
        // Auch die Erkennung liest die Datei blockierend und unter Zeitgrenze.
        return with_deadline(move || {
            let bytes = decode_bytes(&file)?;
            let (kind, version) = file_kind(&bytes, name.as_deref())?;
            Ok(SourceInfo {
                kind,
                version,
                origin: name.map(trim_name),
            })
        })
        .await;
    }
    let url = request.url.clone().ok_or(bad("Adresse der Quelle fehlt"))?;
    let user = request.username.clone().unwrap_or_default();
    let password = request.password.clone().unwrap_or_default();
    let kind = request.kind;
    with_deadline(move || match kind {
        Some(SourceKind::AdGuardHome) => {
            source::adguard::probe(&url, user.as_str(), password.as_str())
        }
        Some(SourceKind::PiHole6) => source::pihole6::probe(&url, password.as_str()),
        Some(SourceKind::PiHole5) => Err(ImportError::BadFile(
            "Pi-hole v5 hat keine API, bitte Teleporter-Archiv oder gravity.db hochladen".into(),
        )),
        // Ohne Angabe: der Benutzername deutet auf AdGuard, sonst erst Pi-hole.
        None if !user.as_str().is_empty() => {
            source::adguard::probe(&url, user.as_str(), password.as_str()).or_else(|first| {
                source::pihole6::probe(&url, password.as_str()).map_err(|_| first)
            })
        }
        None => source::pihole6::probe(&url, password.as_str()).or_else(|first| {
            source::adguard::probe(&url, user.as_str(), password.as_str()).map_err(|_| first)
        }),
    })
    .await
}

/// Quelle lesen und in das Zwischenformat uebersetzen.
async fn read(request: SourceRequest) -> Result<Import, ApiError> {
    if let Some(file) = request.file.clone() {
        let origin = request.file_name.clone().map(trim_name);
        // Auch der Dateiweg laeuft blockierend und unter derselben Zeitgrenze
        // wie der Netzweg, und die Datei wird dabei nur einmal geparst.
        return with_deadline(move || {
            let bytes = decode_bytes(&file)?;
            let mut import = read_file(bytes, origin)?;
            import.dedup();
            Ok(import)
        })
        .await;
    }
    let url = request.url.clone().ok_or(bad("Adresse der Quelle fehlt"))?;
    let user = request.username.clone().unwrap_or_default();
    let password = request.password.clone().unwrap_or_default();
    let kind = match request.kind {
        Some(kind) => kind,
        None => {
            let probe = detect(SourceRequest {
                selected: Selection::default(),
                ..clone_access(&request)
            })
            .await?;
            probe.kind
        }
    };
    let mut import = with_deadline(move || match kind {
        SourceKind::AdGuardHome => {
            source::adguard::read(&url, user.as_str(), password.as_str())
        }
        SourceKind::PiHole6 => source::pihole6::read(&url, password.as_str()),
        SourceKind::PiHole5 => Err(ImportError::BadFile(
            "Pi-hole v5 hat keine API, bitte Teleporter-Archiv oder gravity.db hochladen".into(),
        )),
    })
    .await?;
    import.dedup();
    Ok(import)
}

/// Zugang ohne Auswahl kopieren, fuer die Erkennung vor dem Lesen.
fn clone_access(request: &SourceRequest) -> SourceRequest {
    SourceRequest {
        kind: request.kind,
        url: request.url.clone(),
        username: request.username.clone(),
        password: request.password.clone(),
        file: None,
        file_name: None,
        selected: Selection::default(),
    }
}

/// Lesen laeuft blockierend, mit Zeitgrenze fuer den ganzen Zugriff.
async fn with_deadline<T, F>(task: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, ImportError> + Send + 'static,
{
    match tokio::time::timeout(SOURCE_DEADLINE, tokio::task::spawn_blocking(task)).await {
        Ok(Ok(result)) => result.map_err(source_error),
        Ok(Err(_)) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Zugriff auf die Quelle abgebrochen".to_owned(),
        )),
        Err(_) => Err((
            StatusCode::GATEWAY_TIMEOUT,
            "Quelle antwortet nicht innerhalb der Zeitgrenze".to_owned(),
        )),
    }
}

/// Hochgeladene Datei einmal lesen: Art am Inhalt, dann der passende Weg.
fn read_file(bytes: Vec<u8>, origin: Option<String>) -> Result<Import, ImportError> {
    if is_sqlite(&bytes) {
        return source::pihole5::read_gravity_db(bytes, origin);
    }
    if is_archive(&bytes) {
        return source::pihole5::read_teleporter(&bytes, origin);
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| ImportError::BadFile("Dateiart nicht erkannt".into()))?;
    source::adguard::read_yaml(&text, origin)
}

fn decode_bytes(file: &str) -> Result<Vec<u8>, ImportError> {
    let trimmed = file.trim();
    // base64 ist rund ein Drittel groesser als der Inhalt.
    if trimmed.len() / 4 * 3 > MAX_UPLOAD {
        return Err(ImportError::TooLarge);
    }
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, trimmed)
        .map_err(|_| ImportError::BadFile("Datei ist unlesbar".into()))?;
    if bytes.len() > MAX_UPLOAD {
        return Err(ImportError::TooLarge);
    }
    if bytes.is_empty() {
        return Err(ImportError::BadFile("Datei ist leer".into()));
    }
    Ok(bytes)
}

fn is_sqlite(bytes: &[u8]) -> bool {
    bytes.starts_with(b"SQLite format 3\0")
}

fn is_archive(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b]) || bytes.len() > 262 && &bytes[257..262] == b"ustar"
}

/// Art einer hochgeladenen Datei am Inhalt erkennen, nicht am Namen.
fn file_kind(
    bytes: &[u8],
    name: Option<&str>,
) -> Result<(SourceKind, Option<String>), ImportError> {
    if is_sqlite(bytes) {
        return Ok((SourceKind::PiHole5, None));
    }
    if is_archive(bytes) {
        return Ok((SourceKind::PiHole5, None));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| ImportError::BadFile("Dateiart nicht erkannt".into()))?;
    let info = source::adguard::read_yaml(text, name.map(trim_name))
        .map_err(|_| ImportError::BadFile("Dateiart nicht erkannt".into()))?;
    Ok((SourceKind::AdGuardHome, info.source.version))
}

fn trim_name(name: impl AsRef<str>) -> String {
    name.as_ref()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(limits::MAX_NAME)
        .collect()
}

/// Der aktuelle Stand der Stores, gegen den Dubletten gezaehlt werden.
struct Existing {
    subscriptions: HashSet<String>,
    block: HashSet<String>,
    allow: HashSet<String>,
    devices: HashSet<String>,
}

impl Existing {
    fn read(state: &AppState) -> Self {
        let lists = state.lists.snapshot();
        let view = state.lists.view();
        Self {
            subscriptions: view
                .subscriptions
                .iter()
                .map(|sub| sub.url.trim().to_lowercase())
                .collect(),
            block: lists
                .block
                .iter()
                .map(|entry| entry.domain.clone())
                .collect(),
            allow: lists
                .allow
                .iter()
                .map(|entry| entry.domain.clone())
                .collect(),
            devices: state
                .clients
                .view()
                .into_iter()
                .map(|device| device.target)
                .collect(),
        }
    }
}

/// Zahlen eines Bereichs gegen den aktuellen Stand, ohne zu schreiben.
fn count_area<'a>(
    values: impl Iterator<Item = &'a str>,
    existing: &HashSet<String>,
    rejected: usize,
) -> (AreaReport, Vec<String>) {
    let mut report = AreaReport {
        rejected,
        ..AreaReport::default()
    };
    let mut fresh = Vec::new();
    for value in values {
        if existing.contains(value) {
            report.duplicate += 1;
            continue;
        }
        report.new += 1;
        if report.samples.len() < SAMPLES {
            report.samples.push(value.to_owned());
        }
        fresh.push(value.to_owned());
    }
    (report, fresh)
}

/// Wie [`count_area`], nur fuer Zeilen mit Schalter: `disabled` zaehlt, wie
/// viele der neuen Zeilen abgeschaltet uebernommen werden.
fn count_rules(
    rules: &[Rule],
    existing: &HashSet<String>,
    rejected: usize,
) -> (AreaReport, Vec<Rule>) {
    let mut report = AreaReport {
        rejected,
        ..AreaReport::default()
    };
    let mut fresh = Vec::new();
    for rule in rules {
        if existing.contains(&rule.domain) {
            report.duplicate += 1;
            continue;
        }
        report.new += 1;
        if !rule.enabled {
            report.disabled += 1;
        }
        if report.samples.len() < SAMPLES {
            report.samples.push(rule.domain.clone());
        }
        fresh.push(rule.clone());
    }
    (report, fresh)
}

/// Wie [`count_rules`], nur fuer Abos: auch sie tragen einen Schalter, die
/// Vorschau muss die abgeschaltet uebernommenen also mitzaehlen.
fn count_subscriptions(
    subscriptions: &[ImportSubscription],
    existing: &HashSet<String>,
    rejected: usize,
) -> AreaReport {
    let mut report = AreaReport {
        rejected,
        ..AreaReport::default()
    };
    for sub in subscriptions {
        let url = sub.url.trim().to_lowercase();
        if existing.contains(&url) {
            report.duplicate += 1;
            continue;
        }
        report.new += 1;
        if !sub.enabled {
            report.disabled += 1;
        }
        if report.samples.len() < SAMPLES {
            report.samples.push(url);
        }
    }
    report
}

fn rejected_for(import: &Import, item: SkippedItem) -> usize {
    import
        .skipped
        .iter()
        .filter(|entry| entry.item == item)
        .count()
}

/// Vorschau: was neu waere, was Dublette, was abgelehnt. Schreibt nichts.
fn plan(
    import: &Import,
    selected: Selection,
    existing: &Existing,
    phase: &'static str,
    owner: &str,
) -> Report {
    let subscriptions = count_subscriptions(
        &import.subscriptions,
        &existing.subscriptions,
        rejected_for(import, SkippedItem::Subscription),
    );
    let (block, _) = count_rules(
        &import.block,
        &existing.block,
        rejected_for(import, SkippedItem::BlockRule),
    );
    let (allow, _) = count_rules(
        &import.allow,
        &existing.allow,
        rejected_for(import, SkippedItem::AllowRule),
    );
    let (devices, _) = count_area(
        import.devices.iter().map(|device| device.target.as_str()),
        &existing.devices,
        rejected_for(import, SkippedItem::Device),
    );
    Report {
        id: new_id(),
        owner: owner.to_owned(),
        phase,
        source: import.source.clone(),
        at_ms: super::now_ms(),
        selected,
        areas: Areas {
            subscriptions,
            block,
            allow,
            devices,
        },
        skipped: import
            .skipped
            .iter()
            .map(|entry| SkippedOut {
                item: entry.item,
                raw: entry.raw.clone(),
                reason: entry.reason,
                reason_text: entry.reason.text(),
                detail: entry.detail.clone(),
            })
            .collect(),
        notes: import
            .notes
            .iter()
            .map(|note| NoteOut {
                topic: note.topic,
                count: note.count,
                items: note.items.clone(),
            })
            .collect(),
        failures: Vec::new(),
        skipped_over_limit: import.skipped_over_limit,
        complete: false,
    }
}

/// Ausgewaehltes ergaenzen. Jeder Bereich liest den Stand direkt vor dem
/// Schreiben erneut, damit eine Aenderung zwischendurch nichts verliert.
/// Laeuft blockierend, die Stores schreiben ihre Dateien selbst.
fn write_all(state: &AppState, import: &Import, selected: Selection, owner: &str) -> Report {
    let note = format!("{NOTE_PREFIX} {}", import.source.kind.label());
    let mut report = plan(import, selected, &Existing::read(state), "apply", owner);
    report.areas = Areas::default();
    report.areas.subscriptions.rejected = rejected_for(import, SkippedItem::Subscription);
    report.areas.block.rejected = rejected_for(import, SkippedItem::BlockRule);
    report.areas.allow.rejected = rejected_for(import, SkippedItem::AllowRule);
    report.areas.devices.rejected = rejected_for(import, SkippedItem::Device);

    let mut fetch_pending = false;
    if selected.subscriptions {
        let existing = Existing::read(state);
        for sub in &import.subscriptions {
            let url = sub.url.trim().to_lowercase();
            if existing.subscriptions.contains(&url) {
                report.areas.subscriptions.duplicate += 1;
                continue;
            }
            report.areas.subscriptions.new += 1;
            let kind = match sub.kind {
                ImportListKind::Block => ListKind::Block,
                ImportListKind::Allow => ListKind::Allow,
            };
            match state.lists.add_subscription(&sub.name, &sub.url, kind) {
                Ok(id) => {
                    report.areas.subscriptions.created += 1;
                    if report.areas.subscriptions.samples.len() < SAMPLES {
                        report.areas.subscriptions.samples.push(sub.url.clone());
                    }
                    if sub.enabled {
                        fetch_pending = true;
                    } else if let Err(error) = state.lists.set_subscription_enabled(&id, false) {
                        // Das Abo steht jetzt da und ist entgegen der Quelle
                        // aktiv. Das gehoert in den Bericht, nicht nur ins Log.
                        warn!(%error, "Abo liess sich nicht deaktiviert uebernehmen");
                        report.areas.subscriptions.failed += 1;
                        report.failures.push(Failure {
                            item: SkippedItem::Subscription,
                            kind: FailureKind::StaysActive,
                            value: sub.url.clone(),
                            error: error.to_string(),
                        });
                    } else {
                        report.areas.subscriptions.disabled += 1;
                    }
                }
                Err(error) => {
                    report.areas.subscriptions.failed += 1;
                    report.failures.push(Failure {
                        item: SkippedItem::Subscription,
                        kind: FailureKind::Rejected,
                        value: sub.url.clone(),
                        error: error.to_string(),
                    });
                }
            }
        }
    }

    if selected.block {
        let existing = Existing::read(state);
        let (counts, fresh) =
            count_rules(&import.block, &existing.block, report.areas.block.rejected);
        report.areas.block = write_rules(
            state,
            counts,
            &fresh,
            &note,
            SkippedItem::BlockRule,
            &mut report.failures,
        );
    }

    if selected.allow {
        let existing = Existing::read(state);
        let (counts, fresh) =
            count_rules(&import.allow, &existing.allow, report.areas.allow.rejected);
        report.areas.allow = write_rules(
            state,
            counts,
            &fresh,
            &note,
            SkippedItem::AllowRule,
            &mut report.failures,
        );
    }

    if selected.devices {
        let existing = Existing::read(state);
        let mut counts = AreaReport {
            rejected: report.areas.devices.rejected,
            ..AreaReport::default()
        };
        let mut fresh = Vec::new();
        for device in &import.devices {
            if existing.devices.contains(&device.target) {
                counts.duplicate += 1;
                continue;
            }
            counts.new += 1;
            fresh.push((device.target.clone(), device.name.clone()));
        }
        match state.clients.add_devices(&fresh, DeviceKind::Other) {
            Ok(created) => {
                counts.created = created.len();
                counts.failed = fresh.len() - created.len();
                counts.samples = created
                    .iter()
                    .take(SAMPLES)
                    .map(|device| format!("{} ({})", device.name, device.target))
                    .collect();
                if counts.failed > 0 {
                    report.failures.push(Failure {
                        item: SkippedItem::Device,
                        kind: FailureKind::Rejected,
                        value: format!("{} Geraete", counts.failed),
                        error: "Adresse oder Name wurde zurueckgewiesen".to_owned(),
                    });
                }
            }
            Err(error) => {
                counts.failed = fresh.len();
                report.failures.push(Failure {
                    item: SkippedItem::Device,
                    kind: FailureKind::WriteFailed,
                    value: format!("{} Geraete", fresh.len()),
                    error: error.to_string(),
                });
            }
        }
        report.areas.devices = counts;
    }

    // Ein einziger Sammel-Abruf fuer alle neuen Abos, statt eines Threads und
    // eines vollen Neubaus je Abo.
    if fetch_pending {
        let lists = state.lists.clone();
        std::thread::spawn(move || {
            lists.refresh_failed();
        });
    }

    report.complete = true;
    report
}

/// Zeilen eines Bereichs schreiben: erst die eingeschalteten, dann die in der
/// Quelle abgeschalteten, je ein Schreibvorgang.
fn write_rules(
    state: &AppState,
    mut counts: AreaReport,
    fresh: &[Rule],
    note: &str,
    item: SkippedItem,
    failures: &mut Vec<Failure>,
) -> AreaReport {
    let on: Vec<&str> = fresh
        .iter()
        .filter(|rule| rule.enabled)
        .map(|rule| rule.domain.as_str())
        .collect();
    let off: Vec<&str> = fresh
        .iter()
        .filter(|rule| !rule.enabled)
        .map(|rule| rule.domain.as_str())
        .collect();
    let block = item == SkippedItem::BlockRule;
    for (domains, enabled) in [(&on, true), (&off, false)] {
        if domains.is_empty() {
            continue;
        }
        let written = match (block, enabled) {
            (true, true) => state.lists.add_blocks(domains, Some(note)),
            (true, false) => state.lists.add_blocks_disabled(domains, Some(note)),
            (false, true) => state.lists.add_allows(domains, Some(note)),
            (false, false) => state.lists.add_allows_disabled(domains, Some(note)),
        };
        match written {
            Ok(added) => {
                counts.created += added;
                // Der Store legt nichts doppelt an. Was er weniger anlegt, als
                // gezaehlt wurde, gab es dort schon; sonst bliebe die Differenz
                // zwischen neu und angelegt unerklaert.
                counts.duplicate += domains.len().saturating_sub(added);
            }
            Err(error) => {
                counts.failed += domains.len();
                failures.push(Failure {
                    item,
                    kind: FailureKind::WriteFailed,
                    value: format!("{} Zeilen", domains.len()),
                    error: error.to_string(),
                });
            }
        }
    }
    counts
}

/// Bericht als Text, so wie er heruntergeladen wird.
fn render(report: &Report) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(out, "JustDNS Uebernahme: {}", describe(&report.source));
    let _ = writeln!(out, "Quelle: {}", origin_of(&report.source));
    let _ = writeln!(out, "Schritt: {}", report.phase);
    let _ = writeln!(out, "Kennung: {}", report.id);
    if !report.complete {
        let _ = writeln!(out, "ABGEBROCHEN, die Zahlen nennen den Stand bis dahin");
    }
    let _ = writeln!(out);
    let mut area = |name: &str, a: &AreaReport| {
        let _ = writeln!(
            out,
            "{name}: {} neu, {} Dublette, {} abgelehnt, {} angelegt ({} davon abgeschaltet), {} fehlgeschlagen",
            a.new, a.duplicate, a.rejected, a.created, a.disabled, a.failed
        );
    };
    area("Abos", &report.areas.subscriptions);
    area("Blockzeilen", &report.areas.block);
    area("Allowzeilen", &report.areas.allow);
    area("Geraete", &report.areas.devices);

    if !report.notes.is_empty() {
        let _ = writeln!(out, "\nNicht uebernommene Bereiche, zum Nachtragen:");
        for note in &report.notes {
            let _ = writeln!(out, "- {:?}: {} Posten", note.topic, note.count);
            for item in &note.items {
                let _ = writeln!(out, "    {item}");
            }
        }
    }
    if report.skipped_over_limit > 0 {
        let _ = writeln!(
            out,
            "\nDazu {} weitere nicht uebernommene Posten, die ueber der Obergrenze von {} liegen und darum nicht einzeln aufgefuehrt sind.",
            report.skipped_over_limit,
            limits::MAX_SKIPPED
        );
    }
    if !report.skipped.is_empty() {
        let _ = writeln!(out, "\nNicht uebernommene Posten:");
        for entry in &report.skipped {
            let _ = writeln!(
                out,
                "- {:?} {}: {}{}",
                entry.item,
                entry.raw,
                entry.reason_text,
                entry
                    .detail
                    .as_ref()
                    .map(|detail| format!(" ({detail})"))
                    .unwrap_or_default()
            );
        }
    }
    if !report.failures.is_empty() {
        let _ = writeln!(out, "\nFehlgeschlagen:");
        for failure in &report.failures {
            let _ = writeln!(
                out,
                "- {:?} {}: {}",
                failure.item, failure.value, failure.error
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_kinds_come_from_the_content() {
        assert_eq!(
            file_kind(b"SQLite format 3\0rest", None).unwrap().0,
            SourceKind::PiHole5
        );
        assert_eq!(
            file_kind(&[0x1f, 0x8b, 0x08, 0x00], None).unwrap().0,
            SourceKind::PiHole5
        );
        assert!(file_kind(b"\x00\x01\x02binary", None).is_err());
    }

    #[test]
    fn vorschau_zaehlt_abgeschaltete_abos() {
        let subscriptions = vec![
            ImportSubscription {
                url: "https://example.invalid/aus.txt".to_owned(),
                name: "aus".to_owned(),
                kind: ImportListKind::Block,
                enabled: false,
            },
            ImportSubscription {
                url: "https://example.invalid/an.txt".to_owned(),
                name: "an".to_owned(),
                kind: ImportListKind::Block,
                enabled: true,
            },
            ImportSubscription {
                url: "https://example.invalid/schon.txt".to_owned(),
                name: "schon".to_owned(),
                kind: ImportListKind::Block,
                enabled: false,
            },
        ];
        let existing: HashSet<String> =
            HashSet::from(["https://example.invalid/schon.txt".to_owned()]);
        let report = count_subscriptions(&subscriptions, &existing, 0);
        assert_eq!(report.new, 2);
        assert_eq!(report.duplicate, 1);
        assert_eq!(report.disabled, 1);
    }

    #[test]
    fn names_lose_their_path() {
        assert_eq!(trim_name("/tmp/a/AdGuardHome.yaml"), "AdGuardHome.yaml");
        assert_eq!(trim_name("C:\\x\\pi-hole.tar.gz"), "pi-hole.tar.gz");
    }

    #[test]
    fn oversized_uploads_are_refused() {
        let big = "A".repeat(MAX_UPLOAD / 3 * 4 + 8);
        assert!(matches!(decode_bytes(&big), Err(ImportError::TooLarge)));
        assert!(matches!(decode_bytes(""), Err(ImportError::BadFile(_))));
    }
}
