//! In-app update checking and the request/status protocol the updater sidecar
//! watches.
//!
//! The web process never talks to the Docker daemon itself — giving the
//! internet-facing DNS/API process a socket would be a needless risk. Instead it
//! only ever *reads* GitHub to learn the latest release and *writes* a small
//! request file onto the persistent data volume. A tiny, isolated updater sidecar
//! (see `deploy/updater/`) mounts the Docker socket, watches that file, performs
//! the pull/recreate/remove, and reports progress back through a status file.
//!
//! Die primaere Quelle fuer Versionsinformationen ist die Docker-Registry
//! (ghcr.io): Tags und Image-Pruefung sind dort ohne Limit oeffentlich. Die
//! GitHub API wird nur noch fuer das Aenderungsprotokoll (Changelog) und den
//! Workflow-Status (Build fertig?) gefragt, und das auch nur einmal, wenn die
//! Registry ein neueres Release findet.
//!
//! GitHub-Limit (ohne Token 60 Anfragen/h je oeffentlicher IP, geteilt mit dem
//! ganzen Netz): erkannt an 403/429 + `x-ratelimit-remaining: 0` oder
//! `retry-after`. Bis zum Reset keine API-Aufrufe, letztes Ergebnis bleibt.
//! Optional `JUSTDNS_GITHUB_TOKEN` (5000/h, dann sparen auch ETags: 304 zaehlt
//! nur mit Token nicht).

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

/// The repository checked for releases, unless `JUSTDNS_UPDATE_REPO` overrides it.
const DEFAULT_REPO: &str = "bonderaustriaAT/JustDNS";
/// Where the persistent data volume is mounted, unless `JUSTDNS_DATA_DIR`
/// overrides it. The update request/status files live under `<data>/update`.
const DEFAULT_DATA_DIR: &str = "/data";
/// How long to wait on a GitHub request before giving up.
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
/// Hard cap on a fetched body, so a hostile or broken endpoint cannot exhaust
/// memory. Tags JSON and a changelog are both well under this.
const MAX_FETCH_BYTES: u64 = 2 * 1024 * 1024;
/// Standard-Registry fuer Release-Images.
const DEFAULT_REGISTRY: &str = "ghcr.io";
/// Dateiname eines nativen Release-Assets: `justdns-<tag>-linux-<arch>.tar.gz`.
const ASSET_PREFIX: &str = "justdns-";
/// Newest release tags checked for a published image per refresh.
const MAX_IMAGE_PROBES: usize = 5;
/// Release workflow; a tag is offered only after its run finished green.
const RELEASE_WORKFLOW: &str = "image.yml";
/// A heartbeat newer than this means the updater sidecar is alive and watching.
const UPDATER_FRESH: Duration = Duration::from_secs(120);
/// Sperre nach GitHub-Limit: mindestens 1 min, hoechstens 65 min (Fenster 1 h).
const MIN_LIMIT_WAIT_MS: u64 = 60 * 1000;
const MAX_LIMIT_WAIT_MS: u64 = 65 * 60 * 1000;

/// A semantic version `major.minor.patch`. Pre-release and build suffixes are
/// rejected on parse, which is exactly how we filter release tags from the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Semver {
    major: u64,
    minor: u64,
    patch: u64,
}

impl Semver {
    /// Parse `1.2.3` or `v1.2.3`. Returns `None` for anything that is not exactly
    /// three dotted integers (so `v1.2.3-rc1`, `latest`, `dev` are all rejected).
    fn parse(tag: &str) -> Option<Self> {
        let core = tag.strip_prefix('v').unwrap_or(tag);
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

/// Whether `candidate` is the same as or newer than `baseline`, by semantic version
/// (a leading `v` is ignored). `None` when either side is not three dotted integers.
/// Used by the cluster-update orchestrator to skip a node already at or beyond the
/// target instead of downgrading it.
#[cfg(test)]
pub(crate) fn version_at_least(candidate: &str, baseline: &str) -> Option<bool> {
    Some(Semver::parse(candidate)? >= Semver::parse(baseline)?)
}

/// Wie [`version_at_least`], aber mit Vorabversionen: `v0.57.6-rc5` wird als das
/// gelesen, was es ist, statt unlesbar zu sein. Die Cluster-Planung entscheidet
/// damit, ob ein Node schon auf oder über dem Ziel steht — ein rc-Node darf nicht
/// durch das Raster fallen und zurückgebaut werden.
pub(crate) fn release_at_least(candidate: &str, baseline: &str) -> Option<bool> {
    Some(Release::parse(candidate)? >= Release::parse(baseline)?)
}

/// The release channel a node follows. `Stable` sees only final releases; `Beta`
/// also sees pre-release tags (`vX.Y.Z-rcN`), so a canary can be rolled out to a
/// test node without moving every install. Chosen per node and never synced
/// across the cluster. Defaults to `Stable`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
}

impl UpdateChannel {
    /// The on-disk / API spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            UpdateChannel::Stable => "stable",
            UpdateChannel::Beta => "beta",
        }
    }

    /// Parse the on-disk / API spelling, case-insensitively.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "stable" => Some(UpdateChannel::Stable),
            "beta" => Some(UpdateChannel::Beta),
            _ => None,
        }
    }
}

/// A release version that may be a pre-release: the `major.minor.patch` core plus
/// an optional `rcN` number. Ordered so a final release outranks its own release
/// candidates (`0.43.2` > `0.43.2-rc2` > `0.43.2-rc1`) and a newer core always
/// wins, which is what the channel-aware "is something newer available" check
/// needs. Unlike [`Semver`] it accepts the `-rcN` suffix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Release {
    core: Semver,
    /// `None` for a final release, `Some(n)` for `-rcN`. A final sorts above every
    /// rc of the same core.
    rc: Option<u64>,
}

impl Release {
    /// Parse `v1.2.3` or `v1.2.3-rcN`. `None` for anything else (an unknown
    /// suffix, a non-numeric rc, or not three dotted integers).
    fn parse(tag: &str) -> Option<Self> {
        let core = tag.strip_prefix('v').unwrap_or(tag);
        let (core, rc) = match core.split_once('-') {
            Some((core, suffix)) => (core, Some(suffix.strip_prefix("rc")?.parse().ok()?)),
            None => (core, None),
        };
        Some(Self {
            core: Semver::parse(core)?,
            rc,
        })
    }

    /// Whether this version belongs to `channel`: stable excludes pre-releases,
    /// beta accepts them.
    fn in_channel(&self, channel: UpdateChannel) -> bool {
        channel == UpdateChannel::Beta || self.rc.is_none()
    }
}

impl Ord for Release {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        self.core
            .cmp(&other.core)
            .then_with(|| match (self.rc, other.rc) {
                (None, None) => Ordering::Equal,
                // A final release is newer than any release candidate of the same core.
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(&b),
            })
    }
}

impl PartialOrd for Release {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Whether a release tag is a pre-release (`vX.Y.Z-rcN`). Only a sidecar new enough
/// to accept the `-rcN` suffix can pull one, so the app gates a beta update on the
/// updater advertising `rc` support before it queues a request the sidecar would
/// silently reject. A tag that does not parse is treated as not a pre-release.
pub fn is_prerelease(tag: &str) -> bool {
    Release::parse(tag).is_some_and(|release| release.rc.is_some())
}

/// Whether `tag` is a well-formed release version (`vX.Y.Z`, optionally with an
/// `-rcN` suffix). The version that reaches the on-disk update request — from
/// the UI, or pinned by a managing node over the peer channel — is validated
/// here, so nothing odd is ever queued for the sidecar.
pub fn is_valid_release(tag: &str) -> bool {
    Release::parse(tag).is_some()
}

/// Geprüfte Update-Stufen, eine Version je Zeile. Liegt neben dieser Datei, damit
/// App und CI denselben Stand lesen.
const BASELINES: &str = include_str!("upgrade-baselines.txt");

/// Was dieser Node als nächstes installieren darf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Direkt auf das neueste Release: der Sprung von hier aus ist geprüft.
    Direct,
    /// Erst auf diese Zwischenstufe. Der direkte Sprung auf das neueste Release
    /// ist von dieser alten Version aus nicht geprüft, der auf die Stufe schon.
    Staged(String),
}

impl Step {
    /// Die Zwischenstufe, falls eine nötig ist.
    pub fn staged(&self) -> Option<&str> {
        match self {
            Step::Direct => None,
            Step::Staged(version) => Some(version),
        }
    }
}

/// Die Stufen aus [`BASELINES`], aufsteigend, mit ihrer Schreibweise. Einmal
/// geparst. Zeilen mit `#` und Unsinn fallen weg; eine leere Liste heißt: keine
/// Bremse, jeder Sprung gilt als geprüft.
fn baselines() -> &'static [(String, Release)] {
    static PARSED: std::sync::OnceLock<Vec<(String, Release)>> = std::sync::OnceLock::new();
    PARSED.get_or_init(|| {
        let mut steps: Vec<(String, Release)> = BASELINES
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .filter_map(|line| Release::parse(line).map(|release| (line.to_owned(), release)))
            .collect();
        steps.sort_by_key(|(_, release)| *release);
        steps
    })
}

