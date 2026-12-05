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
//! The source is public GitHub tags: no token, works out of the box on any
//! install whose repository is public. The changelog shown in the UI is the
//! matching section of `CHANGELOG.md` at that tag.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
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
/// Registry the release images are pulled from (manifest list per tag).
const REGISTRY: &str = "ghcr.io";
/// Newest release tags checked for a published image per refresh.
const MAX_IMAGE_PROBES: usize = 5;
/// Release workflow; a tag is offered only after its run finished green.
const RELEASE_WORKFLOW: &str = "image.yml";
/// A heartbeat newer than this means the updater sidecar is alive and watching.
const UPDATER_FRESH: Duration = Duration::from_secs(120);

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
pub(crate) fn version_at_least(candidate: &str, baseline: &str) -> Option<bool> {
    Some(Semver::parse(candidate)? >= Semver::parse(baseline)?)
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

/// The cached result of the most recent check.
#[derive(Clone, Default)]
struct Cached {
    /// The highest release tag seen (e.g. `v0.10.0`), as GitHub spells it.
    latest: Option<String>,
    /// The `CHANGELOG.md` section for `latest`, as Markdown.
    notes: Option<String>,
    /// A link a human can open to read about the release.
    release_url: Option<String>,
    /// When the last check completed, in milliseconds since the Unix epoch.
    checked_at_ms: Option<u64>,
    /// The error from the last check, or `None` when it succeeded.
    error: Option<String>,
}

/// A read-only view of the last check, for the API handler to shape into JSON.
pub struct UpdateCheck {
    pub current: String,
    pub latest: Option<String>,
    pub update_available: bool,
    pub notes: Option<String>,
    pub release_url: Option<String>,
    pub checked_at_ms: Option<u64>,
    pub error: Option<String>,
    /// The channel this node follows; what `latest` was selected from.
    pub channel: UpdateChannel,
}

/// Progress reported by the updater sidecar through `<update>/status.json`.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    /// `pulling`, `recreating`, `done` or `failed`.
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

/// The sidecar's heartbeat (`<update>/updater.json`). Besides the timestamp it
/// lists the capabilities this updater understands, so the app can tell a current
/// sidecar from an older one. An older sidecar writes only `{"ts":…}`, so `features`
/// defaults to empty and every capability reads as unsupported.
#[derive(Deserialize, Default)]
struct UpdaterHeartbeat {
    #[serde(default)]
    features: Vec<String>,
}

/// Checks GitHub for newer releases and mediates the on-disk update protocol.
/// Cheap to share behind an `Arc`; the cached result sits behind an `RwLock`.
pub struct UpdateChecker {
    repo: String,
    /// Image path in the registry, e.g. `owner/justdns`.
    image: String,
    current_raw: String,
    data_dir: PathBuf,
    cache: RwLock<Cached>,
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
        Self {
            current_raw: version.to_owned(),
            image,
            repo,
            data_dir,
            cache: RwLock::new(Cached::default()),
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
        UpdateCheck {
            current: self.current_raw.clone(),
            latest: cached.latest,
            update_available,
            notes: cached.notes,
            release_url: cached.release_url,
            checked_at_ms: cached.checked_at_ms,
            error: cached.error,
            channel: self.channel(),
        }
    }

    /// Ask GitHub for the newest release tag and its changelog, caching the
    /// result. Blocking — call it from a background thread or `spawn_blocking`,
    /// never on the async runtime. Always records a timestamp; on failure it keeps
    /// the previous `latest`/`notes` and just stores the error.
    pub fn refresh(&self) -> UpdateCheck {
        match self.fetch_latest(self.channel()) {
            Ok((tag, notes)) => {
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
                cache.checked_at_ms = Some(now_ms());
                cache.error = None;
            }
            Err(error) => {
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
            }
        }
        self.snapshot()
    }

    /// Fetch the highest release tag for `channel` and the changelog section for
    /// it. Stable considers only final releases; beta also considers `-rcN` tags.
    fn fetch_latest(&self, channel: UpdateChannel) -> Result<(String, Option<String>), String> {
        let tags_url = format!(
            "https://api.github.com/repos/{}/tags?per_page=100",
            self.repo
        );
        let body = self.get(&tags_url)?;
        let tags: Vec<Tag> =
            serde_json::from_str(&body).map_err(|error| format!("bad tags response: {error}"))?;
        let mut candidates: Vec<(Release, &String)> = tags
            .iter()
            .filter_map(|tag| Release::parse(&tag.name).map(|parsed| (parsed, &tag.name)))
            .filter(|(parsed, _)| parsed.in_channel(channel))
            .collect();
        if candidates.is_empty() {
            return Err("no release tags found".to_owned());
        }
        candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
        // Tag exists before its image is built: offer only a tag whose image is
        // published, else the pull fails. Unknown (registry unreachable) counts
        // as published, so an odd network never hides updates for good.
        let names: Vec<&str> = candidates.iter().map(|(_, name)| name.as_str()).collect();
        // Image is tagged before sidecars and upgrade test: also wait for the run.
        let runs = self.release_runs();
        let latest = pick_published(&names, MAX_IMAGE_PROBES, |tag| {
            let run = runs.as_ref().and_then(|r| r.get(tag).copied());
            if run == Some(false) {
                return Some(false);
            }
            release_state(run, self.image_published(tag))
        })
        .ok_or_else(|| "no release image published yet".to_owned())?
        .to_owned();

        // The changelog is best-effort: a missing or unreadable file must not hide
        // that an update exists.
        let notes = self.fetch_changelog(&latest).unwrap_or_else(|error| {
            debug!(%error, tag = %latest, "changelog unavailable");
            None
        });
        Ok((latest, notes))
    }

    /// Recent release runs per tag: `true` = finished green. `None`: unknown.
    fn release_runs(&self) -> Option<HashMap<String, bool>> {
        let url = format!(
            "https://api.github.com/repos/{}/actions/workflows/{RELEASE_WORKFLOW}/runs?event=push&per_page=30",
            self.repo
        );
        match self.get(&url) {
            Ok(body) => parse_runs(&body),
            Err(error) => {
                debug!(%error, "release runs unavailable");
                None
            }
        }
    }

    /// Whether the image for `tag` is in the registry. `None`: unknown.
    fn image_published(&self, tag: &str) -> Option<bool> {
        let agent = format!("justdns/{}", self.current_raw);
        let token_url = format!(
            "https://{REGISTRY}/token?scope=repository:{}:pull",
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
        let token: RegistryToken = serde_json::from_str(&body).ok()?;
        let manifest_url = format!("https://{REGISTRY}/v2/{}/manifests/{tag}", self.image);
        let result = ureq::head(&manifest_url)
            .config()
            .timeout_global(Some(FETCH_TIMEOUT))
            .http_status_as_error(false)
            .build()
            .header("User-Agent", &agent)
            .header("Authorization", &format!("Bearer {}", token.token))
            .header(
                "Accept",
                "application/vnd.oci.image.index.v1+json,                  application/vnd.docker.distribution.manifest.list.v2+json,                  application/vnd.oci.image.manifest.v1+json,                  application/vnd.docker.distribution.manifest.v2+json",
            )
            .call();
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

    /// Fetch `CHANGELOG.md` at `tag` and return the section for that version.
    fn fetch_changelog(&self, tag: &str) -> Result<Option<String>, String> {
        let url = format!(
            "https://raw.githubusercontent.com/{}/{tag}/CHANGELOG.md",
            self.repo
        );
        let text = self.get(&url)?;
        Ok(changelog_section(&text, tag))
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

    /// Whether the running updater sidecar advertises support for pre-release
    /// (`-rc`) versions. Read from the heartbeat's `features`. An older sidecar that
    /// predates this signal writes only a bare heartbeat, so this reads `false` and
    /// the app refuses to queue a beta update the sidecar would silently reject
    /// (leaving a cluster rollout waiting on a node that never comes back).
    pub fn updater_supports_rc(&self) -> bool {
        if !self.updater_present() {
            return false;
        }
        let heartbeat = self.update_dir().join("updater.json");
        let Ok(text) = std::fs::read_to_string(heartbeat) else {
            return false;
        };
        serde_json::from_str::<UpdaterHeartbeat>(&text)
            .map(|beat| beat.features.iter().any(|feature| feature == "rc"))
            .unwrap_or(false)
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

/// One entry from the GitHub tags API; we only need the name.
#[derive(Deserialize)]
struct Tag {
    name: String,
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
            current_raw: "v0.43.2".to_owned(),
            data_dir: dir.clone(),
            cache: RwLock::new(Cached::default()),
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
    fn updater_rc_support_reads_the_heartbeat_features() {
        let dir = std::env::temp_dir().join(format!("justdns-upd-{}", now_ms()));
        let update_dir = dir.join("update");
        std::fs::create_dir_all(&update_dir).expect("temp dir");
        let checker = UpdateChecker {
            repo: DEFAULT_REPO.to_owned(),
            image: DEFAULT_REPO.to_lowercase(),
            current_raw: "v0.44.0".to_owned(),
            data_dir: dir.clone(),
            cache: RwLock::new(Cached::default()),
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
            current_raw: "v0.44.0".to_owned(),
            data_dir: dir.clone(),
            cache: RwLock::new(Cached::default()),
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