/// Welchen Sprung ein Node von `current` auf `latest` machen darf, gemessen an den
/// geprüften Stufen. Reine Funktion, damit die Entscheidung testbar ist.
///
/// `steps` muss aufsteigend sortiert sein (die letzte Zeile ist der Mindeststand);
/// [`baselines`] sortiert deshalb beim Parsen.
///
/// Oberhalb der letzten Stufe gilt der direkte Sprung als geprüft. Darunter kommt
/// die nächsthöhere Stufe, denn nur Stufe zu Stufe ist mit echten Images geprüft.
///
/// Die Funktion sagt nur, wohin es von `current` aus gehen darf — nicht, ob das
/// Ziel überhaupt neuer ist. Ein Aufrufer mit festem Ziel muss selbst prüfen, dass
/// er keinen Node zurückbaut.
/// Eine Version, die sich nicht lesen lässt (Eigenbau, `dev`), bremst nichts: dort
/// gibt es keinen bekannten Stand, von dem aus man rechnen könnte.
fn plan_step(current: &str, latest: &str, steps: &[(String, Release)]) -> Step {
    let (Some(current), Some(latest)) = (Release::parse(current), Release::parse(latest)) else {
        return Step::Direct;
    };
    let Some((_, floor)) = steps.last() else {
        return Step::Direct;
    };
    if current >= *floor {
        return Step::Direct;
    }
    match steps.iter().find(|(_, step)| *step > current) {
        // Die Stufe liegt auf oder über dem Ziel: es gibt nichts dazwischen.
        Some((_, step)) if *step >= latest => Step::Direct,
        Some((tag, _)) => Step::Staged(tag.clone()),
        None => Step::Direct,
    }
}

/// Das Ziel, auf das ein Cluster gemeinsam gehen darf: die niedrigste geprüfte
/// Stufe, die irgendein Node im Cluster braucht, sonst `latest`. So laufen alle
/// Nodes dieselbe Stufenfolge, statt dass ein alter Node zurückbleibt.
/// `versions` sind die laufenden Versionen aller Nodes (die eigene eingeschlossen);
/// unlesbare Werte bremsen nicht.
///
/// Das Ergebnis kann unter der Version einzelner Nodes liegen: wer schon auf oder
/// über dem Ziel steht, wird vom Aufrufer übersprungen, nicht zurückgebaut. Ein
/// Cluster mit weit auseinanderliegenden Nodes steht deshalb nach einem Lauf
/// weiterhin auf mehreren Versionen und braucht mehrere Läufe.
pub fn cluster_target<'a>(versions: impl IntoIterator<Item = &'a str>, latest: &str) -> String {
    cluster_target_from(versions, latest, baselines())
}

/// [`cluster_target`] gegen eine übergebene Stufenliste, damit die Entscheidung
/// ohne die ausgelieferte Datei testbar ist.
fn cluster_target_from<'a>(
    versions: impl IntoIterator<Item = &'a str>,
    latest: &str,
    steps: &[(String, Release)],
) -> String {
    let mut best: Option<(&str, Release)> = None;
    for version in versions {
        let Step::Staged(tag) = plan_step(version, latest, steps) else {
            continue;
        };
        // Die Stufe stammt aus `steps`, der geparste Wert liegt dort schon daneben.
        let Some((tag, release)) = steps.iter().find(|(name, _)| *name == tag) else {
            continue;
        };
        if best.is_none_or(|(_, lowest)| *release < lowest) {
            best = Some((tag.as_str(), *release));
        }
    }
    best.map_or_else(|| latest.to_owned(), |(tag, _)| tag.to_owned())
}

/// The cached result of the most recent check.
#[derive(Clone, Default)]
struct Cached {
    /// The highest release tag seen (e.g. `v0.10.0`), as GitHub spells it.
    latest: Option<String>,
    /// The `CHANGELOG.md` section for `latest`, as Markdown (EN).
    notes: Option<String>,
    /// The `CHANGELOG.de.md` section for `latest`, as Markdown (DE).
    notes_de: Option<String>,
    /// A link a human can open to read about the release.
    release_url: Option<String>,
    /// When the last check completed, in milliseconds since the Unix epoch.
    checked_at_ms: Option<u64>,
    /// The error from the last check, or `None` when it succeeded.
    error: Option<String>,
    /// Kanal, fuer den `latest` ermittelt wurde.
    channel: Option<UpdateChannel>,
    /// GitHub-Limit aktiv bis (ms seit Epoch).
    rate_limited_until_ms: Option<u64>,
}

/// A read-only view of the last check, for the API handler to shape into JSON.
pub struct UpdateCheck {
    pub current: String,
    pub latest: Option<String>,
    pub update_available: bool,
    pub notes: Option<String>,
    pub notes_de: Option<String>,
    pub release_url: Option<String>,
    pub checked_at_ms: Option<u64>,
    pub error: Option<String>,
    /// The channel this node follows; what `latest` was selected from.
    pub channel: UpdateChannel,
    /// GitHub-Limit erreicht: naechster Versuch ab (ms seit Epoch).
    pub rate_limited_until_ms: Option<u64>,
    /// Gesetzt, wenn dieser Stand zu alt fuer den direkten Sprung ist: die
    /// geprüfte Zwischenstufe, die ein Update statt `latest` installiert.
    pub next_step: Option<String>,
}

/// Progress reported by the updater sidecar through `<update>/status.json`.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    /// `checking`, `pulling`, `recreating`, `done`, `failed` or `rolled_back`.
    pub phase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The version the sidecar is moving to, so the UI can confirm the target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at_ms: Option<u64>,
    /// macvlan/ipvlan addresses before the recreate, set only when they changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip_before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip_after: Option<String>,
}

/// What the web process writes for the sidecar to act on: pull `version` and
/// recreate the JustDNS service. Only a version string crosses this boundary —
/// the sidecar builds the image name from its own fixed repository, so a
/// compromised app cannot make it pull or delete an arbitrary image.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateRequest<'a> {
    version: &'a str,
    requested_by: &'a str,
    requested_at_ms: u64,
}

/// Was die App für eine Vorabprüfung schreibt (`<update>/check-request.json`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckRequest<'a> {
    version: &'a str,
    token: &'a str,
    requested_at_ms: u64,
}

/// Ein Netz des JustDNS-Containers laut Vorabprüfung.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckNetwork {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub driver: String,
    #[serde(default)]
    pub ip: String,
    /// IP ist fest oder wird beim Update festgeschrieben.
    #[serde(default)]
    pub fixed: bool,
}

/// Ergebnis der Vorabprüfung des Sidecars (`<update>/check.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckReport {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub target_version: String,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub problems: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub container: String,
    #[serde(default)]
    pub api: String,
    #[serde(default)]
    pub networks: Vec<CheckNetwork>,
    #[serde(default)]
    pub checked_at_ms: u64,
}

/// Container-ID aus dem Hostnamen (Docker setzt ihn auf die kurze ID, 12 Hex).
/// `None` bei eigenem Hostnamen oder außerhalb von Docker.
pub fn container_id() -> Option<u64> {
    static ID: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        let name = std::fs::read_to_string("/etc/hostname").ok()?;
        parse_container_id(name.trim())
    })
}

/// Unraid (dockerMan) setzt `HOST_OS=Unraid` in jedem Container.
pub fn on_unraid() -> bool {
    std::env::var("HOST_OS").is_ok_and(|os| os.eq_ignore_ascii_case("unraid"))
}

fn parse_container_id(name: &str) -> Option<u64> {
    if name.len() != 12 || !name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    u64::from_str_radix(name, 16).ok()
}

/// The sidecar's heartbeat (`<update>/updater.json`). Besides the timestamp it
/// lists the capabilities this updater understands, so the app can tell a current
/// sidecar from an older one. An older sidecar writes only `{"ts":…}`, so `features`
/// defaults to empty and every capability reads as unsupported.
#[derive(Deserialize, Default)]
struct UpdaterHeartbeat {
    #[serde(default)]
    features: Vec<String>,
}

/// Woher die Liste der angebotenen Versionen kommt. Beide Quellen liefern nur
/// Tags, zu denen das Artefakt wirklich veroeffentlicht ist, damit die Anzeige
/// kein Ziel anbietet, das niemand installieren kann.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ReleaseSource {
    /// Container-Installation: Image-Tags aus der Registry, kein API-Limit.
    #[default]
    Registry,
    /// Native Installation: Release-Assets mit passendem Tarball je Architektur.
    Assets,
}

impl ReleaseSource {
    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "registry" | "image" => Some(Self::Registry),
            "assets" | "asset" | "native" => Some(Self::Assets),
            _ => None,
        }
    }
}

/// Architektur im Asset-Namen (`amd64`, `arm64`); sonst die Rust-Bezeichnung.
fn asset_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    }
}

/// Checks GitHub for newer releases and mediates the on-disk update protocol.
/// Cheap to share behind an `Arc`; the cached result sits behind an `RwLock`.
pub struct UpdateChecker {
    repo: String,
    /// Image path in the registry, e.g. `owner/justdns`.
    image: String,
    /// Woher die Versionsliste kommt (Registry oder Release-Assets).
    source: ReleaseSource,
    current_raw: String,
    data_dir: PathBuf,
    cache: RwLock<Cached>,
    gh: GithubClient,
}

/// Zugriff auf die GitHub API: optionales Token, ETags, Sperre nach Limit.
#[derive(Default)]
struct GithubClient {
    token: Option<String>,
    /// URL -> (ETag, Body) der letzten 200-Antwort.
    etags: Mutex<HashMap<String, (String, String)>>,
    /// 0 = kein Limit, sonst Sperre bis (ms seit Epoch).
    limited_until_ms: AtomicU64,
    /// Letzte bekannte Release-Runs, fuer die Zeit des Limits.
    last_runs: Mutex<Option<HashMap<String, bool>>>,
}

impl GithubClient {
    fn from_env() -> Self {
        Self {
            token: std::env::var("JUSTDNS_GITHUB_TOKEN")
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty()),
            ..Self::default()
        }
    }

    /// Sperre aktiv: bis wann.
    fn limited_until(&self, now: u64) -> Option<u64> {
        let until = self.limited_until_ms.load(Ordering::Relaxed);
        (until > now).then_some(until)
    }
}

/// Fehler einer GitHub-Anfrage.
#[derive(Debug, PartialEq, Eq)]
enum GhError {
    /// Limit erreicht, Sperre bis (ms seit Epoch).
    Limited(u64),
    Other(String),
}

/// Ende der Sperre, wenn die Antwort ein GitHub-Limit ist. Ein gewoehnliches 403
/// (ohne Limit-Header) ist kein Limit.
fn rate_limit_until(
    status: u16,
    remaining: Option<&str>,
    reset_s: Option<&str>,
    retry_after_s: Option<&str>,
    now: u64,
) -> Option<u64> {
    if status != 403 && status != 429 {
        return None;
    }
    let retry = retry_after_s
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|s| now.saturating_add(s.saturating_mul(1000)));
    let exhausted = remaining.is_some_and(|v| v.trim() == "0");
    if retry.is_none() && !exhausted && status != 429 {
        return None;
    }
    let at = retry
        .or_else(|| {
            reset_s
                .and_then(|v| v.trim().parse::<u64>().ok())
                .map(|s| s.saturating_mul(1000))
        })
        .unwrap_or(now + MAX_LIMIT_WAIT_MS);
    Some(at.clamp(now + MIN_LIMIT_WAIT_MS, now + MAX_LIMIT_WAIT_MS))
}

/// Ob ein Tag angeboten wird. `strict` (Runs wegen Limit unbekannt): nur Tags mit
/// bekanntem gruenem Lauf, sonst koennte ein Image vor Ende des Release-Laufs kommen.
fn tag_gate(run: Option<bool>, strict: bool, image: impl FnOnce() -> Option<bool>) -> Option<bool> {
    if run == Some(false) || (strict && run.is_none()) {
        return Some(false);
    }
    release_state(run, image())
}

impl UpdateChecker {
    /// Build a checker for the running `version`, taking the repository and data
    /// directory from the environment (with the compiled-in defaults).
    pub fn from_env(version: &str) -> Self {
        let repo = std::env::var("JUSTDNS_UPDATE_REPO")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_REPO.to_owned());
        let data_dir = std::env::var("JUSTDNS_DATA_DIR")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_DATA_DIR));
        // Image follows the repo name (registry paths are lowercase).
        let image = std::env::var("JUSTDNS_UPDATE_IMAGE")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| repo.to_lowercase());
        // Quelle setzt der Installationsweg, nicht der Nutzer in der UI: ein
        // nativer Installer traegt `assets` in die Umgebungsdatei ein.
        let source = std::env::var("JUSTDNS_UPDATE_SOURCE")
            .ok()
            .and_then(|value| ReleaseSource::parse(&value))
            .unwrap_or_default();
        Self {
            current_raw: version.to_owned(),
            image,
            source,
            repo,
            data_dir,
            cache: RwLock::new(Cached::default()),
            gh: GithubClient::from_env(),
        }
    }

    /// The release channel this node follows, read from `<data>/update/channel`.
    /// Falls back to the `JUSTDNS_UPDATE_CHANNEL` environment variable, then to
    /// `Stable`. Deliberately per node (stored on the node's own data volume) and
    /// never synced across the cluster, so a single node can run beta.
    pub fn channel(&self) -> UpdateChannel {
        if let Ok(text) = std::fs::read_to_string(self.channel_path()) {
            if let Some(channel) = UpdateChannel::parse(&text) {
                return channel;
            }
        }
        std::env::var("JUSTDNS_UPDATE_CHANNEL")
            .ok()
            .and_then(|value| UpdateChannel::parse(&value))
            .unwrap_or_default()
    }

    /// Set this node's channel and persist it to the data volume (atomic replace).
    pub fn set_channel(&self, channel: UpdateChannel) -> std::io::Result<()> {
        let dir = self.update_dir();
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join("channel.tmp");
        std::fs::write(&tmp, channel.as_str())?;
        std::fs::rename(tmp, self.channel_path())
    }

    /// Where this node's channel choice is stored.
    fn channel_path(&self) -> PathBuf {
        self.update_dir().join("channel")
    }

    /// The running version string, as reported to the UI.
    pub fn current_version(&self) -> &str {
        &self.current_raw
    }

    /// The persistent data directory the update protocol files live under.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// The directory holding the request/status/heartbeat files.
    fn update_dir(&self) -> PathBuf {
        self.data_dir.join("update")
    }

    /// A sensible, persistent default for the pre-update backup: under the data
    /// volume (which survives a container recreate), stamped with version and time
    /// so repeated updates never clobber one another.
    pub fn default_backup_path(&self) -> String {
        let version = self.current_raw.trim_start_matches('v');
        let stamp = now_ms();
        self.data_dir
            .join("backups")
            .join(format!("justdns-backup-{version}-{stamp}.json"))
            .to_string_lossy()
            .into_owned()
    }

    /// Whether `path` sits inside the data volume with no `..` escape — the only
    /// place a server-written backup is allowed to land, so it is actually
    /// persistent and cannot be aimed elsewhere on the host. The check is
    /// component-wise (so `/data2/x` is not "under" `/data`), which also rejects a
    /// relative path, since it cannot start with the absolute data directory.
    pub fn is_within_data(&self, path: &Path) -> bool {
        path.starts_with(&self.data_dir)
            && !path
                .components()
                .any(|component| matches!(component, std::path::Component::ParentDir))
    }

    /// Where an admin-requested pre-update backup may be written: only a plain file
    /// name under `<data>/backups/`. A full path is accepted only when its parent is
    /// exactly that directory (the UI sends the suggested default). An existing file
    /// (or symlink) is never overwritten, and a `backups` directory that resolves
    /// outside the data volume (symlink) is refused.
    pub fn user_backup_path(&self, requested: &str) -> Result<PathBuf, String> {
        let dir = self.data_dir.join("backups");
        let requested = Path::new(requested.trim());
        let name = match requested.parent() {
            Some(parent) if parent.as_os_str().is_empty() || parent == dir => requested.file_name(),
            _ => None,
        };
        let name = name
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty() && !n.starts_with('.') && !n.contains(['/', '\\']))
            .ok_or_else(|| format!("the backup must be a file name under {}", dir.display()))?;
        if dir.exists() {
            let real_dir = dir.canonicalize().map_err(|e| e.to_string())?;
            let real_data = self.data_dir.canonicalize().map_err(|e| e.to_string())?;
            if !real_dir.starts_with(&real_data) {
                return Err("the backups directory points outside the data volume".to_owned());
            }
        }
        let path = dir.join(name);
        if std::fs::symlink_metadata(&path).is_ok() {
            return Err(format!("{} already exists", path.display()));
        }
        Ok(path)
    }

    /// The last check, combined with whether that version is actually an upgrade.
    pub fn snapshot(&self) -> UpdateCheck {
        let cached = self
            .cache
            .read()
            .expect("update cache not poisoned")
            .clone();
        self.view(cached)
    }

    fn view(&self, cached: Cached) -> UpdateCheck {
        // Compare with pre-release awareness so a beta node running vX.Y.Z-rcN also
        // sees the final vX.Y.Z (and a later rc) as newer.
        let update_available = match (
            Release::parse(&self.current_raw),
            cached.latest.as_deref().and_then(Release::parse),
        ) {
            (Some(current), Some(latest)) => latest > current,
            _ => false,
        };
        let next_step = cached
            .latest
            .as_deref()
            .filter(|_| update_available)
            .map(|latest| self.step_to(latest));
        UpdateCheck {
            current: self.current_raw.clone(),
            latest: cached.latest,
            update_available,
            notes: cached.notes,
            notes_de: cached.notes_de,
            release_url: cached.release_url,
            checked_at_ms: cached.checked_at_ms,
            error: cached.error,
            channel: self.channel(),
            rate_limited_until_ms: cached.rate_limited_until_ms.filter(|until| *until > now_ms()),
            next_step: next_step.and_then(|step| step.staged().map(str::to_owned)),
        }
    }

    /// Welchen Sprung dieser Node auf `target` machen darf: direkt oder erst auf
    /// eine geprüfte Zwischenstufe. Der Weg vom Knopf bis zur Anfrage an den
    /// Sidecar geht hierdurch, damit nie ein ungeprüfter Sprung gestellt wird.
    pub fn step_to(&self, target: &str) -> Step {
        plan_step(&self.current_raw, target, baselines())
    }

    /// Ask GitHub for the newest release tag and its changelog, caching the
    /// result. Blocking — call it from a background thread or `spawn_blocking`,
    /// never on the async runtime. Always records a timestamp; on failure it keeps
    /// the previous `latest`/`notes` and just stores the error.
    pub fn refresh(&self) -> UpdateCheck {
        let channel = self.channel();
        // Registry hat kein Limit, daher wird immer gefragt. Das GitHub-Limit
        // betrifft nur Workflow-Status und Changelog und wird in fetch_latest
        // per best-effort behandelt.
        match self.fetch_latest(channel) {
            Ok((tag, notes, notes_de)) => {
                justdns_journal::transition(
                    justdns_journal::Area::Updater,
                    "check",
                    true,
                    "check",
                    format!("release check ok again, latest {tag}"),
                );
                let mut cache = self.cache.write().expect("update cache not poisoned");
                cache.release_url = Some(format!("https://github.com/{}/tree/{tag}", self.repo));
                cache.latest = Some(tag);
                cache.notes = notes;
                cache.notes_de = notes_de;
                cache.checked_at_ms = Some(now_ms());
                cache.error = None;
                cache.channel = Some(channel);
                cache.rate_limited_until_ms = self.gh.limited_until(now_ms());
            }
            Err(GhError::Limited(until)) => {
                // Kein Fehler: GitHub bremst, das letzte gute Ergebnis bleibt.
                debug!(until_ms = until, "GitHub rate limit, keeping the last result");
                let mut cache = self.cache.write().expect("update cache not poisoned");
                cache.checked_at_ms = Some(now_ms());
                cache.rate_limited_until_ms = Some(until);
                if cache.channel != Some(channel) {
                    // Ergebnis des anderen Kanals nie anbieten.
                    cache.latest = None;
                    cache.notes = None;
                    cache.notes_de = None;
                    cache.release_url = None;
                    cache.channel = Some(channel);
                }
            }
            Err(GhError::Other(error)) => {
                warn!(%error, "update check failed");
                justdns_journal::transition(
                    justdns_journal::Area::Updater,
                    "check",
                    false,
                    "check",
                    format!("release check failed: {error}"),
                );
                let mut cache = self.cache.write().expect("update cache not poisoned");
                cache.checked_at_ms = Some(now_ms());
                cache.error = Some(error);
                cache.rate_limited_until_ms = None;
            }
        }
        self.snapshot()
    }

    /// Fetch the highest release tag for `channel` and the changelog section for
    /// it. Stable considers only final releases; beta also considers `-rcN` tags.
    ///
    /// Primaer: Tags aus der Docker-Registry (ghcr.io, kein Limit). Die GitHub
    /// API wird nur fuer den Workflow-Status und das Aenderungsprotokoll gefragt,
    /// und das auch nur, wenn ein neueres Release gefunden wurde. So fallen statt
    /// 4-6 GitHub-Aufrufe pro Check nur noch 0-1 an.
    fn fetch_latest(&self, channel: UpdateChannel) -> Result<(String, Option<String>, Option<String>), GhError> {
        let tags: Vec<String> = self.source_tags()?;
        let mut candidates: Vec<(Release, &String)> = tags
            .iter()
            .filter_map(|tag| Release::parse(tag).map(|parsed| (parsed, tag)))
            .filter(|(parsed, _)| parsed.in_channel(channel))
            .collect();
        if candidates.is_empty() {
            return Err(GhError::Other("no release tags found".to_owned()));
        }
        candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
        // Beide Quellen listen nur veroeffentlichte Artefakte (Image-Tag bzw.
        // Release-Asset), ein separater Nachschlag je Tag entfaellt. Der Workflow-Status
        // (Build komplett und gruen) wird weiterhin geprueft, damit ein Tag,
        // dessen Build noch laeuft oder fehlgeschlagen ist, nicht angeboten wird.
        let names: Vec<&str> = candidates.iter().map(|(_, name)| name.as_str()).collect();
        let (runs, strict) = self.release_runs();
        let latest = match pick_published(&names, MAX_IMAGE_PROBES, |tag| {
            let run = runs.as_ref().and_then(|r| r.get(tag).copied());
            tag_gate(run, strict, || {
                // Artefakt ist da, sonst stuende der Tag nicht in der Liste.
                Some(true)
            })
        }) {
            Some(tag) => tag.to_owned(),
            None => match self.gh.limited_until(now_ms()) {
                Some(until) if strict => return Err(GhError::Limited(until)),
                _ => {
                    let what = match self.source {
                        ReleaseSource::Registry => "no release image published yet",
                        ReleaseSource::Assets => "no release asset published yet",
                    };
                    return Err(GhError::Other(what.to_owned()));
                }
            },
        };

        let notes = self.fetch_changelog_file(&latest, "CHANGELOG.md").unwrap_or_else(|error| {
            debug!(%error, tag = %latest, "changelog (en) unavailable");
            None
        });
        let notes_de = self.fetch_changelog_file(&latest, "CHANGELOG.de.md").unwrap_or_else(|error| {
            debug!(%error, tag = %latest, "changelog (de) unavailable");
            None
        });
        Ok((latest, notes, notes_de))
    }

    /// Recent release runs per tag: `true` = finished green. `None`: unknown.
    /// Zweiter Wert `true` = Limit: letzte bekannte Runs, unbekannte Tags sperren.
    fn release_runs(&self) -> (Option<HashMap<String, bool>>, bool) {
        let url = format!(
            "https://api.github.com/repos/{}/actions/workflows/{RELEASE_WORKFLOW}/runs?event=push&per_page=30",
            self.repo
        );
        match self.gh_get(&url) {
            Ok(body) => {
                let runs = parse_runs(&body);
                if runs.is_some() {
                    *self.gh.last_runs.lock().expect("runs cache not poisoned") = runs.clone();
                }
                (runs, false)
            }
            Err(GhError::Limited(_)) => {
                (self.gh.last_runs.lock().expect("runs cache not poisoned").clone(), true)
            }
            Err(GhError::Other(error)) => {
                debug!(%error, "release runs unavailable");
                (None, false)
            }
        }
    }

    /// Host und Image-Pfad aus `self.image` trennen. Enthaelt der Wert einen
    /// Host-Teil (Punkt oder Doppelpunkt vor dem ersten `/`), wird dieser als
    /// Registry verwendet; sonst Fallback auf `ghcr.io`.
    fn registry_host_and_path(&self) -> (&str, &str) {
        if let Some(pos) = self.image.find('/') {
            let candidate = &self.image[..pos];
            if candidate.contains('.') || candidate.contains(':') {
                return (candidate, &self.image[pos + 1..]);
            }
        }
        (DEFAULT_REGISTRY, &self.image)
    }

    /// `true` wenn die Registry lokal ist (kein Punkt im Host oder `localhost`).
    fn registry_is_local(&self) -> bool {
        let (host, _) = self.registry_host_and_path();
        let name = host.split(':').next().unwrap_or(host);
        !name.contains('.') || name == "localhost"
    }

    /// Schema-Prefix (`http` fuer lokale, `https` fuer oeffentliche Registries).
    fn registry_scheme(&self) -> &'static str {
        if self.registry_is_local() { "http" } else { "https" }
    }

    /// Anonymer Pull-Token der Registry. Lokale Registries brauchen keinen.
    fn registry_token(&self) -> Option<String> {
        if self.registry_is_local() {
            return Some(String::new());
        }
        let agent = format!("justdns/{}", self.current_raw);
        let (host, _) = self.registry_host_and_path();
        let token_url = format!(
            "https://{host}/token?scope=repository:{}:pull",
            self.image
        );
        let response = ureq::get(&token_url)
            .config()
            .timeout_global(Some(FETCH_TIMEOUT))
            .build()
            .header("User-Agent", &agent)
            .call()
            .ok()?;
        let mut body = String::new();
        response
            .into_body()
            .into_reader()
            .take(64 * 1024)
            .read_to_string(&mut body)
            .ok()?;
        serde_json::from_str::<RegistryToken>(&body).ok().map(|t| t.token)
    }

    /// Die Versionsliste der eingestellten Quelle.
    fn source_tags(&self) -> Result<Vec<String>, GhError> {
        match self.source {
            ReleaseSource::Registry => self
                .registry_tags()
                .ok_or_else(|| GhError::Other("registry not reachable".to_owned())),
            ReleaseSource::Assets => self.asset_tags(),
        }
    }

    /// Tags, zu denen ein Tarball fuer diese Architektur am Release haengt.
    /// Laeuft ueber `gh_get`, also mit ETag-Cache und derselben Limit-Sperre wie
    /// die uebrigen GitHub-Aufrufe.
    fn asset_tags(&self) -> Result<Vec<String>, GhError> {
        // Bewusst 30 statt 100: `gh_get` schneidet bei MAX_FETCH_BYTES ab statt zu
        // scheitern, und 100 Releases mit je mehreren Assets kommen dieser Grenze
        // nahe. Ein abgeschnittener Rumpf waere nicht lesbar und wuerde den
        // Update-Hinweis still verstummen lassen. Fuer die hoechste Version
        // reichen die neuesten Eintraege, GitHub liefert absteigend.
        let url = format!(
            "https://api.github.com/repos/{}/releases?per_page=30",
            self.repo
        );
        let body = self.gh_get(&url)?;
        parse_release_assets(&body, asset_arch())
            .ok_or_else(|| GhError::Other("release list unreadable".to_owned()))
    }

    /// Tags aus der Registry (ohne GitHub-API-Limit). `None`: nicht erreichbar.
    fn registry_tags(&self) -> Option<Vec<String>> {
        let token = self.registry_token()?;
        let (host, path) = self.registry_host_and_path();
        let scheme = self.registry_scheme();
        let url = format!("{scheme}://{host}/v2/{path}/tags/list?n=1000");
        let mut req = ureq::get(&url)
            .config()
            .timeout_global(Some(FETCH_TIMEOUT))
            .build()
            .header("User-Agent", &format!("justdns/{}", self.current_raw));
        if !token.is_empty() {
            req = req.header("Authorization", &format!("Bearer {token}"));
        }
        let response = req.call().ok()?;
        let mut body = String::new();
        response
            .into_body()
            .into_reader()
            .take(MAX_FETCH_BYTES)
            .read_to_string(&mut body)
            .ok()?;
        parse_registry_tags(&body)
    }

    /// Whether the image for `tag` is in the registry. `None`: unknown.
    #[allow(dead_code)]
    fn image_published(&self, tag: &str) -> Option<bool> {
        let agent = format!("justdns/{}", self.current_raw);
        let token = self.registry_token()?;
        let (host, path) = self.registry_host_and_path();
        let scheme = self.registry_scheme();
        let manifest_url = format!("{scheme}://{host}/v2/{path}/manifests/{tag}");
        let mut req = ureq::head(&manifest_url)
            .config()
            .timeout_global(Some(FETCH_TIMEOUT))
            .http_status_as_error(false)
            .build()
            .header("User-Agent", &agent)
            .header(
                "Accept",
                "application/vnd.oci.image.index.v1+json,                  application/vnd.docker.distribution.manifest.list.v2+json,                  application/vnd.oci.image.manifest.v1+json,                  application/vnd.docker.distribution.manifest.v2+json",
            );
        if !token.is_empty() {
            req = req.header("Authorization", &format!("Bearer {token}"));
        }
        let result = req.call();
        match result {
            Ok(response) if response.status().is_success() => Some(true),
            Ok(response) if response.status().as_u16() == 404 => Some(false),
            Ok(response) => {
                debug!(status = %response.status(), %tag, "registry check inconclusive");
                None
            }
            Err(error) => {
                debug!(%error, %tag, "registry unreachable");
                None
            }
        }
    }

    /// Changelog-Abschnitt fuer `tag` aus der angegebenen Datei holen.
    fn fetch_changelog_file(&self, tag: &str, file: &str) -> Result<Option<String>, String> {
        let url = format!(
            "https://raw.githubusercontent.com/{}/{tag}/{file}",
            self.repo
        );
        let text = self.get(&url)?;
        Ok(changelog_section(&text, tag))
    }

    /// GET an die GitHub API: Sperre nach Limit, ETag, optionales Token.
    fn gh_get(&self, url: &str) -> Result<String, GhError> {
        let now = now_ms();
        if let Some(until) = self.gh.limited_until(now) {
            return Err(GhError::Limited(until));
        }
        let agent = format!("justdns/{}", self.current_raw);
        let mut request = ureq::get(url)
            .config()
            .timeout_global(Some(FETCH_TIMEOUT))
            .http_status_as_error(false)
            .build()
            .header("User-Agent", &agent)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(token) = &self.gh.token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        let cached = self.gh.etags.lock().expect("etag cache not poisoned").get(url).cloned();
        if let Some((etag, _)) = &cached {
            request = request.header("If-None-Match", etag);
        }
        let response = request.call().map_err(|error| GhError::Other(error.to_string()))?;
        let status = response.status().as_u16();
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        let etag = header("etag");
        let limit = rate_limit_until(
            status,
            header("x-ratelimit-remaining").as_deref(),
            header("x-ratelimit-reset").as_deref(),
            header("retry-after").as_deref(),
            now,
        );
        if status == 304 {
            return cached
                .map(|(_, body)| body)
                .ok_or_else(|| GhError::Other("http status: 304".to_owned()));
        }
        if let Some(until) = limit {
            self.gh.limited_until_ms.store(until, Ordering::Relaxed);
            return Err(GhError::Limited(until));
        }
        if !(200..300).contains(&status) {
            return Err(GhError::Other(format!("http status: {status}")));
        }
        let mut body = String::new();
        response
            .into_body()
            .into_reader()
            .take(MAX_FETCH_BYTES)
            .read_to_string(&mut body)
            .map_err(|error| GhError::Other(error.to_string()))?;
        if let Some(etag) = etag {
            self.gh
                .etags
                .lock()
                .expect("etag cache not poisoned")
                .insert(url.to_owned(), (etag, body.clone()));
        }
        Ok(body)
    }

    /// GET `url` as text, with a timeout, a size cap and a courteous User-Agent
    /// (the GitHub API rejects requests without one).
    fn get(&self, url: &str) -> Result<String, String> {
        let agent = format!("justdns/{}", self.current_raw);
        let response = ureq::get(url)
            .config()
            .timeout_global(Some(FETCH_TIMEOUT))
            .build()
            .header("User-Agent", &agent)
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(|error| error.to_string())?;
        let mut body = String::new();
        response
            .into_body()
            .into_reader()
            .take(MAX_FETCH_BYTES)
            .read_to_string(&mut body)
            .map_err(|error| error.to_string())?;
        Ok(body)
    }

    /// Whether the updater sidecar is present and watching, judged by a fresh
    /// heartbeat file. When absent, the UI offers the guided-command fallback
    /// instead of a one-click update.
    pub fn updater_present(&self) -> bool {
        let heartbeat = self.update_dir().join("updater.json");
        let Ok(meta) = std::fs::metadata(&heartbeat) else {
            return false;
        };
        let Ok(modified) = meta.modified() else {
            return false;
        };
        modified
            .elapsed()
            .map(|age| age < UPDATER_FRESH)
            .unwrap_or(false)
    }

    /// Letztes Lebenszeichen des Sidecars (Änderungszeit des Heartbeats), auch veraltet.
    pub fn updater_beat_ms(&self) -> Option<u64> {
        let modified = std::fs::metadata(self.update_dir().join("updater.json"))
            .ok()?
            .modified()
            .ok()?;
        let ms = modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
        u64::try_from(ms).ok()
    }

    /// Whether the running updater sidecar advertises support for pre-release
    /// (`-rc`) versions. Read from the heartbeat's `features`. An older sidecar that
    /// predates this signal writes only a bare heartbeat, so this reads `false` and
    /// the app refuses to queue a beta update the sidecar would silently reject
    /// (leaving a cluster rollout waiting on a node that never comes back).
    pub fn updater_supports_rc(&self) -> bool {
        self.updater_supports("rc")
    }

    /// Sidecar meldet die Fähigkeit `feature` im Heartbeat (`rc`, `clone`, `check`, …).
    pub fn updater_supports(&self, feature: &str) -> bool {
        if !self.updater_present() {
            return false;
        }
        let heartbeat = self.update_dir().join("updater.json");
        let Ok(text) = std::fs::read_to_string(heartbeat) else {
            return false;
        };
        serde_json::from_str::<UpdaterHeartbeat>(&text)
            .map(|beat| beat.features.iter().any(|known| known == feature))
            .unwrap_or(false)
    }

    /// Vorabprüfung beim Sidecar anfordern. Gleicher Token wartet schon: nichts tun.
    pub fn request_check(&self, version: &str, token: &str) -> std::io::Result<()> {
        let dir = self.update_dir();
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("check-request.json");
        // Wartend oder schon in Arbeit (.running): nicht neu anfragen.
        for name in ["check-request.json", "check-request.running"] {
            if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
                let waiting = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|value| value.get("token").and_then(|t| t.as_str()).map(str::to_owned));
                if waiting.as_deref() == Some(token) {
                    return Ok(());
                }
            }
        }
        let request = CheckRequest {
            version,
            token,
            requested_at_ms: now_ms(),
        };
        let json = serde_json::to_vec_pretty(&request)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        let tmp = dir.join("check-request.json.tmp");
        std::fs::write(&tmp, &json)?;
        std::fs::rename(tmp, path)
    }

    /// Letztes Ergebnis der Vorabprüfung, falls vorhanden.
    pub fn check_report(&self) -> Option<UpdateCheckReport> {
        let text = std::fs::read_to_string(self.update_dir().join("check.json")).ok()?;
        let mut report: UpdateCheckReport = serde_json::from_str(&text).ok()?;
        // Sidecar-Text begrenzen, bevor er ins Journal und an die Hauptnode geht.
        for list in [&mut report.problems, &mut report.warnings] {
            list.truncate(10);
            for line in list.iter_mut() {
                if line.len() > 300 {
                    let mut cut = 300;
                    while !line.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    line.truncate(cut);
                }
            }
        }
        report.networks.truncate(16);
        Some(report)
    }

    /// The sidecar's latest progress report, if any.
    pub fn progress(&self) -> Option<UpdateProgress> {
        let status = self.update_dir().join("status.json");
        let text = std::fs::read_to_string(status).ok()?;
        let progress: UpdateProgress = serde_json::from_str(&text).ok()?;
        note_phase(&progress);
        Some(progress)
    }

    /// Ask the sidecar to pull `version` and recreate the JustDNS service. The
    /// sidecar prunes older images on its own afterwards, keeping the new version
    /// and its immediate predecessor, so there is no separate cleanup request.
    pub fn request_update(&self, version: &str, requested_by: &str) -> std::io::Result<()> {
        let dir = self.update_dir();
        std::fs::create_dir_all(&dir)?;
        let request = UpdateRequest {
            version,
            requested_by,
            requested_at_ms: now_ms(),
        };
        let json = serde_json::to_vec_pretty(&request)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        // Atomic replace, so the sidecar never reads a half-written request.
        let tmp = dir.join("request.json.tmp");
        std::fs::write(&tmp, &json)?;
        std::fs::rename(tmp, dir.join("request.json"))
    }
}

/// Anonymous pull token from the registry.
#[derive(Deserialize)]
struct RegistryToken {
    token: String,
}

/// Newest tag (list sorted newest first) whose image is published. Only a
/// definite "missing" skips a tag; unknown counts as published. After `max`
/// missing tags nothing is offered.
fn pick_published<'a>(
    tags: &[&'a str],
    max: usize,
    mut published: impl FnMut(&str) -> Option<bool>,
) -> Option<&'a str> {
    tags.iter()
        .take(max)
        .find(|tag| published(tag) != Some(false))
        .copied()
}

/// Run state wins over the image probe; both unknown counts as published.
fn release_state(run: Option<bool>, image: Option<bool>) -> Option<bool> {
    match (run, image) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), _) => Some(true),
        (None, image) => image,
    }
}

#[derive(Deserialize)]
struct WorkflowRuns {
    workflow_runs: Vec<WorkflowRun>,
}

#[derive(Deserialize)]
struct WorkflowRun {
    head_branch: Option<String>,
    status: Option<String>,
    conclusion: Option<String>,
}

/// Newest run per tag (API lists newest first): done = completed + success.
fn parse_runs(body: &str) -> Option<HashMap<String, bool>> {
    let runs: WorkflowRuns = serde_json::from_str(body).ok()?;
    let mut out = HashMap::new();
    for run in runs.workflow_runs {
        let Some(tag) = run.head_branch else { continue };
        let done = run.status.as_deref() == Some("completed")
            && run.conclusion.as_deref() == Some("success");
        out.entry(tag).or_insert(done);
    }
    Some(out)
}

/// Tag-Liste der Registry (`/v2/<image>/tags/list`).
fn parse_registry_tags(body: &str) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    struct TagList {
        #[serde(default)]
        tags: Option<Vec<String>>,
    }
    serde_json::from_str::<TagList>(body).ok()?.tags
}
/// Tags aus der Release-Liste, zu denen ein Tarball fuer `arch` haengt. Entwuerfe
/// bleiben aussen vor: ihre Assets sind nicht oeffentlich abrufbar.
fn parse_release_assets(body: &str, arch: &str) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    struct Asset {
        #[serde(default)]
        name: String,
    }
    #[derive(Deserialize)]
    struct Release {
        #[serde(default)]
        tag_name: String,
        #[serde(default)]
        draft: bool,
        #[serde(default)]
        assets: Vec<Asset>,
    }
    let releases: Vec<Release> = serde_json::from_str(body).ok()?;
    Some(
        releases
            .into_iter()
            .filter(|release| !release.draft && !release.tag_name.is_empty())
            .filter(|release| {
                let wanted = format!("{ASSET_PREFIX}{}-linux-{arch}.tar.gz", release.tag_name);
                release.assets.iter().any(|asset| asset.name == wanted)
            })
            .map(|release| release.tag_name)
            .collect(),
    )
}

/// Pull the `## [x.y.z]` section for `tag` out of a Keep-a-Changelog file. The
/// returned Markdown runs from that heading up to (but not including) the next
/// `## ` heading. Returns `None` if no matching section is found.
fn changelog_section(changelog: &str, tag: &str) -> Option<String> {
    let wanted = tag.trim_start_matches('v');
    let mut lines = changelog.lines();
    // Find the heading whose bracketed version matches, e.g. `## [0.10.0] - 2026-…`.
    let mut section: Vec<&str> = Vec::new();
    let mut collecting = false;
    for line in lines.by_ref() {
        if line.starts_with("## ") {
            if collecting {
                break;
            }
            if heading_version(line).is_some_and(|version| version == wanted) {
                collecting = true;
                section.push(line);
            }
        } else if collecting {
            section.push(line);
        }
    }
    if section.is_empty() {
        return None;
    }
    // Trim trailing blank lines for a tidy card.
    while section.last().is_some_and(|line| line.trim().is_empty()) {
        section.pop();
    }
    Some(section.join("\n"))
}

/// Extract the version from a `## [x.y.z] - date` heading.
fn heading_version(heading: &str) -> Option<&str> {
    let start = heading.find('[')? + 1;
    let end = heading[start..].find(']')? + start;
    Some(heading[start..end].trim())
}

/// Milliseconds since the Unix epoch.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// Records a sidecar phase once per change (seen while polling or at start).
fn note_phase(progress: &UpdateProgress) {
    static LAST: std::sync::Mutex<Option<(String, Option<u64>)>> = std::sync::Mutex::new(None);
    let key = (progress.phase.clone(), progress.updated_at_ms);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if last.as_ref() == Some(&key) {
        return;
    }
    *last = Some(key);
    drop(last);
    // Old results only once they are recent.
    let recent = progress
        .updated_at_ms
        .is_some_and(|at| now_ms().saturating_sub(at) < 24 * 3600 * 1000);
    if !recent {
        return;
    }
    // Already in the journal from before a restart.
    let at = progress.updated_at_ms.unwrap_or(0);
    let known = justdns_journal::global()
        .snapshot(Some(justdns_journal::Area::Updater), at, 200)
        .iter()
        .any(|e| e.action == "sidecar" && e.at_ms >= at);
    if known {
        return;
    }
    let outcome = match progress.phase.as_str() {
        "done" => justdns_journal::Outcome::Ok,
        "failed" | "rolled_back" => justdns_journal::Outcome::Fail,
        _ => justdns_journal::Outcome::Info,
    };
    let mut detail = format!(
        "sidecar phase {} for {}",
        progress.phase,
        progress.target_version.as_deref().unwrap_or("?")
    );
    if let Some(message) = &progress.message {
        detail.push_str(&format!(": {message}"));
    }
    if let (Some(before), Some(after)) = (&progress.ip_before, &progress.ip_after) {
        detail.push_str(&format!(" (address {before} -> {after})"));
    }
    justdns_journal::entry(justdns_journal::Area::Updater, "sidecar", outcome)
        .detail(detail)
        .record();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(tags: &[&str]) -> Vec<(String, Release)> {
        tags.iter()
            .map(|tag| ((*tag).to_owned(), Release::parse(tag).expect("test tag")))
            .collect()
    }

    #[test]
    fn baselines_file_is_sane() {
        let steps = baselines();
        assert!(steps.len() >= 2, "at least two steps expected");
        assert!(
            steps.windows(2).all(|pair| pair[0].1 < pair[1].1),
            "steps must be ascending and unique"
        );
        assert!(
            steps.iter().all(|(_, step)| step.rc.is_none()),
            "a step must be a stable release"
        );
    }

    #[test]
    fn at_or_above_the_floor_jumps_straight() {
        let steps = steps(&["v0.23.0", "v0.50.0", "v0.57.0"]);
        assert_eq!(plan_step("v0.57.0", "v0.60.0", &steps), Step::Direct);
        assert_eq!(plan_step("v0.57.4", "v0.60.0", &steps), Step::Direct);
        assert_eq!(plan_step("v0.61.0", "v0.60.0", &steps), Step::Direct);
    }

    #[test]
    fn an_old_node_gets_the_next_step_first() {
        let steps = steps(&["v0.23.0", "v0.50.0", "v0.57.0"]);
        assert_eq!(
            plan_step("v0.30.0", "v0.60.0", &steps),
            Step::Staged("v0.50.0".into())
        );
        // Zwischen der Stufe und dem Ziel liegt die naechste Stufe: erst dorthin.
        assert_eq!(
            plan_step("v0.50.0", "v0.60.0", &steps),
            Step::Staged("v0.57.0".into())
        );
        // Genau auf einer Stufe, aber das Ziel ist die naechste Stufe selbst.
        assert_eq!(plan_step("v0.50.0", "v0.57.0", &steps), Step::Direct);
    }

    #[test]
    fn a_node_below_the_oldest_step_goes_there_first() {
        let steps = steps(&["v0.23.0", "v0.50.0", "v0.57.0"]);
        assert_eq!(
            plan_step("v0.20.0", "v0.60.0", &steps),
            Step::Staged("v0.23.0".into())
        );
    }

    #[test]
    fn a_release_candidate_counts_below_its_release() {
        let steps = steps(&["v0.50.0", "v0.57.0"]);
        assert_eq!(
            plan_step("v0.57.0-rc1", "v0.60.0", &steps),
            Step::Staged("v0.57.0".into())
        );
        assert_eq!(plan_step("v0.57.1-rc1", "v0.60.0", &steps), Step::Direct);
    }

    #[test]
    fn the_cluster_target_is_the_lowest_step_any_node_needs() {
        let steps = steps(&["v0.23.0", "v0.50.0", "v0.57.0"]);
        // Alle am Mindeststand oder darueber: direkt.
        assert_eq!(
            cluster_target_from(["v0.57.0", "v0.60.0"], "v0.99.0", &steps),
            "v0.99.0"
        );
        // Ein alter Node zieht den Cluster auf dessen naechste Stufe.
        assert_eq!(
            cluster_target_from(["v0.57.0", "v0.30.0"], "v0.99.0", &steps),
            "v0.50.0"
        );
        // Zwei alte Nodes: die niedrigere Stufe gewinnt.
        assert_eq!(
            cluster_target_from(["v0.20.0", "v0.30.0"], "v0.99.0", &steps),
            "v0.23.0"
        );
        // Kein Node, unlesbare Werte, oder alle direkt: `latest` bleibt stehen.
        assert_eq!(cluster_target_from([], "v0.99.0", &steps), "v0.99.0");
        assert_eq!(
            cluster_target_from(["dev", "selfbuilt"], "v0.99.0", &steps),
            "v0.99.0"
        );
    }

    #[test]
    fn the_cluster_target_may_be_below_a_single_node() {
        // Bewusstes Verhalten: ein Node ueber dem Ziel wird uebersprungen, nicht
        // zurueckgebaut. Der Aufrufer MUSS das selbst abfangen (lib.rs), hier
        // festgehalten, damit niemand sich auf das Gegenteil verlaesst.
        let steps = steps(&["v0.23.0", "v0.50.0", "v0.57.0"]);
        let target = cluster_target_from(["v0.57.3", "v0.20.0"], "v0.99.0", &steps);
        assert_eq!(target, "v0.23.0");
        assert_eq!(release_at_least("v0.57.3", &target), Some(true));
        // Auch ein rc-Node muss als "schon darueber" erkennbar sein.
        assert_eq!(release_at_least("v0.57.6-rc5", &target), Some(true));
        assert_eq!(version_at_least("v0.57.6-rc5", &target), None);
    }

    #[test]
    fn steps_may_be_a_single_entry_or_hold_duplicates() {
        let one = steps(&["v0.50.0"]);
        assert_eq!(plan_step("v0.60.0", "v0.99.0", &one), Step::Direct);
        assert_eq!(
            plan_step("v0.30.0", "v0.99.0", &one),
            Step::Staged("v0.50.0".into())
        );
        // Eine doppelte Zeile darf keine Stufe auf sich selbst ergeben.
        let twice = steps(&["v0.50.0", "v0.50.0", "v0.57.0"]);
        assert_eq!(
            plan_step("v0.50.0", "v0.99.0", &twice),
            Step::Staged("v0.57.0".into())
        );
    }

    #[test]
    fn a_target_below_the_running_version_is_not_this_decision() {
        // current ueber latest, aber unter dem Mindeststand: hier faellt kein
        // Urteil ueber Downgrades, das gehoert dem Aufrufer.
        let steps = steps(&["v0.50.0", "v0.57.0"]);
        assert_eq!(plan_step("v0.40.0", "v0.30.0", &steps), Step::Direct);
    }

    #[test]
    fn every_line_of_the_baselines_file_is_a_step() {
        // Eine Zeile mit Tippfehler darf nicht lautlos verschwinden: sonst fehlt
        // eine Stufe und niemand merkt es. Das Shell-Skript bricht in dem Fall ab,
        // hier faellt es ebenfalls auf.
        let lines: Vec<&str> = BASELINES
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect();
        assert_eq!(
            lines.len(),
            baselines().len(),
            "a line in upgrade-baselines.txt does not parse as a version: {lines:?}"
        );
        for line in lines {
            assert!(
                line.starts_with('v') && Release::parse(line).is_some_and(|r| r.rc.is_none()),
                "upgrade-baselines.txt: '{line}' is not a vX.Y.Z release"
            );
        }
    }

    #[test]
    fn an_unreadable_or_stepless_version_does_not_brake() {
        let steps = steps(&["v0.50.0", "v0.57.0"]);
        assert_eq!(plan_step("dev", "v0.60.0", &steps), Step::Direct);
        assert_eq!(plan_step("v0.30.0", "nonsense", &steps), Step::Direct);
        assert_eq!(plan_step("v0.30.0", "v0.60.0", &[]), Step::Direct);
    }

    /// Mini-HTTP-Server: beantwortet Anfragen der Reihe nach, merkt Header.
    fn mock_server(replies: Vec<String>) -> (String, std::sync::Arc<Mutex<Vec<String>>>) {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!("http://{}/tags", listener.local_addr().expect("addr"));
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for reply in replies {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                log.lock().unwrap().push(String::from_utf8_lossy(&buf).to_lowercase());
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (url, seen)
    }

    fn test_checker() -> UpdateChecker {
        UpdateChecker {
            repo: DEFAULT_REPO.to_owned(),
            image: DEFAULT_REPO.to_lowercase(),
            source: ReleaseSource::default(),
            current_raw: "v0.43.2".to_owned(),
            data_dir: std::env::temp_dir(),
            cache: RwLock::new(Cached::default()),
            gh: GithubClient::default(),
        }
    }

    #[test]
    fn github_304_reuses_the_last_body_and_limit_blocks_further_calls() {
        let reset = now_ms() / 1000 + 600;
        let (url, seen) = mock_server(vec![
            "HTTP/1.1 200 OK\r\nETag: \"abc\"\r\nContent-Length: 5\r\nConnection: close\r\n\r\n[1,2]".to_owned(),
            "HTTP/1.1 304 Not Modified\r\nETag: \"abc\"\r\nConnection: close\r\n\r\n".to_owned(),
            format!("HTTP/1.1 403 Forbidden\r\nx-ratelimit-remaining: 0\r\nx-ratelimit-reset: {reset}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        ]);
        let checker = test_checker();
        assert_eq!(checker.gh_get(&url).as_deref(), Ok("[1,2]"));
        // Zweite Anfrage schickt das ETag und bekommt den gemerkten Body.
        assert_eq!(checker.gh_get(&url).as_deref(), Ok("[1,2]"));
        assert!(seen.lock().unwrap()[1].contains("if-none-match: \"abc\""));
        // Limit: Sperre bis Reset, danach keine Anfrage mehr.
        assert_eq!(checker.gh_get(&url), Err(GhError::Limited(reset * 1000)));
        assert_eq!(checker.gh_get(&url), Err(GhError::Limited(reset * 1000)));
        assert_eq!(seen.lock().unwrap().len(), 3);
        // Kein Token: kein Authorization-Header.
        assert!(!seen.lock().unwrap()[0].contains("authorization"));
    }

    #[test]
    fn github_token_is_sent_when_set() {
        let (url, seen) = mock_server(vec![
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]".to_owned(),
        ]);
        let mut checker = test_checker();
        checker.gh.token = Some("t0k".to_owned());
        assert_eq!(checker.gh_get(&url).as_deref(), Ok("[]"));
        assert!(seen.lock().unwrap()[0].contains("authorization: bearer t0k"));
    }

    #[test]
    fn rate_limit_is_told_apart_from_a_plain_forbidden() {
        let now = 1_000_000_000_000;
        // Gewoehnliches 403 ohne Limit-Header: kein Limit.
        assert_eq!(rate_limit_until(403, Some("12"), Some("1000000300"), None, now), None);
        assert_eq!(rate_limit_until(403, None, None, None, now), None);
        assert_eq!(rate_limit_until(500, Some("0"), None, None, now), None);
        // Erschoepft: Reset-Zeit.
        assert_eq!(rate_limit_until(403, Some("0"), Some("1000000300"), None, now), Some(now + 300_000));
        // retry-after gewinnt.
        assert_eq!(rate_limit_until(429, Some("0"), Some("1000000300"), Some("90"), now), Some(now + 90_000));
        // Begrenzt auf 1..65 min.
        assert_eq!(rate_limit_until(403, Some("0"), Some("999999999"), None, now), Some(now + MIN_LIMIT_WAIT_MS));
        assert_eq!(rate_limit_until(403, Some("0"), Some("9999999999"), None, now), Some(now + MAX_LIMIT_WAIT_MS));
        // 429 ohne Header: Limit mit Hoechstwert.
        assert_eq!(rate_limit_until(429, None, None, None, now), Some(now + MAX_LIMIT_WAIT_MS));
    }

    #[test]
    fn limit_offers_only_tags_with_a_known_green_run() {
        // Normal: unbekannter Lauf -> Image entscheidet.
        assert_eq!(tag_gate(None, false, || Some(true)), Some(true));
        // Limit: unbekannter Lauf sperrt, bekannt gruen geht.
        assert_eq!(tag_gate(None, true, || Some(true)), Some(false));
        assert_eq!(tag_gate(Some(true), true, || None), Some(true));
        assert_eq!(tag_gate(Some(false), false, || Some(true)), Some(false));
    }

    #[test]
    fn registry_tag_list_parses() {
        assert_eq!(
            parse_registry_tags(r#"{"name":"x/justdns","tags":["latest","v1.0.0","v1.1.0-rc1"]}"#),
            Some(vec!["latest".to_owned(), "v1.0.0".to_owned(), "v1.1.0-rc1".to_owned()])
        );
        assert_eq!(parse_registry_tags(r#"{"name":"x"}"#), None);
    }

    #[test]
    fn release_assets_only_count_with_a_matching_tarball() {
        let body = r#"[
            {"tag_name":"v1.2.0","draft":false,"assets":[
                {"name":"justdns-v1.2.0-linux-amd64.tar.gz"},
                {"name":"SHA256SUMS"}]},
            {"tag_name":"v1.1.0","draft":false,"assets":[
                {"name":"justdns-v1.1.0-linux-arm64.tar.gz"}]},
            {"tag_name":"v1.0.0","draft":false,"assets":[]},
            {"tag_name":"v0.9.0","draft":true,"assets":[
                {"name":"justdns-v0.9.0-linux-amd64.tar.gz"}]}
        ]"#;
        // Nur das Release mit Tarball fuer diese Architektur, Entwurf bleibt aussen vor.
        assert_eq!(parse_release_assets(body, "amd64"), Some(vec!["v1.2.0".to_owned()]));
        assert_eq!(parse_release_assets(body, "arm64"), Some(vec!["v1.1.0".to_owned()]));
        // Eine Architektur ohne Tarball liefert eine leere Liste, keinen Fehler.
        assert_eq!(parse_release_assets(body, "riscv64"), Some(Vec::new()));
        assert_eq!(parse_release_assets("{}", "amd64"), None);
    }

    #[test]
    fn release_source_reads_the_usual_spellings() {
        assert_eq!(ReleaseSource::parse("assets"), Some(ReleaseSource::Assets));
        assert_eq!(ReleaseSource::parse("  Native "), Some(ReleaseSource::Assets));
        assert_eq!(ReleaseSource::parse("registry"), Some(ReleaseSource::Registry));
        assert_eq!(ReleaseSource::parse("ghcr"), None);
        // Ohne Angabe bleibt es beim Container-Weg.
        assert_eq!(ReleaseSource::default(), ReleaseSource::Registry);
    }

    #[test]
    fn limit_keeps_the_last_result_without_asking_github() {
        let checker = test_checker();
        {
            let mut cache = checker.cache.write().unwrap();
            cache.latest = Some("v0.50.0".to_owned());
            cache.channel = Some(checker.channel());
        }
        let until = now_ms() + 600_000;
        checker.gh.limited_until_ms.store(until, Ordering::Relaxed);
        let check = checker.refresh();
        assert_eq!(check.latest.as_deref(), Some("v0.50.0"));
        assert_eq!(check.error, None);
        assert_eq!(check.rate_limited_until_ms, Some(until));
    }

    #[test]
    fn offers_only_tags_whose_image_is_published() {
        let tags = ["v1.2.0-rc2", "v1.2.0-rc1", "v1.1.0"];
        // Newest still building: fall back to the one before.
        let picked = pick_published(&tags, 5, |tag| Some(tag != "v1.2.0-rc2"));
        assert_eq!(picked, Some("v1.2.0-rc1"));
        // Registry unreachable: keep the newest.
        assert_eq!(pick_published(&tags, 5, |_| None), Some("v1.2.0-rc2"));
        // Nothing published within the probe limit.
        assert_eq!(pick_published(&tags, 2, |_| Some(false)), None);
    }

    #[test]
    fn waits_for_the_full_release_run() {
        let body = r#"{"total_count":4,"workflow_runs":[
            {"head_branch":"v1.2.0-rc2","status":"in_progress","conclusion":null},
            {"head_branch":"v1.2.0-rc1","status":"completed","conclusion":"success"},
            {"head_branch":"v1.1.0","status":"completed","conclusion":"failure"},
            {"head_branch":"v1.1.0","status":"completed","conclusion":"success"}
        ]}"#;
        let runs = parse_runs(body).expect("parsed");
        assert_eq!(runs.get("v1.2.0-rc2"), Some(&false));
        assert_eq!(runs.get("v1.2.0-rc1"), Some(&true));
        // Newest run counts: failed rerun hides the tag.
        assert_eq!(runs.get("v1.1.0"), Some(&false));
        assert!(parse_runs("not json").is_none());

        // Image tagged, run still going: not offered.
        assert_eq!(release_state(Some(false), Some(true)), Some(false));
        assert_eq!(release_state(Some(true), Some(true)), Some(true));
        // Run green but image gone: not offered.
        assert_eq!(release_state(Some(true), Some(false)), Some(false));
        // Tag older than the run list or API down: image probe decides.
        assert_eq!(release_state(None, Some(true)), Some(true));
        assert_eq!(release_state(None, None), None);
        assert_eq!(release_state(Some(true), None), Some(true));

        let tags = ["v1.2.0-rc2", "v1.2.0-rc1"];
        let picked = pick_published(&tags, 5, |tag| {
            release_state(runs.get(tag).copied(), Some(true))
        });
        assert_eq!(picked, Some("v1.2.0-rc1"));
    }

    #[test]
    fn parses_and_orders_versions() {
        assert!(Semver::parse("v0.10.0") > Semver::parse("v0.9.1"));
        assert!(Semver::parse("1.2.3") < Semver::parse("1.2.10"));
        assert_eq!(Semver::parse("0.9.1"), Semver::parse("v0.9.1"));
    }

    #[test]
    fn rejects_non_release_tags() {
        assert!(Semver::parse("v1.2.3-rc1").is_none());
        assert!(Semver::parse("latest").is_none());
        assert!(Semver::parse("dev").is_none());
        assert!(Semver::parse("v1.2").is_none());
        assert!(Semver::parse("v1.2.3.4").is_none());
    }

    #[test]
    fn extracts_the_matching_changelog_section() {
        let changelog = "\
# Changelog

## [0.10.0] - 2026-11-07
### Added
- In-app update

## [0.9.1] - 2026-11-06
### Changed
- Real logos
";
        let section = changelog_section(changelog, "v0.10.0").expect("section found");
        assert!(section.starts_with("## [0.10.0]"));
        assert!(section.contains("In-app update"));
        assert!(!section.contains("Real logos"));
        assert!(changelog_section(changelog, "v9.9.9").is_none());
    }

    #[test]
    fn release_orders_finals_above_their_candidates() {
        let p = |s| Release::parse(s).expect("parses");
        // A final outranks any rc of the same core.
        assert!(p("v0.43.2") > p("v0.43.2-rc1"));
        assert!(p("v0.43.2") > p("v0.43.2-rc9"));
        // Later rc outranks an earlier one.
        assert!(p("v0.43.2-rc2") > p("v0.43.2-rc1"));
        // A newer core always wins, rc or not.
        assert!(p("v0.44.0-rc1") > p("v0.43.2"));
        assert!(p("v0.43.3") > p("v0.43.2-rc5"));
        // Rejects junk suffixes.
        assert!(Release::parse("v0.43.2-beta").is_none());
        assert!(Release::parse("v0.43.2-rc").is_none());
        assert!(Release::parse("latest").is_none());
    }

    #[test]
    fn channel_admits_prereleases_only_on_beta() {
        let rc = Release::parse("v0.43.2-rc1").expect("parses");
        let fin = Release::parse("v0.43.2").expect("parses");
        assert!(!rc.in_channel(UpdateChannel::Stable));
        assert!(rc.in_channel(UpdateChannel::Beta));
        assert!(fin.in_channel(UpdateChannel::Stable));
        assert!(fin.in_channel(UpdateChannel::Beta));
    }

    #[test]
    fn channel_persists_per_node_and_defaults_to_stable() {
        // Build a checker on a private temp data dir directly, so this test touches
        // no process-wide environment and cannot race other tests.
        let dir = std::env::temp_dir().join(format!("justdns-chan-{}", now_ms()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let checker = UpdateChecker {
            repo: DEFAULT_REPO.to_owned(),
            image: DEFAULT_REPO.to_lowercase(),
            source: ReleaseSource::default(),
            current_raw: "v0.43.2".to_owned(),
            data_dir: dir.clone(),
            cache: RwLock::new(Cached::default()),
            gh: GithubClient::default(),
        };
        // No channel file yet and no env override in the test runner: stable.
        assert_eq!(checker.channel(), UpdateChannel::Stable);
        checker.set_channel(UpdateChannel::Beta).expect("set");
        assert_eq!(checker.channel(), UpdateChannel::Beta);
        checker.set_channel(UpdateChannel::Stable).expect("set");
        assert_eq!(checker.channel(), UpdateChannel::Stable);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flags_prereleases() {
        assert!(is_prerelease("v0.45.0-rc1"));
        assert!(is_prerelease("v1.2.3-rc9"));
        assert!(!is_prerelease("v0.45.0"));
        assert!(!is_prerelease("v1.2.3"));
        assert!(!is_prerelease("latest"));
    }

    #[test]
    fn container_id_is_twelve_hex_chars() {
        assert_eq!(parse_container_id("0a1b2c3d4e5f"), Some(0x0a1b_2c3d_4e5f));
        assert_eq!(parse_container_id("justdns"), None);
        assert_eq!(parse_container_id("0A1B2C3D4E5F"), None);
        assert_eq!(parse_container_id("0a1b2c3d4e5f0"), None);
        assert_eq!(parse_container_id(""), None);
        assert_eq!(format!("{:012x}", parse_container_id("000a1b2c3d4e").unwrap()), "000a1b2c3d4e");
    }

    #[test]
    fn updater_rc_support_reads_the_heartbeat_features() {
        let dir = std::env::temp_dir().join(format!("justdns-upd-{}", now_ms()));
        let update_dir = dir.join("update");
        std::fs::create_dir_all(&update_dir).expect("temp dir");
        let checker = UpdateChecker {
            repo: DEFAULT_REPO.to_owned(),
            image: DEFAULT_REPO.to_lowercase(),
            source: ReleaseSource::default(),
            current_raw: "v0.44.0".to_owned(),
            data_dir: dir.clone(),
            cache: RwLock::new(Cached::default()),
            gh: GithubClient::default(),
        };
        let beat = update_dir.join("updater.json");

        // No heartbeat at all: the sidecar is not present, so rc is unsupported.
        assert!(!checker.updater_supports_rc());

        // An older sidecar writes a bare heartbeat with no features: rc unsupported.
        std::fs::write(&beat, format!("{{\"ts\":{}}}", now_ms())).expect("write");
        assert!(checker.updater_present());
        assert!(!checker.updater_supports_rc());

        // A current sidecar advertises `rc`: supported.
        std::fs::write(
            &beat,
            format!("{{\"ts\":{},\"features\":[\"rc\"]}}", now_ms()),
        )
        .expect("write");
        assert!(checker.updater_supports_rc());
        assert!(!checker.updater_supports("check"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_request_and_report_round_trip() {
        let dir = std::env::temp_dir().join(format!("justdns-chk-{}", now_ms()));
        let update_dir = dir.join("update");
        let checker = UpdateChecker {
            repo: DEFAULT_REPO.to_owned(),
            image: DEFAULT_REPO.to_lowercase(),
            source: ReleaseSource::default(),
            current_raw: "v0.56.0".to_owned(),
            data_dir: dir.clone(),
            cache: RwLock::new(Cached::default()),
            gh: GithubClient::default(),
        };
        assert!(checker.check_report().is_none());
        checker.request_check("v0.57.0", "cu1").expect("request");
        let path = update_dir.join("check-request.json");
        let first = std::fs::read_to_string(&path).expect("written");
        assert!(first.contains("\"token\": \"cu1\""));
        // Gleicher Token: Datei bleibt unverändert.
        checker.request_check("v0.57.0", "cu1").expect("again");
        assert_eq!(std::fs::read_to_string(&path).expect("still"), first);

        // Bericht vom Sidecar, unbekannte Felder egal, fehlende mit Vorgabe.
        std::fs::write(
            update_dir.join("check.json"),
            r#"{"token":"cu1","targetVersion":"v0.57.0","ok":false,
                "problems":["image not found"],"networks":[{"name":"lan","driver":"macvlan","ip":"10.0.0.5","fixed":true}],
                "extra":1}"#,
        )
        .expect("write");
        let report = checker.check_report().expect("report");
        assert_eq!(report.token, "cu1");
        assert!(!report.ok);
        assert_eq!(report.problems, vec!["image not found".to_owned()]);
        assert!(report.warnings.is_empty());
        assert_eq!(report.networks[0].driver, "macvlan");
        assert!(report.networks[0].fixed);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_available_only_when_newer() {
        let checker = UpdateChecker::from_env("v0.9.1");
        {
            let mut cache = checker.cache.write().unwrap();
            cache.latest = Some("v0.10.0".to_owned());
        }
        assert!(checker.snapshot().update_available);
        {
            let mut cache = checker.cache.write().unwrap();
            cache.latest = Some("v0.9.1".to_owned());
        }
        assert!(!checker.snapshot().update_available);
    }

    #[test]
    fn user_backup_path_is_a_new_file_under_backups() {
        let dir = std::env::temp_dir().join(format!("justdns-upd-bak-{}", now_ms()));
        std::fs::create_dir_all(dir.join("backups")).expect("temp dir");
        let checker = UpdateChecker {
            repo: DEFAULT_REPO.to_owned(),
            image: DEFAULT_REPO.to_lowercase(),
            source: ReleaseSource::default(),
            current_raw: "v0.44.0".to_owned(),
            data_dir: dir.clone(),
            cache: RwLock::new(Cached::default()),
            gh: GithubClient::default(),
        };
        let backups = dir.join("backups");
        assert_eq!(
            checker.user_backup_path("a.json").unwrap(),
            backups.join("a.json")
        );
        let full = backups.join("b.json");
        assert_eq!(
            checker.user_backup_path(full.to_str().unwrap()).unwrap(),
            full
        );
        // Elsewhere, traversal, hidden or nested names are refused.
        assert!(checker.user_backup_path("/etc/passwd").is_err());
        assert!(checker.user_backup_path("..").is_err());
        assert!(checker.user_backup_path("../x.json").is_err());
        assert!(checker.user_backup_path(".hidden").is_err());
        assert!(
            checker
                .user_backup_path(dir.join("update").join("x.json").to_str().unwrap())
                .is_err()
        );
        // An existing file is never overwritten.
        std::fs::write(backups.join("taken.json"), b"x").unwrap();
        assert!(checker.user_backup_path("taken.json").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backup_path_is_within_data() {
        // SAFETY: single-threaded test; sets the data dir only for this check.
        unsafe { std::env::set_var("JUSTDNS_DATA_DIR", "/data") };
        let checker = UpdateChecker::from_env("v0.9.1");
        let default = checker.default_backup_path();
        assert!(checker.is_within_data(Path::new(&default)));
        assert!(!checker.is_within_data(Path::new("/etc/passwd")));
        assert!(!checker.is_within_data(Path::new("/data/../etc/passwd")));
        assert!(!checker.is_within_data(Path::new("relative/path.json")));
        assert!(!checker.is_within_data(Path::new("/data2/elsewhere.json")));
    }
}
