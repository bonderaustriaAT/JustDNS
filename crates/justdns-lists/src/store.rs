// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The persistent list store: the user's own allow/block entries and their
//! subscriptions to external feeds, merged into the live [`Blocker`].
//!
//! The manual entries and the subscription list live in one JSON file on the
//! data volume, so they survive restarts and updates. Each subscription's
//! fetched feed is cached in its own file beside it, so a restart repopulates
//! the blocker from disk without waiting on the network; a background task
//! refreshes the feeds periodically.
//!
//! Every change rebuilds two merged [`DomainSet`]s — one allow, one block — and
//! swaps them into the shared blocker, so an edit in the dashboard takes effect
//! on the very next query without a restart. The allow set always wins over
//! every block list (see the filter crate), so a whitelisted name is never
//! refused, whatever a subscription says.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};



use justdns_filter::{
    BlockCategory, BlockSource, Blocker, DomainSet, FEED_INDEX_MAX, FeedIndexBuilder, IpSet,
    parse_rule,
};
use serde::{Deserialize, Serialize};

use crate::ListKind;
use crate::presets::{Preset, preset, presets};

/// How long a single feed download may take before it is abandoned. Generous
/// enough for a large feed (the NRD warn lists run to tens of MB) on a modest
/// home connection, so a big list does not time out and silently stay empty.
const FETCH_TIMEOUT: Duration = Duration::from_secs(120);
/// Hard cap on how much of a feed we read, so a runaway or hostile URL cannot
/// exhaust memory. A larger feed is an error, never silently cut.
/// Shrink guard: a feed above this many rules that drops below a tenth of its
/// previous count is treated as a broken download and the old cache is kept.
const SHRINK_GUARD_FLOOR: usize = 1000;
/// Block-log key of the user's own manual block list.
pub const OWN_BLOCK_KEY: &str = "own";

/// Errors from loading, saving or editing the lists.
#[derive(Debug, thiserror::Error)]
pub enum ListError {
    #[error("lists io ({path}): {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("lists parse ({path}): {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("'{0}' is not a valid domain")]
    InvalidDomain(String),
    #[error("'{0}' is not a valid list URL (expected http:// or https://)")]
    InvalidUrl(String),
    #[error("no subscription with id '{0}'")]
    UnknownSubscription(String),
    #[error("unknown preset '{0}'")]
    UnknownPreset(String),
    #[error("could not fetch the list: {0}")]
    Fetch(String),
    #[error("no custom list with id '{0}'")]
    ListNotFound(String),
    #[error("too many custom lists (max {0})")]
    TooManyLists(usize),
    #[error("too many entries in list (max {0})")]
    TooManyEntries(usize),
    #[error("list name must not be empty")]
    EmptyName,
    #[error("list '{0}' is not a subscription (no source URL)")]
    NotSubscribed(String),
    #[error("invalid .justlist file: {0}")]
    InvalidJustList(String),
}

/// A subscription to an external domain feed. Persisted, so the status fields
/// also survive a restart and the dashboard can show when a feed last updated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "SubscriptionWire", into = "SubscriptionWire")]
pub struct Subscription {
    /// Stable id, also used as the cache file name.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Where the feed is fetched from.
    pub url: String,
    /// Whether the feed allows or blocks the names on it.
    pub kind: ListKind,
    /// Whether the feed currently contributes to the blocker.
    pub enabled: bool,
    /// The catalogue key this came from, if it was switched on as a preset.
    pub preset: Option<String>,
    /// When the feed was last fetched (ms since the Unix epoch), if ever.
    pub last_fetched_ms: Option<u64>,
    /// How many rules the last successful fetch yielded.
    pub last_count: Option<usize>,
    /// The error from the last fetch, if it failed.
    pub last_error: Option<String>,
    /// The kind as written on disk when it is [`ListKind::Unknown`], so a save
    /// keeps it for the newer release that wrote it.
    pub(crate) raw_kind: Option<String>,
}

/// On-disk shape of [`Subscription`]; `kind` stays a plain string so an unknown
/// kind loads instead of failing the whole file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscriptionWire {
    id: String,
    name: String,
    url: String,
    kind: String,
    enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_fetched_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_error: Option<String>,
}

impl From<SubscriptionWire> for Subscription {
    fn from(wire: SubscriptionWire) -> Self {
        let (kind, raw_kind) = match serde_json::from_value::<ListKind>(serde_json::Value::String(
            wire.kind.clone(),
        )) {
            Ok(kind) => (kind, None),
            Err(_) => (ListKind::Unknown, Some(wire.kind)),
        };
        Self {
            id: wire.id,
            name: wire.name,
            url: wire.url,
            kind,
            enabled: wire.enabled,
            preset: wire.preset,
            last_fetched_ms: wire.last_fetched_ms,
            last_count: wire.last_count,
            last_error: wire.last_error,
            raw_kind,
        }
    }
}

impl From<Subscription> for SubscriptionWire {
    fn from(sub: Subscription) -> Self {
        let kind = match (sub.kind, sub.raw_kind) {
            (ListKind::Unknown, Some(raw)) => raw,
            (ListKind::Unknown, None) => "unknown".to_owned(),
            (kind, _) => serde_json::to_value(kind)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_default(),
        };
        Self {
            id: sub.id,
            name: sub.name,
            url: sub.url,
            kind,
            enabled: sub.enabled,
            preset: sub.preset,
            last_fetched_ms: sub.last_fetched_ms,
            last_count: sub.last_count,
            last_error: sub.last_error,
        }
    }
}

/// One manual list entry: a domain the user added, with an optional free-text
/// note saying why it is there and a switch that takes it out of the live sets
/// without deleting it. The blocker only ever reads `domain` of the active
/// entries; the note is metadata the dashboard shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListEntry {
    pub domain: String,
    pub note: Option<String>,
    /// Active entry (the default). A switched-off entry stays in the file and
    /// in the dashboard, but is left out of every merged set.
    pub enabled: bool,
}

impl Default for ListEntry {
    fn default() -> Self {
        ListEntry {
            domain: String::new(),
            note: None,
            enabled: true,
        }
    }
}

impl ListEntry {
    /// A plain active entry without a note.
    pub fn new(domain: impl Into<String>) -> Self {
        ListEntry {
            domain: domain.into(),
            ..ListEntry::default()
        }
    }
}

// An active entry with no note is written as a bare string, exactly as every
// earlier version wrote it, so upgrading changes nothing on disk and an older
// build still reads the file. An entry with a note stays the
// `{ "domain": ..., "note": ... }` object earlier versions wrote; only a
// switched-off entry adds `"enabled": false`. Loading accepts either form, a
// missing flag meaning active.
impl Serialize for ListEntry {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match (&self.note, self.enabled) {
            (None, true) => serializer.serialize_str(&self.domain),
            (note, enabled) => {
                use serde::ser::SerializeStruct;
                let fields = 1 + usize::from(note.is_some()) + usize::from(!enabled);
                let mut entry = serializer.serialize_struct("ListEntry", fields)?;
                entry.serialize_field("domain", &self.domain)?;
                if let Some(note) = note {
                    entry.serialize_field("note", note)?;
                }
                if !enabled {
                    entry.serialize_field("enabled", &false)?;
                }
                entry.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for ListEntry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Bare(String),
            Full {
                domain: String,
                #[serde(default)]
                note: Option<String>,
                #[serde(default)]
                enabled: Option<bool>,
            },
        }
        Ok(match Raw::deserialize(deserializer)? {
            Raw::Bare(domain) => ListEntry {
                domain,
                note: None,
                enabled: true,
            },
            Raw::Full {
                domain,
                note,
                enabled,
            } => ListEntry {
                domain,
                note: note.filter(|note| !note.trim().is_empty()),
                enabled: enabled.unwrap_or(true),
            },
        })
    }
}

fn default_true() -> bool {
    true
}

fn default_color() -> String {
    "#6B7280".to_string()
}

/// A named, user-created list that is either an allow or a block list.
/// Custom lists can be shared via the `.justlist` export format and
/// optionally kept in sync with an external URL.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomList {
    /// Stable identifier, always prefixed `custom:` followed by a UUID.
    pub id: String,
    /// Display name chosen by the user or imported from a `.justlist` file.
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    pub kind: ListKind,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub emoji: String,
    #[serde(default)]
    pub entries: Vec<ListEntry>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// When set, the list is kept in sync with this URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_version: Option<u32>,
    #[serde(default)]
    pub created_ms: u64,
    #[serde(default)]
    pub updated_ms: u64,
}

/// The `.justlist` export format: a portable, self-describing JSON file that
/// carries one list with all its entries and metadata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JustListFile {
    /// Format version, currently always `1`.
    pub justlist: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    pub kind: ListKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub color: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub emoji: String,
    pub version: u32,
    pub created: String,
    pub entries: Vec<JustListEntry>,
}

/// One entry inside a `.justlist` file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JustListEntry {
    pub domain: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Result of refreshing a subscribed custom list from its source URL.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomListRefreshResult {
    pub added: usize,
    pub removed: usize,
    pub kept_local: usize,
}

/// The persisted shape: the user's own entries plus their subscriptions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UserLists {
    /// Domains the user always allows; a match here is never blocked.
    pub allow: Vec<ListEntry>,
    /// Domains the user always blocks (their own block list).
    pub block: Vec<ListEntry>,
    /// Subscriptions to external feeds.
    pub subscriptions: Vec<Subscription>,
    /// Named custom lists the user created or imported.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_lists: Vec<CustomList>,
    /// Set after the one-time migration of `allow`/`block` into custom lists.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub migrated: bool,
    /// Set when the user dismissed the migration banner.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub migration_notice_dismissed: bool,
}

/// A preset with the live flags the dashboard needs to render its toggle.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetView {
    #[serde(flatten)]
    pub preset: Preset,
    /// Whether this preset is currently switched on (a subscription exists).
    pub active: bool,
    /// Whether that subscription is enabled (vs. switched on but paused).
    pub enabled: bool,
}

/// A manual entry as the dashboard sees it: always an object, so the SPA has
/// one stable shape whether or not a note is set (the on-disk form, by
/// contrast, stays a bare string when there is no note).
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ListEntryView {
    pub domain: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Active entry; a switched-off one stays listed but is out of every set.
    pub enabled: bool,
    /// Ob der Eintrag heute noch einen Namen ergibt. Ein gespeicherter Eintrag,
    /// den die heutige Normalisierung nicht mehr liest, bleibt stehen und wird
    /// hier als wirkungslos gemeldet.
    pub effective: bool,
}

impl ListEntryView {
    fn of(entry: &ListEntry, which: Which) -> Self {
        ListEntryView {
            domain: entry.domain.clone(),
            note: entry.note.clone(),
            enabled: entry.enabled,
            effective: has_effect(&entry.domain, which),
        }
    }
}

/// A custom list as the dashboard sees it.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CustomListView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub kind: ListKind,
    pub color: String,
    pub emoji: String,
    pub entries: Vec<ListEntryView>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    pub entry_count: usize,
    pub active_count: usize,
}

/// Everything the dashboard's list view needs in one payload.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListsView {
    /// The user's own allow entries.
    pub allow: Vec<ListEntryView>,
    /// The user's own block entries.
    pub block: Vec<ListEntryView>,
    /// Subscriptions to external feeds, with their status.
    pub subscriptions: Vec<Subscription>,
    /// The curated catalogue, each marked active/enabled.
    pub presets: Vec<PresetView>,
    /// Named custom lists the user created or imported.
    pub custom_lists: Vec<CustomListView>,
    /// Whether the UI should show the one-time migration notice.
    pub show_migration_notice: bool,
    /// Namen der zusammengefuehrten Freigabemenge: eigene Eintraege plus
    /// aktive Allow-Abos plus Upstream-Hostnamen, je Name einmal. Das ist
    /// bewusst etwas anderes als die Zahl der gespeicherten Eintraege in
    /// `allow`, die Oberflaeche benennt beide getrennt.
    pub allow_active: usize,
    /// Namen der zusammengefuehrten eigenen Sperrmenge: eigene Eintraege plus
    /// aktive Block-Abos, je Name einmal. Ebenfalls nicht die Zahl der
    /// gespeicherten Eintraege in `block`.
    pub block_active: usize,
}

/// The outcome of refreshing one subscription.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshOutcome {
    pub id: String,
    /// The rule count on success.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    /// The rule count from the previous successful refresh, when known, so a
    /// caller can log how a feed grew or shrank. `None` on the first refresh.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<usize>,
    /// How long fetching and parsing this feed took, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// The error message on failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A callback run after every change that alters what is blocked, so the binary
/// can rebuild the live per-client policies. Registered by the binary; the store
/// itself knows nothing of the policy engine.
type OnChange = Arc<dyn Fn() + Send + Sync>;

struct Inner {
    /// The JSON file holding [`UserLists`].
    path: PathBuf,
    /// Directory holding one cached feed file per subscription.
    cache_dir: PathBuf,
    lists: RwLock<UserLists>,
    /// Gemeinsamer FeedIndex aller aktiven oder von einem Scope gewuenschten
    /// Block-Feeds; neu gebaut bei geaenderter Auswahl oder Cache-Datei.
    feed_index: Mutex<Option<FeedIndexCache>>,
    /// Deaktivierte Block-Feeds, die nur ein Scope einschaltet: eigene Menge je
    /// Feed, damit ein Scope-Wechsel den gemeinsamen Index nicht neu baut.
    scope_sets: Mutex<HashMap<String, (Stamp, Arc<DomainSet>)>>,
    /// Geparste Regelsaetze je Abo, erneuert nur bei geaenderter Cache-Datei.
    feed_rules: Mutex<HashMap<String, (Stamp, Arc<justdns_filter::RuleSet>)>>,
    /// Disabled block feeds a scope (group, device, open schedule) switches on.
    /// Only these stay parsed while off; other disabled feeds are dropped.
    wanted: Mutex<HashSet<String>>,
    /// The last merged allow set, keyed by the stamps of its inputs (the user's
    /// allow entries plus every enabled allow feed), so a rebuild whose inputs
    /// did not change hands out the same [`Arc`] instead of re-parsing every
    /// feed.
    merged_allow: Mutex<Option<(u64, Arc<DomainSet>)>>,
    /// The same for the merged warn (newly-registered-domain) set.
    merged_warn: Mutex<Option<(u64, Arc<DomainSet>)>>,
    /// The same for the merged response-IP block set.
    merged_ip: Mutex<Option<(u64, Arc<IpSet>)>>,
    /// Serialises feed downloads. Toggling several presets at once fires one
    /// background fetch each; without the lock their full feed bodies would sit
    /// in memory simultaneously, tripping a small box over its limit.
    fetch_lock: Mutex<()>,
    /// Hostnamen der konfigurierten Upstreams (DoT/DoH), automatisch freigestellt.
    upstream_hosts: Mutex<Vec<String>>,
    /// The global default blocker whose allow and custom sets we own and rebuild.
    /// It backs the dashboard's active-list counts and is the base the per-client
    /// policies are layered on; the per-client engine itself is built by the
    /// binary from [`ListStore::resolved`] plus the groups and devices.
    blocker: Arc<Blocker>,
    /// Run after each change that alters what is blocked, to rebuild the policies.
    on_change: RwLock<Option<OnChange>>,
}

/// Identifies a cache file's content for cache keying: modification time plus
/// size, both cheap to read and both changing on every download. Deliberately
/// coarser than a hash — a stamp only needs to tell "the file changed".
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    mtime_ms: i64,
    len: u64,
}

/// Gemeinsamer [`FeedIndex`] der geparsten Block-Feeds plus Sicht je Feed.
/// Schluessel = (id, Stamp) aller enthaltenen Feeds in Abo-Reihenfolge.
struct FeedIndexCache {
    key: Vec<(String, Stamp)>,
    sets: HashMap<String, Arc<DomainSet>>,
}

impl Stamp {
    fn of(path: &Path) -> Option<Stamp> {
        let meta = std::fs::metadata(path).ok()?;
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|since| since.as_millis() as i64)
            .unwrap_or(0);
        Some(Stamp {
            mtime_ms,
            len: meta.len(),
        })
    }
}

/// One reusable block-list object the per-client policies can switch on or off:
/// a subscribed feed, resolved to its domain set.
///
/// The set rides behind an [`Arc`] so one parsed feed is shared by the blocker,
/// the policy engine and every per-scope policy instead of being copied into
/// each of them — a deep copy per consumer is what once pushed activating a
/// large list past a small box's memory.
#[derive(Clone, Debug)]
pub struct ListObject {
    /// Stable id, referenced by a scope's list delta (the subscription id).
    pub id: String,
    /// Display name shown in the dashboard.
    pub label: String,
    /// The domains this object blocks, shared with every other consumer.
    pub set: Arc<DomainSet>,
    /// Regeln mit Optionen ($dnstype, $important, @@) aus demselben Feed.
    /// Leer bei eigenen Listen, die nur Klartextnamen halten.
    pub rules: Arc<justdns_filter::RuleSet>,
    /// Whether it is on in the global default (the subscription's enabled flag).
    pub enabled: bool,
}

/// One block feed's catalogue entry: its id, display name and global enabled
/// flag, without the resolved domain set. Returned by
/// [`ListStore::block_feed_catalog`] for callers that only list the feeds.
#[derive(Clone, Debug)]
pub struct BlockFeedEntry {
    /// Stable id, referenced by a scope's list delta (the subscription id).
    pub id: String,
    /// Display name shown in the dashboard.
    pub label: String,
    /// Whether it is on in the global default (the subscription's enabled flag).
    pub enabled: bool,
}

/// The user-managed building blocks the policy coordinator folds into the global
/// and per-scope policies: the merged allow set, the user's own manual block set,
/// and each block feed as a switchable object. The blocked services are added by
/// the binary, which owns them.
///
/// The merged sets ride behind [`Arc`]s so handing them to the engine (and to
/// every per-scope policy on top) is a reference bump, not a copy.
#[derive(Clone, Debug, Default)]
pub struct ResolvedLists {
    /// The global allow set: manual allow entries plus every enabled allow feed.
    pub allow: Arc<DomainSet>,
    /// Nur die eigenen globalen Freigaben, ohne Abos.
    pub own_allow: Arc<DomainSet>,
    /// The user's own manual block entries, as one set (always on globally).
    pub own_block: DomainSet,
    /// Every block feed subscription, resolved, with its global enabled flag.
    pub block_feeds: Vec<ListObject>,
    /// Custom block lists, resolved, with their global enabled flag.
    pub custom_block_lists: Vec<ListObject>,
    /// Custom allow lists, resolved, with their global enabled flag.
    pub custom_allow_lists: Vec<ListObject>,
    /// The merged newly-registered-domain warn set: every enabled warn feed.
    /// Handed to the phishing detector, never to the blocking policy.
    pub warn: Arc<DomainSet>,
    /// The merged response-IP block set: every enabled IP feed. Checked against
    /// resolver answers, never against query names, so it is global (not scoped
    /// per device) like the warn set.
    pub ip_block: Arc<IpSet>,
    /// The built-in answer-IP allowlist (the large eyeball CDNs). Always active in
    /// the background and not user-editable: an answer IP in this set overrides the
    /// response-IP block, so a big CDN sharing space with a flagged host still
    /// resolves. Only matters while a block-IP list is active.
    pub ip_allow: Arc<IpSet>,
}

/// A cheap, cloneable handle to the persistent lists.
#[derive(Clone)]
pub struct ListStore {
    inner: Arc<Inner>,
}

/// Adressen der Preset-Abos dem eingebauten Katalog angleichen. Der Katalog ist
/// einkompiliert und damit massgeblich: zieht eine Liste um, erreicht die
/// Aenderung so auch Knoten, die das Abo laengst angelegt haben. Der Cache
/// haengt an der Abo-Id und bleibt liegen, bis der naechste Abruf ihn ersetzt.
/// Gibt zurueck, ob sich etwas geaendert hat.
fn sync_preset_urls(lists: &mut UserLists) -> bool {
    let mut changed = false;
    for sub in &mut lists.subscriptions {
        let Some(key) = sub.preset.as_deref() else {
            continue;
        };
        let Some(catalogue) = preset(key) else {
            continue;
        };
        if sub.url == catalogue.url {
            continue;
        }
        sub.url = catalogue.url.to_owned();
        // Der Fehler galt der alten Adresse und sagt ueber die neue nichts.
        sub.last_error = None;
        changed = true;
    }
    changed
}

/// One-time migration: move the flat `allow` and `block` entries into named
/// custom lists so users can manage everything through the new list UI.
/// Does nothing when `migrated` is already set or both buckets are empty.
fn migrate_to_custom_lists(lists: &mut UserLists, now_ms: u64) {
    if lists.migrated {
        return;
    }
    if lists.allow.is_empty() && lists.block.is_empty() {
        lists.migrated = true;
        return;
    }
    if !lists.allow.is_empty() {
        lists.custom_lists.push(CustomList {
            id: "custom:default-allow".into(),
            name: "My Allows".into(),
            description: String::new(),
            author: String::new(),
            kind: ListKind::Allow,
            color: "#22C55E".into(),
            emoji: "\u{2705}".into(),
            entries: std::mem::take(&mut lists.allow),
            enabled: true,
            source_url: None,
            source_version: None,
            created_ms: now_ms,
            updated_ms: now_ms,
        });
    }
    if !lists.block.is_empty() {
        lists.custom_lists.push(CustomList {
            id: "custom:default-block".into(),
            name: "My Blocks".into(),
            description: String::new(),
            author: String::new(),
            kind: ListKind::Block,
            color: "#EF4444".into(),
            emoji: "\u{1F6AB}".into(),
            entries: std::mem::take(&mut lists.block),
            enabled: true,
            source_url: None,
            source_version: None,
            created_ms: now_ms,
            updated_ms: now_ms,
        });
    }
    lists.migrated = true;
}

impl ListStore {
    /// Load the lists from `path`, caching feeds under `cache_dir`, and push the
    /// merged sets into `blocker`. A missing file starts empty. Cached feeds are
    /// read from disk so the blocker is populated at once, with no network.
    pub fn load(
        path: impl Into<PathBuf>,
        cache_dir: impl Into<PathBuf>,
        blocker: Arc<Blocker>,
    ) -> Result<Self, ListError> {
        let path = path.into();
        let cache_dir = cache_dir.into();
        let lists = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|source| ListError::Parse {
                path: path.clone(),
                source,
            })?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let seed = UserLists::default();
                write_atomic(&path, &seed)?;
                seed
            }
            Err(source) => {
                return Err(ListError::Io {
                    path: path.clone(),
                    source,
                });
            }
        };

        // Normalisieren und doppelte Namen zusammenlegen; nur schreiben, wenn
        // sich dadurch wirklich etwas aendert, damit eine saubere Datei
        // unveraendert liegen bleibt.
        let cleaned = clean_lists(lists.clone());
        if cleaned != lists {
            write_atomic(&path, &cleaned)?;
        }
        let mut lists = cleaned;

        // One-time migration: move flat allow/block into named custom lists.
        let was_migrated = lists.migrated;
        migrate_to_custom_lists(&mut lists, now_ms());
        if !was_migrated && lists.migrated {
            write_atomic(&path, &lists)?;
        }

        // Preset-Abos auf die Adresse aus dem Katalog ziehen. Ein Abo haelt
        // seine URL seit der Anlage fest; zieht die Quelle um, liefe es sonst
        // bis in alle Zukunft gegen die alte Adresse.
        if sync_preset_urls(&mut lists) {
            write_atomic(&path, &lists)?;
        }

        let store = Self {
            inner: Arc::new(Inner {
                path,
                cache_dir,
                lists: RwLock::new(lists),
                feed_index: Mutex::new(None),
                scope_sets: Mutex::new(HashMap::new()),
                feed_rules: Mutex::new(HashMap::new()),
                wanted: Mutex::new(HashSet::new()),
                upstream_hosts: Mutex::new(Vec::new()),
                merged_allow: Mutex::new(None),
                merged_warn: Mutex::new(None),
                merged_ip: Mutex::new(None),
                fetch_lock: Mutex::new(()),
                blocker,
                on_change: RwLock::new(None),
            }),
        };
        // Populate the blocker from the manual entries and any cached feeds.
        let lists = store.read();
        store.rebuild(&lists);
        drop(lists);
        Ok(store)
    }

    /// Upstream-Hostnamen setzen, die automatisch freigestellt werden.
    /// Invalidiert den Allow-Cache, damit der naechste Rebuild sie einbezieht.
    pub fn set_upstream_hosts(&self, hosts: Vec<String>) {
        let mut guard = self.inner.upstream_hosts.lock().expect("upstream_hosts poisoned");
        if *guard == hosts {
            return;
        }
        *guard = hosts;
        // Allow-Cache invalidieren.
        *self.inner.merged_allow.lock().expect("merged_allow poisoned") = None;
    }

    /// Register the callback run after every change that alters what is blocked,
    /// so the binary can rebuild the live per-client policies. Replaces any
    /// previously registered callback.
    pub fn on_change(&self, callback: impl Fn() + Send + Sync + 'static) {
        *self.inner.on_change.write().expect("lists lock poisoned") = Some(Arc::new(callback));
    }

    fn fire_on_change(&self) {
        let callback = self
            .inner
            .on_change
            .read()
            .expect("lists lock poisoned")
            .clone();
        if let Some(callback) = callback {
            callback();
        }
    }

    /// The user-managed building blocks for the policy coordinator: the merged
    /// allow set, the user's own manual block set, and each block feed as a
    /// switchable object. Mirrors how [`rebuild`](Self::rebuild) assembles the
    /// global blocker, but returns the pieces as data so the binary can layer the
    /// groups' and devices' deltas on top.
    ///
    /// Block-Feeds als Sichten auf den gemeinsamen FeedIndex; Index und die
    /// merged allow/warn/IP sets werden wiederverwendet, solange sich keine
    /// Eingabe geaendert hat. Geaenderte Feed-Auswahl: ein Neubau im Hintergrund.
    pub fn resolved(&self) -> ResolvedLists {
        let lists = self.read();

        let allow = self.merged_allow(&lists);
        let mut own_allow = DomainSet::new();
        for entry in active(&lists.allow) {
            own_allow.add_allow_rule(&entry.domain);
        }
        // Eigene Listen zaehlen wie eigene Freigaben, abonnierte (source_url) nicht.
        for cl in &lists.custom_lists {
            if cl.enabled && cl.kind == ListKind::Allow && cl.source_url.is_none() {
                for entry in active(&cl.entries) {
                    own_allow.add_allow_rule(&entry.domain);
                }
            }
        }
        own_allow.shrink_to_fit();

        let mut own_block = DomainSet::new();
        for entry in active(&lists.block) {
            own_block.add_rules(&entry.domain);
        }

        let warn = self.merged_warn(&lists);
        let ip_block = self.merged_ip(&lists);
        // The answer-IP allow set is the built-in CDN allowlist: always active in
        // the background and never surfaced in the UI, it keeps the large eyeball
        // services from being caught by a response-IP block. It only has an effect
        // while a block-IP list is active, since the answer path checks it only
        // then.
        let ip_allow = Arc::new(IpSet::from_rules(justdns_filter::BUILTIN_ANSWER_ALLOW));
        let feed_sets = self.block_feed_sets(&lists);
        let feed_rules = self.block_feed_rules(&feed_sets);
        let no_rules: Arc<justdns_filter::RuleSet> = Arc::new(justdns_filter::RuleSet::new());
        let mut block_feeds = Vec::new();
        for sub in &lists.subscriptions {
            // Allow/warn/IP feeds merge (cached above); each block feed stays its
            // own switchable object a scope can toggle, shared behind an Arc.
            if sub.kind != ListKind::Block {
                continue;
            }
            // Disabled and unused by any scope: not parsed, empty set.
            let set = feed_sets.get(&sub.id).cloned();
            block_feeds.push(ListObject {
                id: sub.id.clone(),
                label: sub.name.clone(),
                set: set.unwrap_or_else(|| Arc::new(DomainSet::new())),
                rules: feed_rules
                    .get(&sub.id)
                    .map_or_else(|| Arc::clone(&no_rules), Arc::clone),
                enabled: sub.enabled,
            });
        }

        let mut custom_block_lists = Vec::new();
        let mut custom_allow_lists = Vec::new();
        for cl in &lists.custom_lists {
            let mut set = DomainSet::new();
            for entry in active(&cl.entries) {
                match cl.kind {
                    ListKind::Allow => set.add_allow_rule(&entry.domain),
                    _ => set.add_rules(&entry.domain),
                }
            }
            let obj = ListObject {
                id: cl.id.clone(),
                label: cl.name.clone(),
                set: Arc::new(set),
                rules: Arc::clone(&no_rules),
                enabled: cl.enabled,
            };
            match cl.kind {
                ListKind::Allow => custom_allow_lists.push(obj),
                _ => {
                    block_feeds.push(obj.clone());
                    custom_block_lists.push(obj);
                }
            }
        }

        ResolvedLists {
            allow,
            own_allow: Arc::new(own_allow),
            own_block,
            block_feeds,
            custom_block_lists,
            custom_allow_lists,
            warn,
            ip_block,
            ip_allow,
        }
    }

    /// Like [`resolved`](Self::resolved), with the disabled block feeds the
    /// scopes switch on. Disabled feeds outside `wanted` fallen beim naechsten
    /// Index-Bau heraus.
    pub fn resolved_for(&self, wanted: HashSet<String>) -> ResolvedLists {
        *self.inner.wanted.lock().expect("wanted poisoned") = wanted;
        self.resolved()
    }

    fn wanted(&self) -> HashSet<String> {
        self.inner.wanted.lock().expect("wanted poisoned").clone()
    }

    /// Regelsaetze der Block-Abos, deren Mengen `sets` enthaelt. Eine Datei wird
    /// nur neu geparst, wenn sie sich geaendert hat; sonst teilen sich alle
    /// Aufrufer den [`Arc`].
    fn block_feed_rules(
        &self,
        sets: &HashMap<String, Arc<DomainSet>>,
    ) -> HashMap<String, Arc<justdns_filter::RuleSet>> {
        let mut cache = self.inner.feed_rules.lock().expect("feed rules poisoned");
        cache.retain(|id, _| sets.contains_key(id));
        let mut out = HashMap::new();
        for id in sets.keys() {
            let path = self.cache_file(id);
            let Some(stamp) = Stamp::of(&path) else {
                cache.remove(id);
                continue;
            };
            let rules = match cache.get(id) {
                Some((cached, rules)) if *cached == stamp => Arc::clone(rules),
                _ => {
                    let rules = Arc::new(stream_rule_set(&path));
                    cache.insert(id.clone(), (stamp, Arc::clone(&rules)));
                    rules
                }
            };
            if !rules.is_empty() {
                out.insert(id.clone(), rules);
            }
        }
        out
    }

    /// Sichten aller geparsten Block-Feeds (aktiv oder von einem Scope gewuenscht),
    /// aus einem gemeinsamen [`FeedIndex`]. Neu gebaut nur, wenn sich die Feed-Auswahl
    /// oder eine Cache-Datei geaendert hat; sonst werden die [`Arc`]s geteilt.
    fn block_feed_sets(&self, lists: &UserLists) -> HashMap<String, Arc<DomainSet>> {
        let mut sets = self.enabled_feed_sets(lists);
        let wanted = self.wanted();
        let mut scope = self.inner.scope_sets.lock().expect("scope sets poisoned");
        // Nur noch gewuenschte, deaktivierte Feeds behalten.
        scope.retain(|id, _| {
            lists.subscriptions.iter().any(|sub| {
                &sub.id == id && sub.kind == ListKind::Block && !sub.enabled && wanted.contains(id)
            })
        });
        for sub in &lists.subscriptions {
            if sub.kind != ListKind::Block || sub.enabled || !wanted.contains(&sub.id) {
                continue;
            }
            let path = self.cache_file(&sub.id);
            let Some(stamp) = Stamp::of(&path) else {
                scope.remove(&sub.id);
                continue;
            };
            let set = match scope.get(&sub.id) {
                Some((cached, set)) if *cached == stamp => Arc::clone(set),
                _ => {
                    scope.remove(&sub.id);
                    let Some(set) = stream_domain_set(&path) else {
                        continue;
                    };
                    let set = Arc::new(set);
                    scope.insert(sub.id.clone(), (stamp, Arc::clone(&set)));
                    set
                }
            };
            sets.insert(sub.id.clone(), set);
        }
        sets
    }

    /// Sichten der aktiven Block-Feeds aus dem gemeinsamen Index; neu gebaut nur
    /// bei geaenderter Auswahl oder Cache-Datei.
    fn enabled_feed_sets(&self, lists: &UserLists) -> HashMap<String, Arc<DomainSet>> {
        let key: Vec<(String, Stamp)> = lists
            .subscriptions
            .iter()
            .filter(|sub| sub.kind == ListKind::Block && sub.enabled)
            .filter_map(|sub| {
                Stamp::of(&self.cache_file(&sub.id)).map(|stamp| (sub.id.clone(), stamp))
            })
            .collect();
        let mut cache = self.inner.feed_index.lock().expect("feed index poisoned");
        if let Some(cached) = cache.as_ref() {
            if cached.key == key {
                return cached.sets.clone();
            }
        }
        *cache = None;
        let sets = self.build_feed_index(lists, &key);
        *cache = Some(FeedIndexCache {
            key,
            sets: sets.clone(),
        });
        sets
    }

    /// Feeds in einen [`FeedIndex`] streamen, vorab dimensioniert (kein Umkopieren
    /// beim Wachsen). Feeds ueber [`FEED_INDEX_MAX`] bleiben eigene Mengen.
    fn build_feed_index(
        &self,
        lists: &UserLists,
        key: &[(String, Stamp)],
    ) -> HashMap<String, Arc<DomainSet>> {
        let indexed = key.len().min(FEED_INDEX_MAX);
        let mut largest = 0usize;
        let mut total = 0usize;
        let mut bytes = 0usize;
        for (id, stamp) in &key[..indexed] {
            let count = lists
                .subscriptions
                .iter()
                .find(|sub| &sub.id == id)
                .and_then(|sub| sub.last_count)
                .unwrap_or(stamp.len as usize / 16);
            largest = largest.max(count);
            total += count;
            bytes += stamp.len as usize;
        }
        // Ueberlappung: halbe Summe der kleineren Feeds.
        let entries = largest + (total - largest) / 2;
        let mut builder = FeedIndexBuilder::new(indexed, entries, bytes);
        for (bit, (id, _)) in key[..indexed].iter().enumerate() {
            let Ok(file) = std::fs::File::open(self.cache_file(id)) else {
                continue;
            };
            for line in std::io::BufReader::new(file).lines() {
                let Ok(line) = line else { break };
                builder.add_rule(bit, &line);
            }
        }
        let index = builder.finish();
        let mut sets = HashMap::with_capacity(key.len());
        for (bit, (id, _)) in key[..indexed].iter().enumerate() {
            sets.insert(id.clone(), Arc::new(index.view(bit)));
        }
        for (id, _) in &key[indexed..] {
            if let Some(set) = stream_domain_set(&self.cache_file(id)) {
                sets.insert(id.clone(), Arc::new(set));
            }
        }
        sets
    }

    #[cfg(test)]
    fn block_feed_set(&self, id: &str) -> Option<Arc<DomainSet>> {
        let lists = self.read();
        self.block_feed_sets(&lists).get(id).cloned()
    }

    /// Test: ob ein Feed aktuell geparst im Index liegt.
    #[cfg(test)]
    fn parsed(&self, id: &str) -> bool {
        self.inner
            .feed_index
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|cache| cache.sets.contains_key(id))
            || self.inner.scope_sets.lock().unwrap().contains_key(id)
    }

    /// The merged allow set: the user's entries, every enabled allow feed
    /// and the configured upstream hostnames (DoT/DoH), reused unless an
    /// input changed.
    fn merged_allow(&self, lists: &UserLists) -> Arc<DomainSet> {
        let feeds = self.kind_stamps(lists, ListKind::Allow);
        // Collect custom allow list entries for the cache key.
        let custom_allow_entries: Vec<&ListEntry> = lists
            .custom_lists
            .iter()
            .filter(|cl| cl.enabled && cl.kind == ListKind::Allow)
            .flat_map(|cl| cl.entries.iter())
            .collect();
        let upstream = {
            let guard = self.inner.upstream_hosts.lock().expect("upstream_hosts poisoned");
            let key = merge_allow_key_ext(&lists.allow, &custom_allow_entries, &feeds, &guard);
            if let Some(set) = take_cached(&self.inner.merged_allow, key) {
                return set;
            }
            guard.clone()
        };
        let key = merge_allow_key_ext(&lists.allow, &custom_allow_entries, &feeds, &upstream);
        let mut set = DomainSet::new();
        for entry in active(&lists.allow) {
            set.add_allow_rule(&entry.domain);
        }
        // Custom allow lists.
        for cl in &lists.custom_lists {
            if !cl.enabled || cl.kind != ListKind::Allow {
                continue;
            }
            for entry in active(&cl.entries) {
                set.add_allow_rule(&entry.domain);
            }
        }
        for (id, _) in &feeds {
            stream_allow_into(&mut set, &self.cache_file(id));
        }
        for host in upstream.iter() {
            set.add_allow_rule(host);
        }
        set.shrink_to_fit();
        store_cached(&self.inner.merged_allow, key, set)
    }

    /// The merged newly-registered-domain warn set: every enabled warn feed,
    /// reused unless a feed cache file changed.
    fn merged_warn(&self, lists: &UserLists) -> Arc<DomainSet> {
        let feeds = self.kind_stamps(lists, ListKind::Warn);
        let key = merge_key(&[], &feeds);
        if let Some(set) = take_cached(&self.inner.merged_warn, key) {
            return set;
        }
        let mut set = DomainSet::new();
        for (id, _) in &feeds {
            stream_into(&mut set, &self.cache_file(id));
        }
        set.shrink_to_fit();
        store_cached(&self.inner.merged_warn, key, set)
    }

    /// The merged response-IP block set: every enabled IP feed, reused unless a
    /// feed cache file changed.
    fn merged_ip(&self, lists: &UserLists) -> Arc<IpSet> {
        let feeds = self.kind_stamps(lists, ListKind::BlockIp);
        let key = merge_key(&[], &feeds);
        if let Some(set) = take_cached(&self.inner.merged_ip, key) {
            return set;
        }
        let mut set = IpSet::new();
        for (id, _) in &feeds {
            if let Ok(file) = std::fs::File::open(self.cache_file(id)) {
                for line in std::io::BufReader::new(file).lines() {
                    let Ok(line) = line else { break };
                    set.add_rule(&line);
                }
            }
        }
        store_cached(&self.inner.merged_ip, key, set)
    }

    /// The `(id, stamp)` pairs of every enabled feed of `kind`, in subscription
    /// order — the merge cache's input fingerprint.
    fn kind_stamps(&self, lists: &UserLists, kind: ListKind) -> Vec<(String, Stamp)> {
        lists
            .subscriptions
            .iter()
            .filter(|sub| sub.kind == kind && sub.enabled)
            .filter_map(|sub| {
                Stamp::of(&self.cache_file(&sub.id)).map(|stamp| (sub.id.clone(), stamp))
            })
            .collect()
    }

    /// The block-feed catalogue for the dashboard: each block subscription's id,
    /// name and global enabled flag, with no domain sets. Reads only the
    /// in-memory subscription metadata, never the cached feed files, so callers
    /// that just need to list the feeds (the devices view) do not pay for parsing
    /// every feed's domains. Order matches [`resolved`](Self::resolved).
    pub fn block_feed_catalog(&self) -> Vec<BlockFeedEntry> {
        let lists = self.read();
        let mut catalog: Vec<BlockFeedEntry> = lists
            .subscriptions
            .iter()
            .filter(|sub| sub.kind == ListKind::Block)
            .map(|sub| BlockFeedEntry {
                id: sub.id.clone(),
                label: sub.name.clone(),
                enabled: sub.enabled,
            })
            .collect();
        // Custom block lists are toggleable per scope too.
        for cl in &lists.custom_lists {
            if cl.kind == ListKind::Block {
                catalog.push(BlockFeedEntry {
                    id: cl.id.clone(),
                    label: cl.name.clone(),
                    enabled: cl.enabled,
                });
            }
        }
        catalog
    }

    /// Build the domain set a catalogue preset would contribute, **without**
    /// switching it on, for the dry-run. Reads the cached feed when one is
    /// already on disk (the preset is active, or was fetched before), so the
    /// common case costs no network; otherwise it fetches the feed now. Returns
    /// the set and its distinct-domain count. Blocking (it may do network I/O),
    /// so an async caller wraps it in `spawn_blocking`.
    pub fn candidate_preset(&self, key: &str) -> Result<(DomainSet, usize), ListError> {
        let preset = preset(key).ok_or_else(|| ListError::UnknownPreset(key.to_owned()))?;
        let id = {
            let lists = self.read();
            lists
                .subscriptions
                .iter()
                .find(|sub| sub.preset.as_deref() == Some(key))
                .map(|sub| sub.id.clone())
        };
        self.candidate(id.as_deref(), preset.url)
    }

    /// Dry-run set from the cache file or a fresh download. The cache is read
    /// without the fetch lock (it is committed by rename, so a reader always
    /// sees one whole file); only a download takes the lock.
    fn candidate(&self, id: Option<&str>, url: &str) -> Result<(DomainSet, usize), ListError> {
        if let Some(set) = id.and_then(|id| stream_domain_set(&self.cache_file(id))) {
            let count = set.len();
            return Ok((set, count));
        }
        let _serialised = self.inner.fetch_lock.lock().expect("fetch lock poisoned");
        let mut set = DomainSet::new();
        let reader = open_feed(url).map_err(ListError::Fetch)?;
        stream_lines(reader, |line| {
            set.add_rule(line);
            Ok(())
        })
        .map_err(ListError::Fetch)?;
        let count = set.len();
        Ok((set, count))
    }

    /// Build the domain set an existing subscription (a preset or a hand-added
    /// feed) would contribute, for the dry-run. Reads the cached feed when
    /// present, else fetches it now. Returns the set and its distinct-domain
    /// count. Blocking; wrap async callers in `spawn_blocking`.
    pub fn candidate_subscription(&self, id: &str) -> Result<(DomainSet, usize), ListError> {
        let url = {
            let lists = self.read();
            let sub = lists
                .subscriptions
                .iter()
                .find(|sub| sub.id == id)
                .ok_or_else(|| ListError::UnknownSubscription(id.to_owned()))?;
            sub.url.clone()
        };
        self.candidate(Some(id), &url)
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, UserLists> {
        self.inner.lists.read().expect("lists lock poisoned")
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, UserLists> {
        self.inner.lists.write().expect("lists lock poisoned")
    }

    /// A view of everything the dashboard needs: manual entries, subscriptions
    /// and the catalogue with each preset's live state.
    pub fn view(&self) -> ListsView {
        let lists = self.read();
        let presets = presets()
            .iter()
            .map(|preset| {
                let sub = lists
                    .subscriptions
                    .iter()
                    .find(|sub| sub.preset.as_deref() == Some(preset.key));
                PresetView {
                    preset: *preset,
                    active: sub.is_some(),
                    enabled: sub.is_some_and(|sub| sub.enabled),
                }
            })
            .collect();
        let custom_lists = lists
            .custom_lists
            .iter()
            .map(|cl| {
                let which = match cl.kind {
                    ListKind::Allow => Which::Allow,
                    _ => Which::Block,
                };
                let entries: Vec<ListEntryView> = cl
                    .entries
                    .iter()
                    .map(|entry| ListEntryView::of(entry, which))
                    .collect();
                let active_count = cl.entries.iter().filter(|e| e.enabled).count();
                CustomListView {
                    id: cl.id.clone(),
                    name: cl.name.clone(),
                    description: cl.description.clone(),
                    author: cl.author.clone(),
                    kind: cl.kind,
                    color: cl.color.clone(),
                    emoji: cl.emoji.clone(),
                    entry_count: entries.len(),
                    active_count,
                    entries,
                    enabled: cl.enabled,
                    source_url: cl.source_url.clone(),
                }
            })
            .collect();

        // The migration notice shows once: when the migration happened but
        // custom lists exist (entries were moved into them).
        let show_migration_notice =
            lists.migrated && !lists.migration_notice_dismissed && !lists.custom_lists.is_empty() && lists.allow.is_empty() && lists.block.is_empty();

        ListsView {
            allow: lists
                .allow
                .iter()
                .map(|entry| ListEntryView::of(entry, Which::Allow))
                .collect(),
            block: lists
                .block
                .iter()
                .map(|entry| ListEntryView::of(entry, Which::Block))
                .collect(),
            subscriptions: lists.subscriptions.clone(),
            presets,
            custom_lists,
            show_migration_notice,
            allow_active: self.inner.blocker.allow_len(),
            block_active: self.inner.blocker.custom_len(),
        }
    }

    /// A snapshot of the user's stored lists — their allow/block entries and
    /// their subscriptions — for a backup export.
    pub fn snapshot(&self) -> UserLists {
        self.read().clone()
    }

    /// Replace the whole stored list set from a restored backup, then persist
    /// and rebuild the live blocker. The feed caches on disk are left as they
    /// are: a restored subscription contributes to the blocker again only once
    /// its feed is next fetched (the periodic refresh, or a manual one).
    pub fn replace(&self, lists: UserLists) -> Result<(), ListError> {
        let lists = clean_lists(lists);
        let mut guard = self.write();
        *guard = lists;
        self.persist(&guard)?;
        self.rebuild(&guard);
        drop(guard);
        self.fire_on_change();
        Ok(())
    }

    /// Add a domain to the user's allow list, with an optional note. Validated
    /// and normalised; adding a name already present keeps it, and only sets the
    /// note when one is given (so a plain re-add never wipes an existing note).
    /// Returns the normalised domain.
    pub fn add_allow(&self, domain: &str, note: Option<&str>) -> Result<String, ListError> {
        self.add_entry(domain, note, Which::Allow)
    }

    /// Remove a domain from the user's allow list.
    pub fn remove_allow(&self, domain: &str) -> Result<(), ListError> {
        self.remove_entry(domain, Which::Allow)
    }

    /// Set or clear the note on an existing allow entry. An empty note clears it.
    pub fn set_allow_note(&self, domain: &str, note: Option<&str>) -> Result<(), ListError> {
        self.set_note(domain, note, Which::Allow)
    }

    /// Add a domain to the user's own block list, with an optional note.
    pub fn add_block(&self, domain: &str, note: Option<&str>) -> Result<String, ListError> {
        self.add_entry(domain, note, Which::Block)
    }

    /// Remove a domain from the user's own block list.
    pub fn remove_block(&self, domain: &str) -> Result<(), ListError> {
        self.remove_entry(domain, Which::Block)
    }

    /// Add several domains to the block list in one go, persisting and rebuilding
    /// only once. Returns how many were newly added; a domain already on the list
    /// is left as it is, and one that does not parse as a host is skipped. Used by
    /// the "block this company" action, which adds a whole catalogue of domains at
    /// once. `note` is attached to each newly added entry.
    pub fn add_blocks(&self, domains: &[&str], note: Option<&str>) -> Result<usize, ListError> {
        self.add_many(domains, note, true, Which::Block)
    }

    /// Wie [`ListStore::add_blocks`], nur werden die Eintraege abgeschaltet
    /// angelegt: fuer eine Uebernahme, die den Schalter der Quelle mitbringt.
    pub fn add_blocks_disabled(
        &self,
        domains: &[&str],
        note: Option<&str>,
    ) -> Result<usize, ListError> {
        self.add_many(domains, note, false, Which::Block)
    }

    /// Wie [`ListStore::add_blocks`], nur fuer die Allowliste. Vorhandene
    /// Eintraege bleiben unberuehrt.
    pub fn add_allows(&self, domains: &[&str], note: Option<&str>) -> Result<usize, ListError> {
        self.add_many(domains, note, true, Which::Allow)
    }

    /// Wie [`ListStore::add_allows`], nur abgeschaltet angelegt.
    pub fn add_allows_disabled(
        &self,
        domains: &[&str],
        note: Option<&str>,
    ) -> Result<usize, ListError> {
        self.add_many(domains, note, false, Which::Allow)
    }

    fn add_many(
        &self,
        domains: &[&str],
        note: Option<&str>,
        enabled: bool,
        which: Which,
    ) -> Result<usize, ListError> {
        let note = clean_note(note);
        let mut lists = self.write();
        let bucket = which.bucket_mut(&mut lists);
        // Seed a set from the existing domains so each candidate is an O(1) check
        // (and dedups repeats within `domains`) instead of re-scanning the bucket.
        let mut seen: std::collections::HashSet<String> =
            bucket.iter().map(|entry| entry.domain.clone()).collect();
        let mut added_domains: Vec<String> = Vec::new();
        let mut added = 0usize;
        for domain in domains {
            let Some(normalised) = which.parse(domain) else {
                continue;
            };
            if !seen.insert(normalised.clone()) {
                continue;
            }
            added_domains.push(normalised.clone());
            bucket.push(ListEntry {
                domain: normalised,
                note: note.clone(),
                enabled,
            });
            added += 1;
        }
        if added > 0 {
            // Gegenliste: alle hinzugefuegten Hosts dort entfernen.
            let remove_set: std::collections::HashSet<&str> =
                added_domains.iter().map(|s| s.as_str()).collect();
            which.opposite().bucket_mut(&mut lists)
                .retain(|e| !remove_set.contains(e.domain.as_str()));
            which.bucket_mut(&mut lists)
                .sort_by(|a, b| a.domain.cmp(&b.domain));
            self.persist(&lists)?;
            self.rebuild(&lists);
            drop(lists);
            self.fire_on_change();
        }
        Ok(added)
    }

    /// Set or clear the note on an existing block entry. An empty note clears it.
    pub fn set_block_note(&self, domain: &str, note: Option<&str>) -> Result<(), ListError> {
        self.set_note(domain, note, Which::Block)
    }

    /// Switch an existing allow entry on or off. A switched-off entry stays
    /// stored and listed, but is out of every merged set.
    pub fn set_allow_enabled(&self, domain: &str, enabled: bool) -> Result<(), ListError> {
        self.set_enabled(domain, enabled, Which::Allow)
    }

    /// Switch an existing block entry on or off.
    pub fn set_block_enabled(&self, domain: &str, enabled: bool) -> Result<(), ListError> {
        self.set_enabled(domain, enabled, Which::Block)
    }

    fn set_enabled(&self, domain: &str, enabled: bool, which: Which) -> Result<(), ListError> {
        let target = which
            .parse(domain)
            .unwrap_or_else(|| domain.trim().to_ascii_lowercase());
        let mut lists = self.write();
        let bucket = which.bucket_mut(&mut lists);
        let entry = bucket
            .iter_mut()
            .find(|entry| entry.domain == target || entry.domain == domain)
            .ok_or_else(|| ListError::InvalidDomain(domain.to_owned()))?;
        if entry.enabled == enabled {
            return Ok(());
        }
        entry.enabled = enabled;
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.fire_on_change();
        Ok(())
    }

    fn add_entry(
        &self,
        domain: &str,
        note: Option<&str>,
        which: Which,
    ) -> Result<String, ListError> {
        let normalised = which
            .parse(domain)
            .ok_or_else(|| ListError::InvalidDomain(domain.to_owned()))?;
        let note = clean_note(note);
        let mut lists = self.write();
        // Gegenliste: Host dort entfernen, damit Allow/Block nicht kollidieren.
        let opposite = which.opposite().bucket_mut(&mut lists);
        opposite.retain(|e| e.domain != normalised);
        let bucket = which.bucket_mut(&mut lists);
        match bucket.iter_mut().find(|entry| entry.domain == normalised) {
            // A re-add updates the note only when one was supplied.
            Some(existing) => {
                if note.is_some() {
                    existing.note = note;
                }
                // Re-adding a switched-off entry switches it back on.
                existing.enabled = true;
            }
            None => {
                bucket.push(ListEntry {
                    domain: normalised.clone(),
                    note,
                    enabled: true,
                });
                bucket.sort_by(|a, b| a.domain.cmp(&b.domain));
            }
        }
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.fire_on_change();
        Ok(normalised)
    }

    fn set_note(&self, domain: &str, note: Option<&str>, which: Which) -> Result<(), ListError> {
        let target = which
            .parse(domain)
            .unwrap_or_else(|| domain.trim().to_ascii_lowercase());
        let note = clean_note(note);
        let mut lists = self.write();
        let bucket = which.bucket_mut(&mut lists);
        let entry = bucket
            .iter_mut()
            .find(|entry| entry.domain == target || entry.domain == domain)
            .ok_or_else(|| ListError::InvalidDomain(domain.to_owned()))?;
        entry.note = note;
        // No rebuild: a note never changes what is allowed or blocked.
        self.persist(&lists)?;
        Ok(())
    }

    fn remove_entry(&self, domain: &str, which: Which) -> Result<(), ListError> {
        // Normalise so "Doubleclick.net" removes "doubleclick.net"; fall back to
        // the raw string so an entry that predates stricter parsing can still go.
        let target = which
            .parse(domain)
            .unwrap_or_else(|| domain.trim().to_ascii_lowercase());
        let mut lists = self.write();
        let bucket = which.bucket_mut(&mut lists);
        bucket.retain(|entry| entry.domain != target && entry.domain != domain);
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.fire_on_change();
        Ok(())
    }

    /// Subscribe to an external feed by URL. Returns the new subscription's id.
    pub fn add_subscription(
        &self,
        name: &str,
        url: &str,
        kind: ListKind,
    ) -> Result<String, ListError> {
        let url = url.trim();
        if kind == ListKind::Unknown || !(url.starts_with("http://") || url.starts_with("https://"))
        {
            return Err(ListError::InvalidUrl(url.to_owned()));
        }
        let name = name.trim();
        let name = if name.is_empty() { url } else { name };
        let id = gen_id(url);
        let sub = Subscription {
            id: id.clone(),
            name: name.to_owned(),
            url: url.to_owned(),
            kind,
            enabled: true,
            preset: None,
            last_fetched_ms: None,
            last_count: None,
            last_error: None,
            raw_kind: None,
        };
        let mut lists = self.write();
        lists.subscriptions.push(sub);
        self.persist(&lists)?;
        // No rebuild yet: the feed is empty until the first refresh.
        Ok(id)
    }

    /// Remove a subscription and delete its cached feed.
    pub fn remove_subscription(&self, id: &str) -> Result<(), ListError> {
        let mut lists = self.write();
        let before = lists.subscriptions.len();
        lists.subscriptions.retain(|sub| sub.id != id);
        if lists.subscriptions.len() == before {
            return Err(ListError::UnknownSubscription(id.to_owned()));
        }
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.remove_cache(id);
        self.fire_on_change();
        Ok(())
    }

    /// Enable or disable a subscription without removing it.
    pub fn set_subscription_enabled(&self, id: &str, enabled: bool) -> Result<(), ListError> {
        let mut lists = self.write();
        let sub = lists
            .subscriptions
            .iter_mut()
            .find(|sub| sub.id == id)
            .ok_or_else(|| ListError::UnknownSubscription(id.to_owned()))?;
        sub.enabled = enabled;
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.fire_on_change();
        Ok(())
    }

    /// Update name, URL and/or kind of an existing subscription.
    pub fn update_subscription(
        &self,
        id: &str,
        name: &str,
        url: &str,
        kind: ListKind,
    ) -> Result<(), ListError> {
        let url = url.trim();
        if kind == ListKind::Unknown || !(url.starts_with("http://") || url.starts_with("https://"))
        {
            return Err(ListError::InvalidUrl(url.to_owned()));
        }
        let name = name.trim();
        let name = if name.is_empty() { url } else { name };
        let mut lists = self.write();
        let sub = lists
            .subscriptions
            .iter_mut()
            .find(|sub| sub.id == id)
            .ok_or_else(|| ListError::UnknownSubscription(id.to_owned()))?;
        let url_changed = sub.url != url;
        sub.name = name.to_owned();
        sub.url = url.to_owned();
        sub.kind = kind;
        sub.raw_kind = None;
        if url_changed {
            sub.last_fetched_ms = None;
            sub.last_count = None;
            sub.last_error = None;
        }
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        if url_changed {
            self.remove_cache(id);
        }
        self.fire_on_change();
        Ok(())
    }

    /// Switch a curated preset on (creating its subscription) or off (removing
    /// it). Toggling it on when already present just re-enables it.
    pub fn set_preset(&self, key: &str, on: bool) -> Result<(), ListError> {
        let preset = preset(key).ok_or_else(|| ListError::UnknownPreset(key.to_owned()))?;
        if on {
            let id = format!("preset-{key}");
            let mut lists = self.write();
            match lists
                .subscriptions
                .iter_mut()
                .find(|sub| sub.preset.as_deref() == Some(key))
            {
                Some(sub) => sub.enabled = true,
                None => lists.subscriptions.push(Subscription {
                    id,
                    name: preset.name.to_owned(),
                    url: preset.url.to_owned(),
                    kind: preset.kind,
                    enabled: true,
                    preset: Some(key.to_owned()),
                    last_fetched_ms: None,
                    last_count: None,
                    last_error: None,
                    raw_kind: None,
                }),
            }
            self.persist(&lists)?;
            self.rebuild(&lists);
            drop(lists);
            self.fire_on_change();
            Ok(())
        } else {
            let mut lists = self.write();
            let removed: Vec<String> = lists
                .subscriptions
                .iter()
                .filter(|sub| sub.preset.as_deref() == Some(key))
                .map(|sub| sub.id.clone())
                .collect();
            lists
                .subscriptions
                .retain(|sub| sub.preset.as_deref() != Some(key));
            self.persist(&lists)?;
            self.rebuild(&lists);
            drop(lists);
            for id in removed {
                self.remove_cache(&id);
            }
            self.fire_on_change();
            Ok(())
        }
    }

    /// Dismiss the migration banner permanently.
    pub fn dismiss_migration_notice(&self) -> Result<(), ListError> {
        let mut lists = self.write();
        lists.migration_notice_dismissed = true;
        self.persist(&lists)?;
        Ok(())
    }

    // ── Custom List CRUD ──────────────────────────────────────────────

    const MAX_CUSTOM_LISTS: usize = 50;
    const MAX_ENTRIES_PER_LIST: usize = 10_000;

    pub fn add_custom_list(
        &self,
        name: &str,
        kind: ListKind,
        description: &str,
        author: &str,
        color: &str,
        emoji: &str,
    ) -> Result<CustomList, ListError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ListError::EmptyName);
        }
        let mut lists = self.write();
        if lists.custom_lists.len() >= Self::MAX_CUSTOM_LISTS {
            return Err(ListError::TooManyLists(Self::MAX_CUSTOM_LISTS));
        }
        let cl = CustomList {
            id: format!("custom:{}", uuid_v4()),
            name: name.to_owned(),
            description: description.to_owned(),
            author: author.to_owned(),
            kind,
            color: color.to_owned(),
            emoji: emoji.to_owned(),
            entries: Vec::new(),
            enabled: true,
            created_ms: now_ms(),
            updated_ms: now_ms(),
            source_version: Some(1),
            source_url: None,
        };
        let out = cl.clone();
        lists.custom_lists.push(cl);
        self.persist(&lists)?;
        // No rebuild needed: empty list changes nothing.
        drop(lists);
        self.fire_on_change();
        Ok(out)
    }

    pub fn remove_custom_list(&self, id: &str) -> Result<(), ListError> {
        let mut lists = self.write();
        let before = lists.custom_lists.len();
        lists.custom_lists.retain(|cl| cl.id != id);
        if lists.custom_lists.len() == before {
            return Err(ListError::ListNotFound(id.to_owned()));
        }
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.fire_on_change();
        Ok(())
    }

    pub fn update_custom_list(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        color: Option<&str>,
        emoji: Option<&str>,
    ) -> Result<(), ListError> {
        if let Some(n) = name {
            if n.trim().is_empty() {
                return Err(ListError::EmptyName);
            }
        }
        let mut lists = self.write();
        let cl = lists
            .custom_lists
            .iter_mut()
            .find(|cl| cl.id == id)
            .ok_or_else(|| ListError::ListNotFound(id.to_owned()))?;
        if let Some(n) = name {
            cl.name = n.trim().to_owned();
        }
        if let Some(d) = description {
            cl.description = d.to_owned();
        }
        if let Some(c) = color {
            cl.color = c.to_owned();
        }
        if let Some(e) = emoji {
            cl.emoji = e.to_owned();
        }
        cl.updated_ms = now_ms();
        self.persist(&lists)?;
        drop(lists);
        Ok(())
    }

    pub fn set_custom_list_enabled(&self, id: &str, enabled: bool) -> Result<(), ListError> {
        let mut lists = self.write();
        let cl = lists
            .custom_lists
            .iter_mut()
            .find(|cl| cl.id == id)
            .ok_or_else(|| ListError::ListNotFound(id.to_owned()))?;
        if cl.enabled == enabled {
            drop(lists);
            return Ok(());
        }
        cl.enabled = enabled;
        cl.updated_ms = now_ms();
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.fire_on_change();
        Ok(())
    }

    pub fn add_custom_list_entry(
        &self,
        list_id: &str,
        domain: &str,
        note: Option<&str>,
    ) -> Result<(), ListError> {
        let mut lists = self.write();
        let cl = lists
            .custom_lists
            .iter_mut()
            .find(|cl| cl.id == list_id)
            .ok_or_else(|| ListError::ListNotFound(list_id.to_owned()))?;
        let which = match cl.kind {
            ListKind::Allow => Which::Allow,
            _ => Which::Block,
        };
        let normalised = which
            .parse(domain)
            .ok_or_else(|| ListError::InvalidDomain(domain.to_owned()))?;
        if cl.entries.len() >= Self::MAX_ENTRIES_PER_LIST {
            return Err(ListError::TooManyEntries(Self::MAX_ENTRIES_PER_LIST));
        }
        match cl.entries.iter_mut().find(|e| e.domain == normalised) {
            Some(existing) => {
                existing.enabled = true;
                existing.note = clean_note(note).or(existing.note.take());
            }
            None => {
                cl.entries.push(ListEntry {
                    domain: normalised,
                    note: clean_note(note),
                    enabled: true,
                });
                cl.entries.sort_by(|a, b| a.domain.cmp(&b.domain));
            }
        }
        cl.updated_ms = now_ms();
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.fire_on_change();
        Ok(())
    }

    pub fn remove_custom_list_entry(
        &self,
        list_id: &str,
        domain: &str,
    ) -> Result<(), ListError> {
        let mut lists = self.write();
        let cl = lists
            .custom_lists
            .iter_mut()
            .find(|cl| cl.id == list_id)
            .ok_or_else(|| ListError::ListNotFound(list_id.to_owned()))?;
        let which = match cl.kind {
            ListKind::Allow => Which::Allow,
            _ => Which::Block,
        };
        let normalised = which.parse(domain).unwrap_or_else(|| domain.to_owned());
        cl.entries.retain(|e| e.domain != normalised);
        cl.updated_ms = now_ms();
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.fire_on_change();
        Ok(())
    }

    pub fn set_custom_list_entry_enabled(
        &self,
        list_id: &str,
        domain: &str,
        enabled: bool,
    ) -> Result<(), ListError> {
        let mut lists = self.write();
        let cl = lists
            .custom_lists
            .iter_mut()
            .find(|cl| cl.id == list_id)
            .ok_or_else(|| ListError::ListNotFound(list_id.to_owned()))?;
        let which = match cl.kind {
            ListKind::Allow => Which::Allow,
            _ => Which::Block,
        };
        let normalised = which.parse(domain).unwrap_or_else(|| domain.to_owned());
        let entry = cl
            .entries
            .iter_mut()
            .find(|e| e.domain == normalised)
            .ok_or_else(|| ListError::InvalidDomain(domain.to_owned()))?;
        if entry.enabled == enabled {
            drop(lists);
            return Ok(());
        }
        entry.enabled = enabled;
        cl.updated_ms = now_ms();
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.fire_on_change();
        Ok(())
    }

    pub fn set_custom_list_entry_note(
        &self,
        list_id: &str,
        domain: &str,
        note: Option<&str>,
    ) -> Result<(), ListError> {
        let mut lists = self.write();
        let cl = lists
            .custom_lists
            .iter_mut()
            .find(|cl| cl.id == list_id)
            .ok_or_else(|| ListError::ListNotFound(list_id.to_owned()))?;
        let which = match cl.kind {
            ListKind::Allow => Which::Allow,
            _ => Which::Block,
        };
        let normalised = which.parse(domain).unwrap_or_else(|| domain.to_owned());
        let entry = cl
            .entries
            .iter_mut()
            .find(|e| e.domain == normalised)
            .ok_or_else(|| ListError::InvalidDomain(domain.to_owned()))?;
        entry.note = clean_note(note);
        cl.updated_ms = now_ms();
        self.persist(&lists)?;
        // No rebuild: notes don't affect blocking.
        drop(lists);
        Ok(())
    }

    /// Export a custom list as a `.justlist` JSON file.
    pub fn export_custom_list(&self, id: &str) -> Result<JustListFile, ListError> {
        let lists = self.read();
        let cl = lists
            .custom_lists
            .iter()
            .find(|cl| cl.id == id)
            .ok_or_else(|| ListError::ListNotFound(id.to_owned()))?;
        Ok(JustListFile {
            justlist: 1,
            name: cl.name.clone(),
            description: cl.description.clone(),
            author: cl.author.clone(),
            kind: cl.kind,
            color: cl.color.clone(),
            emoji: cl.emoji.clone(),
            version: cl.source_version.unwrap_or(1),
            created: {
                let secs = cl.created_ms / 1000;
                let days = secs / 86400;
                // 1970-01-01 as base
                let (y, m, d) = days_to_ymd(days);
                format!("{y:04}-{m:02}-{d:02}")
            },
            entries: cl
                .entries
                .iter()
                .map(|e| JustListEntry {
                    domain: e.domain.clone(),
                    note: e.note.clone(),
                })
                .collect(),
        })
    }

    /// Import a `.justlist` file as a new custom list (copy mode).
    pub fn import_custom_list(
        &self,
        file: &JustListFile,
        source_url: Option<&str>,
    ) -> Result<CustomList, ListError> {
        if file.name.trim().is_empty() {
            return Err(ListError::EmptyName);
        }
        let mut lists = self.write();
        if lists.custom_lists.len() >= Self::MAX_CUSTOM_LISTS {
            return Err(ListError::TooManyLists(Self::MAX_CUSTOM_LISTS));
        }
        let which = match file.kind {
            ListKind::Allow => Which::Allow,
            _ => Which::Block,
        };
        if file.entries.len() > Self::MAX_ENTRIES_PER_LIST {
            return Err(ListError::TooManyEntries(Self::MAX_ENTRIES_PER_LIST));
        }
        let entries: Vec<ListEntry> = file
            .entries
            .iter()
            .filter_map(|e| {
                let domain = which.parse(&e.domain)?;
                Some(ListEntry {
                    domain,
                    note: clean_note(e.note.as_deref()),
                    enabled: true,
                })
            })
            .collect();
        let cl = CustomList {
            id: format!("custom:{}", uuid_v4()),
            name: file.name.trim().to_owned(),
            description: file.description.clone(),
            author: file.author.clone(),
            kind: file.kind,
            color: file.color.clone(),
            emoji: file.emoji.clone(),
            entries,
            enabled: true,
            created_ms: now_ms(),
            updated_ms: now_ms(),
            source_version: Some(file.version),
            source_url: source_url.map(str::to_owned),
        };
        let out = cl.clone();
        lists.custom_lists.push(cl);
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.fire_on_change();
        Ok(out)
    }

    // ── Custom List Subscribe + Refresh ─────────────────────────────

    /// Subscribe to a `.justlist` URL: download, parse, create as custom list.
    /// Blocking (network I/O).
    pub fn subscribe_custom_list(&self, url: &str) -> Result<CustomList, ListError> {
        let content = download_justlist(url)?;
        let file: JustListFile = serde_json::from_slice(&content)
            .map_err(|e| ListError::InvalidJustList(e.to_string()))?;
        self.import_custom_list(&file, Some(url))
    }

    /// Refresh a subscribed custom list from its source URL. Blocking.
    /// Merge strategy: new domains added, absent domains removed unless
    /// the user edited them locally (disabled or note set).
    pub fn refresh_custom_list(&self, id: &str) -> Result<CustomListRefreshResult, ListError> {
        let url = {
            let lists = self.read();
            let cl = lists
                .custom_lists
                .iter()
                .find(|cl| cl.id == id)
                .ok_or_else(|| ListError::ListNotFound(id.to_owned()))?;
            cl.source_url
                .clone()
                .ok_or_else(|| ListError::NotSubscribed(id.to_owned()))?
        };
        let content = download_justlist(&url)?;
        let file: JustListFile = serde_json::from_slice(&content)
            .map_err(|e| ListError::InvalidJustList(e.to_string()))?;
        self.apply_custom_list_refresh(id, &file)
    }

    /// Refresh from already-downloaded content (for testing or pre-fetched data).
    pub fn refresh_custom_list_from_bytes(
        &self,
        id: &str,
        content: &[u8],
    ) -> Result<CustomListRefreshResult, ListError> {
        let file: JustListFile = serde_json::from_slice(content)
            .map_err(|e| ListError::InvalidJustList(e.to_string()))?;
        self.apply_custom_list_refresh(id, &file)
    }

    fn apply_custom_list_refresh(
        &self,
        id: &str,
        file: &JustListFile,
    ) -> Result<CustomListRefreshResult, ListError> {
        let mut lists = self.write();
        let cl = lists
            .custom_lists
            .iter_mut()
            .find(|cl| cl.id == id)
            .ok_or_else(|| ListError::ListNotFound(id.to_owned()))?;

        let which = match cl.kind {
            ListKind::Allow => Which::Allow,
            _ => Which::Block,
        };

        // Build set of incoming domains (normalised).
        let incoming: std::collections::HashSet<String> = file
            .entries
            .iter()
            .filter_map(|e| which.parse(&e.domain))
            .collect();

        // Incoming notes for new entries.
        let incoming_notes: std::collections::HashMap<String, Option<String>> = file
            .entries
            .iter()
            .filter_map(|e| {
                let d = which.parse(&e.domain)?;
                Some((d, clean_note(e.note.as_deref())))
            })
            .collect();

        let mut added = 0usize;
        let mut removed = 0usize;
        let mut kept_local = 0usize;

        // Remove entries absent from source, unless locally modified.
        cl.entries.retain(|entry| {
            if incoming.contains(&entry.domain) {
                return true;
            }
            // Locally modified: keep it.
            if !entry.enabled || entry.note.is_some() {
                kept_local += 1;
                return true;
            }
            removed += 1;
            false
        });

        // Add new entries not yet present locally.
        let existing: std::collections::HashSet<String> =
            cl.entries.iter().map(|e| e.domain.clone()).collect();
        for domain in &incoming {
            if !existing.contains(domain.as_str()) {
                cl.entries.push(ListEntry {
                    domain: domain.clone(),
                    note: incoming_notes.get(domain).cloned().flatten(),
                    enabled: true,
                });
                added += 1;
            }
        }
        cl.entries.sort_by(|a, b| a.domain.cmp(&b.domain));

        cl.source_version = Some(file.version);
        cl.updated_ms = now_ms();
        self.persist(&lists)?;
        self.rebuild(&lists);
        drop(lists);
        self.fire_on_change();

        Ok(CustomListRefreshResult {
            added,
            removed,
            kept_local,
        })
    }

    /// Refresh all custom lists that have a source_url. Returns one result per
    /// list; errors are logged and collected, not propagated.
    pub fn refresh_all_custom_list_subscriptions(&self) -> Vec<(String, Result<CustomListRefreshResult, ListError>)> {
        let ids_urls: Vec<(String, String)> = {
            let lists = self.read();
            lists
                .custom_lists
                .iter()
                .filter(|cl| cl.enabled && cl.source_url.is_some())
                .map(|cl| (cl.id.clone(), cl.source_url.clone().unwrap()))
                .collect()
        };
        ids_urls
            .into_iter()
            .map(|(id, _)| {
                let result = self.refresh_custom_list(&id);
                (id, result)
            })
            .collect()
    }

    /// Fetch every enabled subscription, cache the results, record the status
    /// and rebuild the blocker. Blocking (it does network I/O), so callers on an
    /// async runtime should wrap it in `spawn_blocking`. Downloads are
    /// serialised like [`refresh_subscription`](Self::refresh_subscription)'s,
    /// so a manual refresh never runs beside a background one.
    ///
    /// Feeds are downloaded one at a time: an unchanged download leaves its cache
    /// file untouched (no re-parse). Nach allen Downloads ein Index-Neubau fuer
    /// alle geaenderten Feeds; kurz liegen alter und neuer Index im Speicher.
    pub fn refresh_all(&self) -> Vec<RefreshOutcome> {
        self.refresh_where(|_| true)
    }

    /// Refresh only the enabled feeds whose last fetch failed or that have no
    /// cache yet. Meant for a short retry interval next to the long
    /// [`refresh_all`](Self::refresh_all) cycle. Blocking, like `refresh_all`.
    pub fn refresh_failed(&self) -> Vec<RefreshOutcome> {
        self.refresh_where(|sub| sub.last_error.is_some() || !self.cache_file(&sub.id).exists())
    }

    /// Ids of enabled feeds whose last fetch failed or that have no cache yet:
    /// what [`refresh_failed`](Self::refresh_failed) would fetch. No I/O
    /// beyond a file-exists check.
    pub fn failed_feeds(&self) -> Vec<String> {
        let lists = self.read();
        lists
            .subscriptions
            .iter()
            .filter(|sub| sub.enabled && sub.kind != ListKind::Unknown)
            .filter(|sub| sub.last_error.is_some() || !self.cache_file(&sub.id).exists())
            .map(|sub| sub.id.clone())
            .collect()
    }

    fn refresh_where(&self, pick: impl Fn(&Subscription) -> bool) -> Vec<RefreshOutcome> {
        let _serialised = self.inner.fetch_lock.lock().expect("fetch lock poisoned");
        let targets: Vec<FeedTarget> = {
            let lists = self.read();
            lists
                .subscriptions
                .iter()
                .filter(|sub| sub.enabled && sub.kind != ListKind::Unknown && pick(sub))
                .map(FeedTarget::of)
                .collect()
        };
        let mut changed = false;
        let outcomes = targets
            .iter()
            .map(|target| {
                let (outcome, feed_changed) = self.refresh_target(target, false);
                changed |= feed_changed;
                outcome
            })
            .collect();
        // Ein Neubau fuer alle geaenderten Feeds.
        if changed {
            {
                let lists = self.read();
                self.rebuild(&lists);
            }
            self.fire_on_change();
        }
        outcomes
    }

    /// Fetch one enabled subscription by id, cache it, record its status and
    /// rebuild, then fire the change so the blocker and the phishing detector pick
    /// it up. Used right after a feed is enabled so it takes effect at once instead
    /// of waiting for the twelve-hour refresh. Blocking (network I/O), so an async
    /// caller wraps it in `spawn_blocking`. Returns `None` if the id is unknown or
    /// the feed is disabled.
    ///
    /// Downloads are serialised: toggling several presets at once fires one
    /// fetch each, and holding several full feed bodies in memory at the same
    /// time is exactly the spike that pushes a small box over its limit.
    pub fn refresh_subscription(&self, id: &str) -> Option<RefreshOutcome> {
        let _serialised = self.inner.fetch_lock.lock().expect("fetch lock poisoned");
        let target = {
            let lists = self.read();
            let sub = lists
                .subscriptions
                .iter()
                .find(|sub| sub.id == id && sub.enabled && sub.kind != ListKind::Unknown)?;
            FeedTarget::of(sub)
        };
        Some(self.refresh_target(&target, true).0)
    }

    /// Fetch one feed, record its status and, when the cache changed, rebuild
    /// and fire the change. Caller holds the fetch lock.
    /// `publish`: bei Aenderung sofort neu bauen und melden; sonst nur Cache und
    /// Status, der Aufrufer baut einmal fuer alle.
    fn refresh_target(&self, target: &FeedTarget, publish: bool) -> (RefreshOutcome, bool) {
        let started = std::time::Instant::now();
        let result = self.fetch_feed(target);
        let took_ms = started.elapsed().as_millis() as u64;
        let changed = matches!(result, Ok((_, true)));

        let now = now_ms();
        {
            let mut lists = self.write();
            if let Some(sub) = lists.subscriptions.iter_mut().find(|s| s.id == target.id) {
                sub.last_fetched_ms = Some(now);
                match &result {
                    Ok((count, _)) => {
                        sub.last_count = Some(*count);
                        sub.last_error = None;
                    }
                    Err(error) => sub.last_error = Some(error.clone()),
                }
            }
            let _ = self.persist(&lists);
            if changed && publish {
                self.rebuild(&lists);
            }
        }
        if changed && publish {
            self.fire_on_change();
        }

        let (count, error) = match result {
            Ok((count, _)) => (Some(count), None),
            Err(error) => (None, Some(error)),
        };
        let outcome = RefreshOutcome {
            id: target.id.clone(),
            count,
            previous: target.previous,
            duration_ms: Some(took_ms),
            error,
        };
        (outcome, changed)
    }

    /// Download a feed into a temp file next to its cache, validate it and
    /// commit it. Returns the rule count and whether the cache file changed.
    /// An empty or sharply shrunk download keeps the old cache and errors.
    fn fetch_feed(&self, target: &FeedTarget) -> Result<(usize, bool), String> {
        std::fs::create_dir_all(&self.inner.cache_dir).map_err(|e| e.to_string())?;
        let path = self.cache_file(&target.id);
        let tmp = path.with_extension("txt.tmp");
        let has_cache = path.exists();

        let urls: Vec<&str> = std::iter::once(target.url.as_str())
            .chain(target.mirrors.iter().map(|s| s.as_str()))
            .collect();

        let mut last_err = String::new();
        for url in &urls {
            let result = download_to(url, &tmp, target.kind).and_then(|fr| {
                check_feed_count(fr.rules, fr.lines, target.previous, has_cache)?;
                Ok(fr.rules)
            });
            match result {
                Ok(count) => return commit_cache(&tmp, &path).map(|changed| (count, changed)),
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    eprintln!("Feed {}: {} fehlgeschlagen, versuche naechsten Mirror", target.id, url);
                    last_err = e;
                }
            }
        }
        Err(last_err)
    }

    /// Push the current lists into the live blocker. Allow-Set und Block-Feeds
    /// kommen aus den Caches (FeedIndex, merged sets). The block side stays one named source per list —
    /// the user's manual list first, then each enabled block subscription under
    /// its own name — so a block can report the exact list that caught the
    /// query.
    fn rebuild(&self, lists: &UserLists) {
        let allow = self.merged_allow(lists);

        let mut sources: Vec<BlockSource> = Vec::new();
        // The user's own manual block list comes first, so an overlapping name is
        // attributed to them rather than to a feed.
        let mut own = DomainSet::new();
        for entry in active(&lists.block) {
            own.add_rules(&entry.domain);
        }
        if !own.is_empty() {
            sources.push(BlockSource {
                category: BlockCategory::Custom,
                label: "Eigene Blockliste".to_owned(),
                key: OWN_BLOCK_KEY.into(),
                set: Arc::new(own),
                rules: Arc::new(justdns_filter::RuleSet::new()),
            });
        }

        // Custom block lists: each is its own BlockSource.
        for cl in &lists.custom_lists {
            if !cl.enabled || cl.kind != ListKind::Block {
                continue;
            }
            let mut set = DomainSet::new();
            for entry in active(&cl.entries) {
                set.add_rules(&entry.domain);
            }
            if !set.is_empty() {
                sources.push(BlockSource {
                    category: BlockCategory::Custom,
                    label: cl.name.clone(),
                    key: cl.id.as_str().into(),
                    set: Arc::new(set),
                    rules: Arc::new(justdns_filter::RuleSet::new()),
                });
            }
        }

        let feed_sets = self.block_feed_sets(lists);
        // Derselbe Zwischenspeicher wie in resolved(): die Cache-Datei wird je
        // Rebuild einmal geparst, nicht je Aufrufer.
        let feed_rules = self.block_feed_rules(&feed_sets);
        let no_rules: Arc<justdns_filter::RuleSet> = Arc::new(justdns_filter::RuleSet::new());
        for sub in &lists.subscriptions {
            if !sub.enabled || sub.kind != ListKind::Block {
                continue;
            }
            if let Some(set) = feed_sets.get(&sub.id).cloned() {
                let rs = feed_rules
                    .get(&sub.id)
                    .map_or_else(|| Arc::clone(&no_rules), Arc::clone);
                sources.push(BlockSource {
                    category: BlockCategory::Custom,
                    label: sub.name.clone(),
                    key: sub.id.as_str().into(),
                    set,
                    rules: rs,
                });
            }
        }

        self.inner.blocker.set_allow(allow);
        self.inner.blocker.set_block_sources(sources);
    }

    fn persist(&self, lists: &UserLists) -> Result<(), ListError> {
        write_atomic(&self.inner.path, lists)
    }

    fn cache_file(&self, id: &str) -> PathBuf {
        self.inner.cache_dir.join(format!("{id}.txt"))
    }

    #[cfg(test)]
    fn read_cache(&self, id: &str) -> Option<String> {
        std::fs::read_to_string(self.cache_file(id)).ok()
    }

    /// Write a cache file; identical content is left untouched. Returns
    /// whether the file changed.
    #[cfg(test)]
    fn write_cache(&self, id: &str, body: &str) -> Result<bool, String> {
        std::fs::create_dir_all(&self.inner.cache_dir).map_err(|e| e.to_string())?;
        let path = self.cache_file(id);
        let tmp = path.with_extension("txt.tmp");
        std::fs::write(&tmp, body).map_err(|e| e.to_string())?;
        commit_cache(&tmp, &path)
    }

    fn remove_cache(&self, id: &str) {
        let _ = std::fs::remove_file(self.cache_file(id));
    }
}

/// What a refresh needs of one subscription, copied out of the lock.
struct FeedTarget {
    id: String,
    url: String,
    mirrors: Vec<String>,
    kind: ListKind,
    previous: Option<usize>,
}

impl FeedTarget {
    fn of(sub: &Subscription) -> Self {
        let mirrors = sub.preset.as_deref()
            .and_then(crate::presets::preset)
            .map(|p| p.mirrors.iter().map(|s| s.to_string()).collect())
            .unwrap_or_default();
        Self {
            id: sub.id.clone(),
            url: sub.url.clone(),
            mirrors,
            kind: sub.kind,
            previous: sub.last_count,
        }
    }
}

/// Reject a download that yields no rules or shrank sharply against a cached
/// previous version: an error page or truncated feed must not replace a good
/// list.
fn check_feed_count(count: usize, lines: usize, previous: Option<usize>, has_cache: bool) -> Result<(), String> {
    if count == 0 {
        let base = format!("Liste geladen ({lines} Zeilen), aber keine Regeln erkannt");
        return Err(if has_cache {
            format!("{base}; vorherige Liste beibehalten")
        } else {
            base
        });
    }
    if let Some(previous) = previous {
        if has_cache && previous > SHRINK_GUARD_FLOOR && count.saturating_mul(10) < previous {
            return Err(format!(
                "feed shrank from {previous} to {count} rules; previous list kept"
            ));
        }
    }
    Ok(())
}

/// Move `tmp` over `path` unless both hold the same bytes, so an unchanged
/// feed keeps its stamp and is not parsed again. Returns whether `path`
/// changed.
fn commit_cache(tmp: &Path, path: &Path) -> Result<bool, String> {
    if files_equal(tmp, path) {
        let _ = std::fs::remove_file(tmp);
        return Ok(false);
    }
    std::fs::rename(tmp, path).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Byte-compare two files in chunks. Any read error counts as different.
fn files_equal(a: &Path, b: &Path) -> bool {
    let (Ok(meta_a), Ok(meta_b)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
        return false;
    };
    if meta_a.len() != meta_b.len() {
        return false;
    }
    let (Ok(file_a), Ok(file_b)) = (std::fs::File::open(a), std::fs::File::open(b)) else {
        return false;
    };
    let mut reader_a = io::BufReader::with_capacity(64 * 1024, file_a);
    let mut reader_b = io::BufReader::with_capacity(64 * 1024, file_b);
    loop {
        let (Ok(chunk_a), Ok(chunk_b)) = (reader_a.fill_buf(), reader_b.fill_buf()) else {
            return false;
        };
        if chunk_a.is_empty() || chunk_b.is_empty() {
            return chunk_a.is_empty() && chunk_b.is_empty();
        }
        let n = chunk_a.len().min(chunk_b.len());
        if chunk_a[..n] != chunk_b[..n] {
            return false;
        }
        reader_a.consume(n);
        reader_b.consume(n);
    }
}

/// Which manual bucket an edit touches.
#[derive(Clone, Copy)]
enum Which {
    Allow,
    Block,
}

impl Which {
    /// Eintrag normalisieren; Freigaben verstehen auch `@@||x^` und URLs.
    fn parse(self, domain: &str) -> Option<String> {
        match self {
            Which::Allow => justdns_filter::parse_allow_rule(domain),
            Which::Block => parse_rule(domain),
        }
    }

    fn opposite(self) -> Self {
        match self {
            Which::Allow => Which::Block,
            Which::Block => Which::Allow,
        }
    }

    fn bucket_mut(self, lists: &mut UserLists) -> &mut Vec<ListEntry> {
        match self {
            Which::Allow => &mut lists.allow,
            Which::Block => &mut lists.block,
        }
    }
}

/// Ob ein gespeicherter Eintrag heute noch einen Namen in die Menge legt.
/// Spiegelt genau, was [`ListStore::rebuild`] mit dem Eintrag macht.
fn has_effect(domain: &str, which: Which) -> bool {
    let mut set = DomainSet::new();
    match which {
        Which::Allow => set.add_allow_rule(domain),
        Which::Block => set.add_rules(domain),
    }
    !set.is_empty()
}

/// Zwei Notizen zu einer zusammenfassen, damit beim Zusammenlegen doppelter
/// Namen kein Text verschwindet.
fn merge_notes(first: Option<String>, second: Option<String>) -> Option<String> {
    match (first, second) {
        (Some(a), Some(b)) if a == b => clean_note(Some(&a)),
        (Some(a), Some(b)) => clean_note(Some(&format!("{a}; {b}"))),
        (Some(a), None) => clean_note(Some(&a)),
        (None, Some(b)) => clean_note(Some(&b)),
        (None, None) => None,
    }
}

/// Einen Eimer normalisieren und doppelte Namen zusammenlegen. Ein Eintrag, den
/// die heutige Normalisierung nicht mehr liest, bleibt unveraendert stehen; die
/// Oberflaeche kennzeichnet ihn als wirkungslos.
fn clean_bucket(entries: Vec<ListEntry>, which: Which) -> Vec<ListEntry> {
    let mut out: Vec<ListEntry> = Vec::with_capacity(entries.len());
    for entry in entries {
        let normalised = which.parse(&entry.domain);
        let key = normalised.clone().unwrap_or_else(|| entry.domain.clone());
        let clean = ListEntry {
            domain: normalised.unwrap_or(entry.domain),
            note: clean_note(entry.note.as_deref()),
            enabled: entry.enabled,
        };
        match out.iter_mut().find(|kept| kept.domain == key) {
            Some(kept) => {
                // Wirkung nie kippen: aktiv bleibt aktiv, Notizen bleiben beide.
                kept.enabled = kept.enabled || clean.enabled;
                kept.note = merge_notes(kept.note.take(), clean.note);
            }
            None => out.push(clean),
        }
    }
    out.sort_by(|a, b| a.domain.cmp(&b.domain));
    out
}

/// Die gespeicherten Listen normalisieren: beide Eimer durch [`clean_bucket`].
/// Abos bleiben unangetastet.
fn clean_lists(lists: UserLists) -> UserLists {
    UserLists {
        allow: clean_bucket(lists.allow, Which::Allow),
        block: clean_bucket(lists.block, Which::Block),
        subscriptions: lists.subscriptions,
        custom_lists: lists.custom_lists.into_iter().map(|mut cl| {
            let which = match cl.kind {
                ListKind::Allow => Which::Allow,
                _ => Which::Block,
            };
            cl.entries = clean_bucket(cl.entries, which);
            cl
        }).collect(),
        migrated: lists.migrated,
        migration_notice_dismissed: lists.migration_notice_dismissed,
    }
}

/// Only the active entries of a bucket; a switched-off entry stays stored but
/// never reaches a merged set.
fn active(entries: &[ListEntry]) -> impl Iterator<Item = &ListEntry> {
    entries.iter().filter(|entry| entry.enabled)
}

/// Longest note we keep, in characters, so a stored note cannot grow without
/// bound. The dashboard caps its input to match.
const MAX_NOTE_LEN: usize = 200;

/// Normalise a note: trim it, drop an empty one, and cap its length.
fn clean_note(note: Option<&str>) -> Option<String> {
    note.map(str::trim)
        .filter(|note| !note.is_empty())
        .map(|note| note.chars().take(MAX_NOTE_LEN).collect())
}

/// Hash the inputs of a merged set — the user's entry domains (notes never
/// change what is matched) plus the `(id, stamp)` pairs of its feeds — into the
/// merge cache's key. Order-sensitive, but the inputs are always assembled in
/// subscription order, so the same inputs hash the same.
fn merge_key(entries: &[ListEntry], feeds: &[(String, Stamp)]) -> u64 {
    merge_allow_key(entries, feeds, &[])
}

fn merge_allow_key(entries: &[ListEntry], feeds: &[(String, Stamp)], upstream: &[String]) -> u64 {
    merge_allow_key_ext(entries, &[], feeds, upstream)
}

fn merge_allow_key_ext(
    entries: &[ListEntry],
    custom_entries: &[&ListEntry],
    feeds: &[(String, Stamp)],
    upstream: &[String],
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for entry in entries {
        entry.domain.hash(&mut hasher);
        entry.enabled.hash(&mut hasher);
    }
    for entry in custom_entries {
        entry.domain.hash(&mut hasher);
        entry.enabled.hash(&mut hasher);
    }
    for (id, stamp) in feeds {
        id.hash(&mut hasher);
        stamp.mtime_ms.hash(&mut hasher);
        stamp.len.hash(&mut hasher);
    }
    for host in upstream {
        host.hash(&mut hasher);
    }
    hasher.finish()
}

/// The cached merged set under `key`, when the cache holds that key. The lock
/// is released before the caller builds a fresh set, so building never blocks
/// other readers against a stale copy.
fn take_cached<T>(slot: &Mutex<Option<(u64, Arc<T>)>>, key: u64) -> Option<Arc<T>> {
    let cache = slot.lock().expect("merge cache poisoned");
    cache
        .as_ref()
        .filter(|(cached_key, _)| *cached_key == key)
        .map(|(_, set)| Arc::clone(set))
}

/// Store a freshly built merged set under `key` and hand it out.
fn store_cached<T>(slot: &Mutex<Option<(u64, Arc<T>)>>, key: u64, set: T) -> Arc<T> {
    let set = Arc::new(set);
    *slot.lock().expect("merge cache poisoned") = Some((key, Arc::clone(&set)));
    set
}

/// Parse a feed file into a set line-by-line, so the file's full text is never
/// held in memory next to the set it fills. A missing file yields an empty set.
fn stream_into(set: &mut DomainSet, path: &Path) {
    let Ok(file) = std::fs::File::open(path) else {
        return;
    };
    for line in std::io::BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        set.add_rule(&line);
    }
}

/// Wie [`stream_into`], fuer Freigabe-Feeds (`@@||x^` usw.).
fn stream_allow_into(set: &mut DomainSet, path: &Path) {
    let Ok(file) = std::fs::File::open(path) else {
        return;
    };
    for line in std::io::BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        set.add_allow_rule(&line);
    }
}

/// Parse a feed file into a fresh set, the streaming way. `None` when the file
/// does not exist.
fn stream_domain_set(path: &Path) -> Option<DomainSet> {
    let file = std::fs::File::open(path).ok()?;
    let mut set = DomainSet::new();
    for line in std::io::BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        set.add_rule(&line);
    }
    set.shrink_to_fit();
    Some(set)
}

fn stream_rule_set(path: &Path) -> justdns_filter::RuleSet {
    // Zeilenweise wie stream_domain_set: die NRD-Feeds sind einige zehn MB,
    // die ganze Datei am Stueck waere auf einer kleinen Box ein Ausschlag.
    let mut set = justdns_filter::RuleSet::new();
    let Ok(file) = std::fs::File::open(path) else {
        return set;
    };
    for line in std::io::BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        if let Some(rule) = justdns_filter::parse_line_extended(&line) {
            set.push(rule);
        }
    }
    set
}

/// Whether a feed line is a usable rule for `kind`: an IPv4 address or range
/// for an IP feed (mirrors the filter crate's IP parser), else a domain rule.
fn is_feed_rule(line: &str, kind: ListKind) -> bool {
    if kind == ListKind::Allow {
        return justdns_filter::parse_allow_rule(line).is_some();
    }
    if kind == ListKind::Block {
        // Zeilen mit Optionen wertet der RuleSet des Abos aus. Ungezaehlt haelt
        // die Pruefung eine Liste im AdGuard-Format fuer leer und verwirft sie.
        // Nur echte Sperren: eine reine Allowliste darf als Blockliste weiter
        // als leer gelten, sonst faellt diese Schutzpruefung weg.
        return parse_rule(line).is_some()
            || justdns_filter::parse_line_extended(line).is_some_and(|r| !r.exception);
    }
    if kind != ListKind::BlockIp {
        return parse_rule(line).is_some();
    }
    let line = line.trim();
    if line.is_empty() || line.starts_with(['#', ';', '!']) {
        return false;
    }
    let Some(token) = line.split_whitespace().next() else {
        return false;
    };
    match token.split_once('/') {
        Some((addr, prefix)) => {
            addr.parse::<std::net::Ipv4Addr>().is_ok()
                && prefix.parse::<u8>().is_ok_and(|prefix| prefix <= 32)
        }
        None => token.parse::<std::net::Ipv4Addr>().is_ok(),
    }
}

/// Open `url` for reading. Public URLs use the strict agent that blocks
/// loopback/private on every hop (redirect, DNS rebind). Private URLs
/// (admin LAN mirrors) use the permissive agent.
fn open_feed(url: &str) -> Result<ureq::BodyReader<'static>, String> {
    let agent = if justdns_netguard::host_is_ssrf_target(url) {
        if justdns_netguard::host_is_disallowed(url) {
            return Err(
                "feed URL points at a link-local/metadata address and is not allowed".to_owned(),
            );
        }
        justdns_netguard::guarded_agent(FETCH_TIMEOUT)
    } else {
        justdns_netguard::guarded_agent_strict(FETCH_TIMEOUT)
    };
    let response = agent
        .get(url)
        .call()
        .map_err(|error| classify_fetch_error(&error, url))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {} bei {url}", status.as_u16()));
    }
    Ok(response.into_body().into_reader())
}

fn classify_fetch_error(error: &ureq::Error, url: &str) -> String {
    match error {
        ureq::Error::Timeout(kind) => {
            format!("Zeitüberschreitung ({kind:?}) bei {url}")
        }
        ureq::Error::HostNotFound => {
            format!("DNS-Fehler: Host nicht gefunden fuer {url}")
        }
        ureq::Error::RedirectFailed => {
            format!("Redirect fehlgeschlagen bei {url}")
        }
        ureq::Error::Io(io_err) => {
            let msg = io_err.to_string();
            if msg.contains("tls") || msg.contains("certificate") || msg.contains("ssl") || msg.contains("Certificate") {
                format!("TLS-Fehler: {msg}")
            } else {
                format!("Verbindungsfehler: {msg}")
            }
        }
        other => format!("{other} bei {url}"),
    }
}

/// Feed `reader` to `on_line` one line at a time (line ending kept), invalid
/// UTF-8 replaced per line.
fn stream_lines(
    reader: impl Read,
    mut on_line: impl FnMut(&str) -> io::Result<()>,
) -> Result<(), String> {
    const MAX_LINE: usize = 1_048_576; // 1 MB
    const MAX_TOTAL: u64 = 256 * 1024 * 1024; // 256 MB
    let mut reader = io::BufReader::new(reader.take(MAX_TOTAL));
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let n = reader
            .read_until(b'\n', &mut buf)
            .map_err(|error| error.to_string())?;
        if n == 0 {
            return Ok(());
        }
        if buf.len() > MAX_LINE {
            buf.truncate(MAX_LINE);
        }
        on_line(&String::from_utf8_lossy(&buf)).map_err(|error| error.to_string())?;
    }
}

/// Download `url` into `tmp` line by line, counting usable rules for `kind`.
/// The body is never held in memory whole.
struct FeedResult {
    rules: usize,
    lines: usize,
}

fn download_to(url: &str, tmp: &Path, kind: ListKind) -> Result<FeedResult, String> {
    let reader = open_feed(url)?;
    write_feed(reader, tmp, kind)
}

/// Download a `.justlist` URL into memory (JSON, max 2 MiB).
fn download_justlist(url: &str) -> Result<Vec<u8>, ListError> {
    if justdns_netguard::host_is_disallowed(url) {
        return Err(ListError::Fetch(
            "URL points at a link-local/metadata address".to_owned(),
        ));
    }
    let response = justdns_netguard::guarded_agent(FETCH_TIMEOUT)
        .get(url)
        .call()
        .map_err(|e| ListError::Fetch(e.to_string()))?;
    if !response.status().is_success() {
        return Err(ListError::Fetch(format!(
            "HTTP {}",
            response.status().as_u16()
        )));
    }
    const MAX_BODY: u64 = 2 * 1024 * 1024;
    let mut buf = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_BODY)
        .read_to_end(&mut buf)
        .map_err(|e| ListError::Fetch(e.to_string()))?;
    Ok(buf)
}

fn write_feed(reader: impl Read, tmp: &Path, kind: ListKind) -> Result<FeedResult, String> {
    use std::io::Write;
    let file = std::fs::File::create(tmp).map_err(|e| e.to_string())?;
    let mut out = io::BufWriter::new(file);
    let mut rules = 0usize;
    let mut lines = 0usize;
    stream_lines(reader, |line| {
        lines += 1;
        if is_feed_rule(line, kind) {
            rules += 1;
        }
        out.write_all(line.as_bytes())
    })?;
    out.flush().map_err(|e| e.to_string())?;
    Ok(FeedResult { rules, lines })
}

/// A short, collision-resistant id for a hand-added subscription.
fn uuid_v4() -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    now_nanos().hash(&mut h);
    std::thread::current().id().hash(&mut h);
    let a = h.finish();
    // Second round for more entropy.
    a.hash(&mut h);
    let b = h.finish();
    format!("{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (a >> 32) as u32,
        (a >> 16) as u16,
        (a as u16 & 0x0fff) | 0x4000,
        (b >> 48) as u16 & 0x3fff | 0x8000,
        b & 0xffffffffffff,
    )
}

fn gen_id(url: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut hasher);
    now_nanos().hash(&mut hasher);
    format!("url-{:016x}", hasher.finish())
}

fn days_to_ymd(days: u64) -> (u64, u64, u64) {
    // Civil calendar from day count since 1970-01-01.
    let z = days + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Write `lists` to `path` as pretty JSON, atomically: a sibling temp file is
/// written, flushed to disk, then renamed over the target, so a crash leaves
/// either the old or the new state — never a half-written one.
fn write_atomic(path: &Path, lists: &UserLists) -> Result<(), ListError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|source| ListError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
    }
    let json = serde_json::to_vec_pretty(lists).map_err(|source| ListError::Parse {
        path: path.to_path_buf(),
        source,
    })?;
    let tmp = path.with_extension("json.tmp");
    write_and_sync(&tmp, &json).map_err(|source| ListError::Io {
        path: tmp.clone(),
        source,
    })?;
    std::fs::rename(&tmp, path).map_err(|source| ListError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(())
}

/// Write `bytes` to `path` and flush to disk, leaving the rename to the caller.
fn write_and_sync(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A store backed by a fresh temp dir, with its own empty blocker.
    /// Ein Abo, das vor dem Umzug der Quelle angelegt wurde, zeigt noch auf die
    /// alte Adresse. Beim Laden muss es die Adresse aus dem Katalog bekommen,
    /// sonst laeuft es dauerhaft ins Leere.
    #[test]
    fn a_preset_subscription_follows_the_catalogue_url() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lists.json");
        let old = "https://raw.githubusercontent.com/hagezi/dns-blocklists/main/wildcard/light-onlydomains.txt";
        std::fs::write(
            &path,
            format!(
                r#"{{"allow":[],"block":[],"migrated":true,"subscriptions":[{{"id":"preset-hagezi-light","name":"Hagezi Light","url":"{old}","kind":"block","enabled":true,"preset":"hagezi-light","lastError":"http status: 404 bei {old}"}}]}}"#
            ),
        )
        .unwrap();

        let store = ListStore::load(
            path.clone(),
            dir.path().join("cache"),
            Arc::new(Blocker::new()),
        )
        .unwrap();

        let lists = store.snapshot();
        let sub = &lists.subscriptions[0];
        assert_eq!(sub.url, preset("hagezi-light").unwrap().url);
        // Der alte Fehler galt der alten Adresse.
        assert_eq!(sub.last_error, None);

        // Die Korrektur steht auch in der Datei, nicht nur im Speicher.
        let on_disk = std::fs::read_to_string(&path).unwrap();
        assert!(on_disk.contains(preset("hagezi-light").unwrap().url));
        assert!(!on_disk.contains(old));
    }

    /// Ein selbst angelegtes Abo ohne Preset bleibt unangetastet.
    #[test]
    fn a_plain_subscription_keeps_its_url() {
        let (_dir, store, _blocker) = store();
        let id = store
            .add_subscription(
                "Eigenes Abo",
                "https://example.invalid/liste.txt",
                ListKind::Block,
            )
            .unwrap();
        let lists = store.snapshot();
        let sub = lists
            .subscriptions
            .iter()
            .find(|s| s.id == id)
            .expect("Abo da");
        assert_eq!(sub.url, "https://example.invalid/liste.txt");
        assert_eq!(sub.preset, None);
    }

    /// Ein Preset, das es im Katalog nicht mehr gibt, darf das Laden nicht
    /// stoeren und behaelt seine Adresse.
    #[test]
    fn an_unknown_preset_key_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lists.json");
        std::fs::write(
            &path,
            r#"{"allow":[],"block":[],"migrated":true,"subscriptions":[{"id":"preset-weg","name":"Weg","url":"https://example.invalid/weg.txt","kind":"block","enabled":true,"preset":"gibt-es-nicht"}]}"#,
        )
        .unwrap();

        let store = ListStore::load(path, dir.path().join("cache"), Arc::new(Blocker::new()))
            .unwrap();
        let lists = store.snapshot();
        assert_eq!(lists.subscriptions[0].url, "https://example.invalid/weg.txt");
    }

    fn store() -> (tempfile::TempDir, ListStore, Arc<Blocker>) {
        let dir = tempfile::tempdir().unwrap();
        let blocker = Arc::new(Blocker::new());
        let store = ListStore::load(
            dir.path().join("lists.json"),
            dir.path().join("cache"),
            blocker.clone(),
        )
        .unwrap();
        (dir, store, blocker)
    }

    #[test]
    fn unknown_kind_is_kept_on_save_and_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lists.json");
        let cache = dir.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("future.txt"), "future-only.test\n").unwrap();
        std::fs::write(
            &path,
            r#"{"allow":[],"block":[],"subscriptions":[
                {"id":"future","name":"Future","url":"https://example.invalid/f.txt",
                 "kind":"futurekind","enabled":true}]}"#,
        )
        .unwrap();
        let blocker = Arc::new(Blocker::new());

        let store = ListStore::load(&path, &cache, blocker.clone()).unwrap();
        assert_eq!(store.view().subscriptions[0].kind, ListKind::Unknown);
        assert!(!blocker.blocks("future-only.test"));
        assert!(store.resolved().block_feeds.is_empty());
        assert!(store.block_feed_catalog().is_empty());

        // Any edit rewrites the file; the unknown entry must survive verbatim.
        store.add_block("own.test", None).unwrap();
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["subscriptions"][0]["kind"], "futurekind");
        assert_eq!(raw["subscriptions"][0]["id"], "future");

        drop(store);
        let store = ListStore::load(&path, &cache, blocker.clone()).unwrap();
        let sub = &store.view().subscriptions[0];
        assert_eq!(sub.kind, ListKind::Unknown);
        assert_eq!(sub.raw_kind.as_deref(), Some("futurekind"));
        assert!(!blocker.blocks("future-only.test"));
        assert!(blocker.blocks("own.test"));
    }

    #[test]
    fn unknown_kind_is_rejected_from_the_api() {
        assert!(serde_json::from_str::<ListKind>("\"futurekind\"").is_err());
        let (_dir, store, _blocker) = store();
        assert!(
            store
                .add_subscription("x", "https://example.invalid/x.txt", ListKind::Unknown)
                .is_err()
        );
    }

    #[test]
    fn allow_entry_overrides_an_own_block_live() {
        let (_dir, store, blocker) = store();
        assert!(!blocker.blocks("doubleclick.net"), "ohne Liste aufgelöst");
        store.add_block("doubleclick.net", None).unwrap();
        assert!(blocker.blocks("doubleclick.net"), "blocked to start with");

        store.add_allow("doubleclick.net", None).unwrap();
        assert!(!blocker.blocks("doubleclick.net"), "allow entry wins, live");
        assert!(
            store.view().block.is_empty(),
            "block entry removed by add_allow"
        );

        store.remove_allow("doubleclick.net").unwrap();
        assert!(
            !blocker.blocks("doubleclick.net"),
            "block was already removed, domain is unblocked"
        );
    }

    #[test]
    fn block_feed_catalog_lists_block_feeds_without_resolving_domains() {
        let (_dir, store, _blocker) = store();
        let block_id = store
            .add_subscription(
                "Ads feed",
                "https://example.invalid/ads.txt",
                ListKind::Block,
            )
            .unwrap();
        // A warn feed must not appear: the catalogue is block feeds only.
        store
            .add_subscription("NRD", "https://example.invalid/nrd.txt", ListKind::Warn)
            .unwrap();

        let catalog = store.block_feed_catalog();
        assert_eq!(catalog.len(), 1, "only the block feed is listed");
        assert_eq!(catalog[0].id, block_id);
        assert_eq!(catalog[0].label, "Ads feed");
        assert!(catalog[0].enabled, "a fresh feed is on by default");

        store.set_subscription_enabled(&block_id, false).unwrap();
        assert!(
            !store.block_feed_catalog()[0].enabled,
            "the catalogue reflects the disabled flag",
        );
    }

    #[test]
    fn ip_feed_fills_the_response_ip_block_set_and_stays_out_of_the_domain_blocker() {
        let (_dir, store, _blocker) = store();
        let id = store
            .add_subscription(
                "Threat IPs",
                "https://example.invalid/threat-ips-v4.txt",
                ListKind::BlockIp,
            )
            .unwrap();
        // Seed the cache as a real fetch would, then resolve from it.
        store
            .write_cache(&id, "1.2.3.4\n10.0.0.0/8\n# comment\n")
            .unwrap();

        let resolved = store.resolved();
        assert!(resolved.ip_block.contains("1.2.3.4".parse().unwrap()));
        assert!(resolved.ip_block.contains("10.9.8.7".parse().unwrap()));
        assert!(!resolved.ip_block.contains("8.8.8.8".parse().unwrap()));

        // An IP feed is not a domain block feed and never enters the blocker.
        assert!(
            store.block_feed_catalog().is_empty(),
            "IP feeds are not listed as domain block feeds"
        );

        // Disabling it empties the response-IP set.
        store.set_subscription_enabled(&id, false).unwrap();
        assert!(store.resolved().ip_block.is_empty());
    }

    #[test]
    fn block_ip_kind_round_trips_through_serde() {
        assert_eq!(
            serde_json::to_value(ListKind::BlockIp).unwrap(),
            serde_json::Value::String("blockip".to_owned()),
        );
        let kind: ListKind = serde_json::from_str("\"blockip\"").unwrap();
        assert_eq!(kind, ListKind::BlockIp);
    }

    #[test]
    fn block_feed_is_parsed_once_and_shared_until_its_file_changes() {
        let (_dir, store, _blocker) = store();
        let id = store
            .add_subscription(
                "Ads feed",
                "https://example.invalid/ads.txt",
                ListKind::Block,
            )
            .unwrap();
        store.write_cache(&id, "ads.feed.example\n").unwrap();

        // Two resolves hand out the very same parsed set: the toggle-and-share
        // contract that keeps several simultaneous activations from re-reading
        // (and re-holding) every enabled feed.
        let first = store.resolved();
        let second = store.resolved();
        let a = first
            .block_feeds
            .iter()
            .find(|feed| feed.id == id)
            .expect("the feed resolves");
        let b = second
            .block_feeds
            .iter()
            .find(|feed| feed.id == id)
            .expect("the feed resolves");
        assert!(
            Arc::ptr_eq(&a.set, &b.set),
            "an unchanged feed file is parsed exactly once"
        );
        assert!(a.set.blocks("sub.ads.feed.example"));

        // A disabled feed no scope uses is dropped, re-enabling parses it again.
        store.set_subscription_enabled(&id, false).unwrap();
        assert!(!store.parsed(&id));
        store.set_subscription_enabled(&id, true).unwrap();
        let third = store.resolved();
        let c = third
            .block_feeds
            .iter()
            .find(|feed| feed.id == id)
            .expect("the feed is still an object");
        assert!(c.set.blocks("sub.ads.feed.example"));

        // A changed cache file (here: a longer one, so the stamp differs) is
        // re-parsed — the cache follows the download, not the toggle.
        store
            .write_cache(&id, "ads.feed.example\nother.feed.example\n")
            .unwrap();
        let fourth = store.resolved();
        let d = fourth
            .block_feeds
            .iter()
            .find(|feed| feed.id == id)
            .expect("the feed resolves");
        assert!(
            !Arc::ptr_eq(&a.set, &d.set),
            "a new download is parsed anew"
        );
        assert!(d.set.blocks("other.feed.example"));
    }

    #[test]
    fn allow_feed_and_entries_in_exception_syntax_or_as_url_take_effect() {
        let (_dir, store, blocker) = store();
        let id = store
            .add_subscription(
                "AdGuard-Ausnahmen",
                "https://example.invalid/exceptions.txt",
                ListKind::Allow,
            )
            .unwrap();
        store
            .write_cache(
                &id,
                "! Ausnahmen
@@||doubleclick.net^$important
",
            )
            .unwrap();
        store
            .add_allow("https://www.Example.com/pfad?x=1", None)
            .unwrap();
        assert!(store.resolved().allow.blocks("ad.doubleclick.net"));
        assert!(
            !blocker.blocks("doubleclick.net"),
            "allow feed in @@ syntax wins"
        );

        let view = store.view();
        assert_eq!(
            view.allow[0].domain, "www.example.com",
            "URL stored as host"
        );
        let resolved = store.resolved();
        assert!(resolved.own_allow.blocks("www.example.com"));
        assert!(
            !resolved.own_allow.blocks("doubleclick.net"),
            "Abo nicht in den eigenen Freigaben"
        );
        store.add_allow("@@||nas.home.example^", None).unwrap();
        assert!(store.resolved().allow.blocks("nas.home.example"));
        store.remove_allow("https://www.example.com/").unwrap();
        store.remove_allow("@@||nas.home.example^").unwrap();
        assert!(
            store.view().allow.is_empty(),
            "removed by the same spelling"
        );
        assert!(
            store.add_block("@@||x.example^", None).is_err(),
            "never a block"
        );
    }

    #[test]
    fn merged_sets_are_reused_until_an_input_changes() {
        let (_dir, store, _blocker) = store();
        let id = store
            .add_subscription(
                "Allow feed",
                "https://example.invalid/allow.txt",
                ListKind::Allow,
            )
            .unwrap();
        store.write_cache(&id, "allowed.example\n").unwrap();

        let first = store.resolved();
        let second = store.resolved();
        assert!(
            Arc::ptr_eq(&first.allow, &second.allow),
            "unchanged inputs reuse the merged allow set"
        );

        // A new allow entry changes an input, so the merge is rebuilt.
        store.add_allow("another.example", None).unwrap();
        let third = store.resolved();
        assert!(!Arc::ptr_eq(&first.allow, &third.allow));
        assert!(third.allow.blocks("another.example"));
        assert!(
            third.allow.blocks("allowed.example"),
            "the feed is still in"
        );

        // And then it is stable again.
        let fourth = store.resolved();
        assert!(Arc::ptr_eq(&third.allow, &fourth.allow));
    }

    #[test]
    fn refresh_subscription_is_a_noop_for_unknown_or_disabled_feeds() {
        let (_dir, store, _blocker) = store();
        // Unknown id: nothing to fetch, returns before any network work.
        assert!(store.refresh_subscription("preset-nope").is_none());
        // A disabled feed is skipped the same way.
        let id = store
            .add_subscription("warn", "https://example.invalid/nrd.txt", ListKind::Warn)
            .unwrap();
        store.set_subscription_enabled(&id, false).unwrap();
        assert!(store.refresh_subscription(&id).is_none());
    }

    #[test]
    fn custom_block_entry_is_live_and_persists() {
        let (dir, store, blocker) = store();
        store.add_block("tracker.test", None).unwrap();
        assert!(blocker.blocks("tracker.test"));
        assert!(blocker.blocks("sub.tracker.test"), "covers sub-domains");

        // Reload from the same files into a fresh blocker: the entry comes back.
        let fresh = Arc::new(Blocker::new());
        let reopened = ListStore::load(
            dir.path().join("lists.json"),
            dir.path().join("cache"),
            fresh.clone(),
        )
        .unwrap();
        assert!(fresh.blocks("tracker.test"), "persisted across reload");
        let block = reopened.view().block;
        assert_eq!(block.len(), 1);
        assert_eq!(block[0].domain, "tracker.test");
        assert_eq!(block[0].note, None);
    }

    #[test]
    fn invalid_domain_is_rejected() {
        let (_dir, store, _blocker) = store();
        assert!(matches!(
            store.add_allow("not a domain", None),
            Err(ListError::InvalidDomain(_))
        ));
        assert!(matches!(
            store.add_block("com", None), // a bare TLD is rejected by the parser
            Err(ListError::InvalidDomain(_))
        ));
    }

    #[test]
    fn entries_are_normalised_and_deduplicated() {
        let (_dir, store, _blocker) = store();
        store.add_allow("Example.COM.", None).unwrap();
        store.add_allow("example.com", None).unwrap();
        let allow = store.view().allow;
        assert_eq!(allow.len(), 1);
        assert_eq!(allow[0].domain, "example.com");
    }

    #[test]
    fn a_note_is_stored_and_survives_a_reload() {
        let (dir, store, _blocker) = store();
        store
            .add_block("tracker.test", Some("  blocks the smart-TV phone-home  "))
            .unwrap();
        let block = store.view().block;
        assert_eq!(block[0].domain, "tracker.test");
        assert_eq!(
            block[0].note.as_deref(),
            Some("blocks the smart-TV phone-home")
        );

        // Reopen the same file: the note comes back.
        let fresh = Arc::new(Blocker::new());
        let reopened = ListStore::load(
            dir.path().join("lists.json"),
            dir.path().join("cache"),
            fresh,
        )
        .unwrap();
        assert_eq!(
            reopened.view().block[0].note.as_deref(),
            Some("blocks the smart-TV phone-home")
        );
    }

    #[test]
    fn re_adding_keeps_the_note_but_set_note_can_change_or_clear_it() {
        let (_dir, store, _blocker) = store();
        store.add_allow("nas.home", Some("my own box")).unwrap();

        // Re-adding from the plain add field (no note) must not wipe the note.
        store.add_allow("nas.home", None).unwrap();
        assert_eq!(store.view().allow[0].note.as_deref(), Some("my own box"));

        // The edit action replaces the note...
        store.set_allow_note("nas.home", Some("home NAS")).unwrap();
        assert_eq!(store.view().allow[0].note.as_deref(), Some("home NAS"));

        // ...and an empty note clears it.
        store.set_allow_note("nas.home", Some("   ")).unwrap();
        assert_eq!(store.view().allow[0].note, None);
    }

    #[test]
    fn set_note_on_a_missing_entry_is_rejected() {
        let (_dir, store, _blocker) = store();
        assert!(matches!(
            store.set_block_note("nope.test", Some("x")),
            Err(ListError::InvalidDomain(_))
        ));
    }

    #[test]
    fn bare_string_entries_from_an_older_file_still_load() {
        let dir = tempfile::tempdir().unwrap();
        // A lists.json exactly as an older version wrote it: allow/block are
        // plain string arrays, with no note field anywhere.
        std::fs::write(
            dir.path().join("lists.json"),
            r#"{"allow":["nas.home"],"block":["ads.test"],"subscriptions":[],"migrated":true}"#,
        )
        .unwrap();
        let blocker = Arc::new(Blocker::new());
        let store = ListStore::load(
            dir.path().join("lists.json"),
            dir.path().join("cache"),
            blocker,
        )
        .unwrap();
        let view = store.view();
        assert_eq!(view.allow[0].domain, "nas.home");
        assert_eq!(view.allow[0].note, None);
        assert_eq!(view.block[0].domain, "ads.test");
    }

    #[test]
    fn an_older_file_loads_unchanged_and_stays_byte_identical() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lists.json");
        // Exactly what main writes: bare strings, plus one entry with a note.
        let before = r#"{"allow":["nas.home"],"block":["ads.test",{"domain":"tracker.test","note":"telemetry"}],"subscriptions":[],"migrated":true}"#;
        std::fs::write(&path, before).unwrap();
        let blocker = Arc::new(Blocker::new());
        let store = ListStore::load(&path, dir.path().join("cache"), blocker).unwrap();

        let view = store.view();
        assert!(view.allow[0].enabled, "a missing flag means active");
        assert!(view.block.iter().all(|entry| entry.enabled));

        // A write of the unchanged lists must reproduce the same bytes, so an
        // older build still reads the file after an upgrade.
        let lists = store.snapshot();
        let written = serde_json::to_string(&lists).unwrap();
        let reparsed: serde_json::Value = serde_json::from_str(&written).unwrap();
        let original: serde_json::Value = serde_json::from_str(before).unwrap();
        assert_eq!(reparsed, original, "unchanged lists round-trip verbatim");
        assert!(!written.contains("enabled"), "no flag on active entries");
    }

    #[test]
    fn a_switched_off_entry_is_an_object_and_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lists.json");
        let blocker = Arc::new(Blocker::new());
        let store = ListStore::load(&path, dir.path().join("cache"), blocker.clone()).unwrap();
        store.add_block("ads.test", None).unwrap();
        store.add_block("tracker.test", Some("telemetry")).unwrap();
        store.set_block_enabled("ads.test", false).unwrap();

        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let off = raw["block"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["domain"] == "ads.test")
            .expect("switched-off entry is an object");
        assert_eq!(off["enabled"], serde_json::json!(false));
        assert!(off.get("note").is_none(), "no note, no note field");
        // The untouched entry with a note keeps the shape older builds wrote.
        let on = raw["block"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["domain"] == "tracker.test")
            .unwrap();
        assert_eq!(on["note"], serde_json::json!("telemetry"));
        assert!(on.get("enabled").is_none(), "active entry carries no flag");

        drop(store);
        let store = ListStore::load(&path, dir.path().join("cache"), blocker).unwrap();
        let view = store.view();
        let off = view.block.iter().find(|e| e.domain == "ads.test").unwrap();
        assert!(!off.enabled, "the switch survives a reload");
    }

    #[test]
    fn an_older_build_still_reads_what_this_version_writes() {
        // The shape an older build parses: bare string or
        // `{ "domain": ..., "note": ... }`, unknown fields dropped. A
        // switched-off entry therefore reads as a plain entry there, never as a
        // parse error that would lose the whole file.
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Legacy {
            Bare(String),
            Full {
                domain: String,
                #[serde(default)]
                note: Option<String>,
            },
        }
        let lists = UserLists {
            allow: vec![ListEntry::new("nas.home")],
            block: vec![
                ListEntry {
                    domain: "ads.test".to_owned(),
                    note: None,
                    enabled: false,
                },
                ListEntry {
                    domain: "tracker.test".to_owned(),
                    note: Some("telemetry".to_owned()),
                    enabled: false,
                },
            ],
            subscriptions: Vec::new(),
            custom_lists: Vec::new(),
            migrated: false,
            migration_notice_dismissed: false,
        };
        let written = serde_json::to_string(&lists).unwrap();
        let raw: serde_json::Value = serde_json::from_str(&written).unwrap();
        for entry in raw["block"].as_array().unwrap() {
            let legacy: Legacy = serde_json::from_value(entry.clone())
                .expect("an older build parses every entry we write");
            match legacy {
                Legacy::Bare(domain) => assert!(!domain.is_empty()),
                Legacy::Full { domain, note } => {
                    assert!(!domain.is_empty());
                    let _ = note;
                }
            }
        }
        let legacy_allow: Legacy = serde_json::from_value(raw["allow"][0].clone()).unwrap();
        assert!(matches!(legacy_allow, Legacy::Bare(_)));
    }

    #[test]
    fn switching_an_entry_off_takes_it_out_of_the_live_sets() {
        let (_dir, store, blocker) = store();
        store.add_block("ads.test", None).unwrap();
        assert!(blocker.blocks("ads.test"), "blocked to start with");
        let before = store.view().block_active;

        store.set_block_enabled("ads.test", false).unwrap();
        assert!(!blocker.blocks("ads.test"), "switched off, no longer blocks");
        assert!(!blocker.blocks("sub.ads.test"), "subdomains go with it");
        let view = store.view();
        assert_eq!(view.block.len(), 1, "the entry stays listed");
        assert!(!view.block[0].enabled);
        assert!(view.block_active < before, "the count drops with it");
        assert!(
            store.resolved().own_block.is_empty(),
            "out of the resolved set too"
        );

        store.set_block_enabled("ads.test", true).unwrap();
        assert!(blocker.blocks("ads.test"), "switched back on, blocks again");
        assert_eq!(store.view().block_active, before);
    }

    #[test]
    fn a_switched_off_allow_stops_overriding_a_block() {
        let (_dir, store, blocker) = store();
        // Erst allow anlegen, dann block: block loescht allow-Eintrag.
        store.add_allow("doubleclick.net", None).unwrap();
        assert!(!blocker.blocks("doubleclick.net"), "allowed");

        // Jetzt von Hand block hinzufuegen (loescht allow).
        store.add_block("doubleclick.net", None).unwrap();
        assert!(blocker.blocks("doubleclick.net"), "block after allow cleanup");
        assert!(store.view().allow.is_empty(), "allow removed");

        // Erneut allow: loescht block.
        store.add_allow("doubleclick.net", None).unwrap();
        assert!(!blocker.blocks("doubleclick.net"), "allow wins again");
        assert!(store.view().block.is_empty(), "block removed");

        // Abschalten: Allow deaktiviert, kein Block vorhanden.
        store.set_allow_enabled("doubleclick.net", false).unwrap();
        assert_eq!(store.view().allow.len(), 1, "stays listed");
        assert!(
            store.resolved().allow.is_empty(),
            "out of the merged allow set"
        );
    }

    #[test]
    fn re_adding_a_switched_off_entry_switches_it_on() {
        let (_dir, store, blocker) = store();
        store.add_block("ads.test", Some("werbung")).unwrap();
        store.set_block_enabled("ads.test", false).unwrap();
        assert!(!blocker.blocks("ads.test"));

        store.add_block("ads.test", None).unwrap();
        let view = store.view();
        assert_eq!(view.block.len(), 1, "no duplicate");
        assert!(view.block[0].enabled);
        assert_eq!(view.block[0].note.as_deref(), Some("werbung"), "note kept");
        assert!(blocker.blocks("ads.test"));
    }

    #[test]
    fn the_switch_needs_an_existing_entry() {
        let (_dir, store, _blocker) = store();
        assert!(matches!(
            store.set_block_enabled("nope.test", false),
            Err(ListError::InvalidDomain(_))
        ));
        assert!(matches!(
            store.set_allow_enabled("nope.test", false),
            Err(ListError::InvalidDomain(_))
        ));
    }

    #[test]
    fn a_backup_restore_keeps_the_switch() {
        let (_dir, store, blocker) = store();
        store.add_block("ads.test", Some("werbung")).unwrap();
        store.add_allow("nas.home", None).unwrap();
        store.set_block_enabled("ads.test", false).unwrap();

        // A backup carries UserLists through serde, exactly as the HA sync and
        // the backup file do.
        let json = serde_json::to_string(&store.snapshot()).unwrap();
        let restored: UserLists = serde_json::from_str(&json).unwrap();
        store.replace(UserLists::default()).unwrap();
        store.replace(restored).unwrap();

        let view = store.view();
        assert!(!view.block[0].enabled, "still switched off after a restore");
        assert_eq!(view.block[0].note.as_deref(), Some("werbung"));
        assert!(view.allow[0].enabled);
        assert!(!blocker.blocks("ads.test"), "and still has no effect");
    }

    #[test]
    fn one_entry_travels_through_the_sync_shape_both_ways() {
        // The HA sync publishes each entry as its own JSON value and reads it
        // back with the same shape; both forms must survive.
        for entry in [
            ListEntry::new("nas.home"),
            ListEntry {
                domain: "ads.test".to_owned(),
                note: Some("werbung".to_owned()),
                enabled: false,
            },
        ] {
            let value = serde_json::to_value(&entry).unwrap();
            let back: ListEntry = serde_json::from_value(value).unwrap();
            assert_eq!(back, entry);
        }
        // A value written by an older node has no flag and must read as active.
        let old: ListEntry =
            serde_json::from_value(serde_json::json!({"domain":"x.test","note":"n"})).unwrap();
        assert!(old.enabled);
    }

    #[test]
    fn snapshot_and_replace_round_trip_and_rebuild_live() {
        let (_dir, store, blocker) = store();
        store.add_block("tracker.test", Some("telemetry")).unwrap();
        store.add_allow("nas.home", None).unwrap();
        let snapshot = store.snapshot();
        assert_eq!(snapshot.block.len(), 1);
        assert_eq!(snapshot.allow.len(), 1);

        // Wipe the store, then restore the snapshot: the entries and their note
        // come back, and the block takes effect on the live blocker again.
        store.replace(UserLists::default()).unwrap();
        assert!(store.view().block.is_empty());
        assert!(!blocker.blocks("tracker.test"), "cleared live");

        store.replace(snapshot).unwrap();
        let view = store.view();
        assert_eq!(view.block[0].domain, "tracker.test");
        assert_eq!(view.block[0].note.as_deref(), Some("telemetry"));
        assert_eq!(view.allow[0].domain, "nas.home");
        assert!(blocker.blocks("tracker.test"), "restored live");
    }

    #[test]
    fn subscriptions_rebuild_from_cache_and_toggle() {
        let (_dir, store, blocker) = store();
        let id = store
            .add_subscription(
                "Test-Feed",
                "https://example.invalid/list.txt",
                ListKind::Block,
            )
            .unwrap();
        // Simulate a successful fetch by writing the cache file directly.
        store.write_cache(&id, "ads.feedtest\n").unwrap();
        // Re-enable to force a rebuild that reads the cache.
        store.set_subscription_enabled(&id, true).unwrap();
        assert!(
            blocker.blocks("ads.feedtest"),
            "feed contributes once cached"
        );

        store.set_subscription_enabled(&id, false).unwrap();
        assert!(!blocker.blocks("ads.feedtest"), "disabling drops it live");

        store.remove_subscription(&id).unwrap();
        assert!(store.view().subscriptions.is_empty());
        assert!(
            store.read_cache(&id).is_none(),
            "cache file is deleted with the subscription"
        );
    }

    #[test]
    fn presets_switch_on_and_off() {
        let (_dir, store, _blocker) = store();
        let view = store.view();
        let light = view
            .presets
            .iter()
            .find(|p| p.preset.key == "hagezi-light")
            .unwrap();
        assert!(!light.active);

        store.set_preset("hagezi-light", true).unwrap();
        let view = store.view();
        let light = view
            .presets
            .iter()
            .find(|p| p.preset.key == "hagezi-light")
            .unwrap();
        assert!(light.active && light.enabled);
        assert_eq!(view.subscriptions.len(), 1);
        assert_eq!(
            view.subscriptions[0].preset.as_deref(),
            Some("hagezi-light")
        );

        store.set_preset("hagezi-light", false).unwrap();
        assert!(store.view().subscriptions.is_empty());

        assert!(matches!(
            store.set_preset("nope", true),
            Err(ListError::UnknownPreset(_))
        ));
    }

    #[test]
    fn candidate_subscription_reads_the_cache_without_activating() {
        let (_dir, store, blocker) = store();
        let id = store
            .add_subscription("Dry", "https://example.invalid/list.txt", ListKind::Block)
            .unwrap();
        store
            .write_cache(&id, "ads.drytest\nmore.drytest\n")
            .unwrap();

        let (set, count) = store.candidate_subscription(&id).unwrap();
        assert_eq!(count, 2, "distinct domains from the cached feed");
        assert!(set.blocks("ads.drytest"));
        assert!(set.blocks("sub.more.drytest"), "covers sub-domains");
        // The feed is disabled, so it must not have touched the live blocker.
        assert!(
            !blocker.blocks("ads.drytest"),
            "dry-run never activates the feed"
        );
    }

    #[test]
    fn a_cached_dry_run_does_not_wait_for_a_running_fetch() {
        let (_dir, store, _blocker) = store();
        let id = store
            .add_subscription("Dry", "https://example.invalid/list.txt", ListKind::Block)
            .unwrap();
        store.write_cache(&id, "ads.drytest\n").unwrap();

        // Held as if a refresh were running: a dry-run off the cache needs no
        // network, so it must not queue behind it.
        let held = store.inner.fetch_lock.lock().expect("fetch lock poisoned");
        let (tx, rx) = std::sync::mpsc::channel();
        let probe = store.clone();
        let worker = std::thread::spawn(move || {
            let outcome = probe.candidate_subscription(&id);
            let _ = tx.send(outcome.is_ok());
        });
        let answered = rx.recv_timeout(std::time::Duration::from_secs(5));
        drop(held);
        worker.join().expect("dry-run thread panicked");
        assert_eq!(
            answered.ok(),
            Some(true),
            "the dry-run waited for the fetch lock"
        );
    }

    #[test]
    fn candidate_subscription_rejects_an_unknown_id() {
        let (_dir, store, _blocker) = store();
        assert!(matches!(
            store.candidate_subscription("nope"),
            Err(ListError::UnknownSubscription(_))
        ));
    }

    #[test]
    fn add_subscription_rejects_a_non_url() {
        let (_dir, store, _blocker) = store();
        assert!(matches!(
            store.add_subscription("x", "not-a-url", ListKind::Block),
            Err(ListError::InvalidUrl(_))
        ));
    }

    /// Serve `body()` over HTTP on loopback, one response per connection.
    fn serve(body: Arc<Mutex<Vec<u8>>>) -> String {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = io::BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                    line.clear();
                }
                let body = body.lock().unwrap().clone();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        format!("http://{addr}/list.txt")
    }

    #[test]
    fn refresh_keeps_unchanged_cache_and_rejects_empty_or_shrunk_feeds() {
        let (_dir, store, blocker) = store();
        let body = Arc::new(Mutex::new(b"a.feed.example\nb.feed.example\n".to_vec()));
        let url = serve(body.clone());
        let id = store.add_subscription("T", &url, ListKind::Block).unwrap();
        assert_eq!(store.failed_feeds(), vec![id.clone()], "no cache yet");

        let first = store.refresh_subscription(&id).unwrap();
        assert_eq!(first.count, Some(2), "{first:?}");
        assert!(blocker.blocks("a.feed.example"));
        assert!(store.failed_feeds().is_empty());
        let stamp = Stamp::of(&store.cache_file(&id)).unwrap();
        let set = store.block_feed_set(&id).unwrap();

        // Same bytes again: file untouched, parsed set reused.
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(store.refresh_all()[0].count, Some(2));
        assert!(Stamp::of(&store.cache_file(&id)).unwrap() == stamp);
        let again = store.block_feed_set(&id).unwrap();
        assert!(Arc::ptr_eq(&set, &again));

        // HTML error page: no rules, old cache kept, error recorded.
        *body.lock().unwrap() = b"<html><body>oops</body></html>\n".to_vec();
        let outcome = store.refresh_all().remove(0);
        assert!(outcome.error.is_some(), "{outcome:?}");
        assert!(blocker.blocks("a.feed.example"), "old list still live");
        assert_eq!(
            store.read_cache(&id).unwrap(),
            "a.feed.example\nb.feed.example\n"
        );
        let sub = store.view().subscriptions.remove(0);
        assert_eq!(sub.last_count, Some(2));
        assert!(sub.last_error.is_some());
        assert_eq!(store.failed_feeds(), vec![id.clone()]);

        // Retry of failed feeds picks it up once the source is fine again.
        *body.lock().unwrap() = b"c.feed.example\n".to_vec();
        let retried = store.refresh_failed();
        assert_eq!(retried.len(), 1);
        assert_eq!(retried[0].count, Some(1));
        assert!(blocker.blocks("c.feed.example"));
        assert!(!blocker.blocks("a.feed.example"));
        assert!(store.refresh_failed().is_empty(), "nothing left to retry");
    }

    #[test]
    fn shrink_guard_needs_a_large_previous_and_a_cache() {
        assert!(check_feed_count(0, 10, None, false).is_err());
        assert!(check_feed_count(0, 10, Some(5), true).is_err());
        assert!(check_feed_count(50, 100, Some(5000), true).is_err());
        assert!(
            check_feed_count(50, 100, Some(5000), false).is_ok(),
            "no cache to keep"
        );
        assert!(check_feed_count(600, 1000, Some(5000), true).is_ok());
        assert!(
            check_feed_count(1, 10, Some(900), true).is_ok(),
            "small feeds may shrink"
        );
    }


    #[test]
    fn invalid_utf8_is_replaced_per_line() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("feed.tmp");
        let text = b"good.example\nbad\xff.example\nalso.example\n";
        let fr = write_feed(&text[..], &tmp, ListKind::Block).unwrap();
        assert_eq!(fr.rules, 2);
        let set = stream_domain_set(&tmp).unwrap();
        assert!(set.blocks("good.example"));
        assert!(
            set.blocks("also.example"),
            "lines after the bad byte survive"
        );
    }

    #[test]
    fn a_block_feed_in_adguard_syntax_is_not_taken_for_empty() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("block.tmp");
        let text = b"! AdGuard DNS filter
||ads.example^$dnstype=A
||track.example^$important
||pixel.example^$denyallow=safe.pixel.example
";
        let fr = write_feed(&text[..], &tmp, ListKind::Block).unwrap();
        assert_eq!(
            fr.rules, 3,
            "Zeilen mit Optionen zaehlen, sonst verwirft die Pruefung die Liste"
        );
    }

    #[test]
    fn exception_syntax_allow_feed_is_counted_and_cached() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("allow.tmp");
        let text = b"! AdGuard
@@||a.example^
@@||b.example^$important
||c.example^$important
";
        assert_eq!(
            write_feed(&text[..], &tmp, ListKind::Allow).unwrap().rules,
            2,
            "nur @@-Zeilen; ||x^$important ist eine Sperre"
        );
        assert_eq!(
            write_feed(&text[..], &tmp, ListKind::Block).unwrap().rules,
            1,
            "@@ nie als Sperre, ||x^$important dagegen schon"
        );
    }

    #[test]
    fn ip_feed_lines_are_counted_as_ip_rules() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("ip.tmp");
        let text = b"1.2.3.4\n10.0.0.0/8\n# c\n10.0.0.0/33\nexample.com\n";
        assert_eq!(
            write_feed(&text[..], &tmp, ListKind::BlockIp).unwrap().rules,
            2
        );
    }

    #[test]
    fn feeds_share_one_index_and_a_scope_feed_does_not_rebuild_it() {
        let (_dir, store, blocker) = store();
        let a = store
            .add_subscription("A", "https://example.invalid/a.txt", ListKind::Block)
            .unwrap();
        let b = store
            .add_subscription("B", "https://example.invalid/b.txt", ListKind::Block)
            .unwrap();
        let c = store
            .add_subscription("C", "https://example.invalid/c.txt", ListKind::Block)
            .unwrap();
        store
            .write_cache(
                &a,
                "shared.example
a.example
",
            )
            .unwrap();
        store
            .write_cache(
                &b,
                "shared.example
b.example
",
            )
            .unwrap();
        store
            .write_cache(
                &c,
                "c.example
",
            )
            .unwrap();
        store.set_subscription_enabled(&a, true).unwrap();
        store.set_subscription_enabled(&b, true).unwrap();
        store.set_subscription_enabled(&c, false).unwrap();
        assert!(blocker.blocks("x.a.example") && blocker.blocks("b.example"));
        assert_eq!(
            blocker.explain("shared.example").unwrap().list.as_deref(),
            Some("A")
        );

        let before = store.block_feed_set(&a).unwrap();
        assert_eq!(before.len(), 2);
        // Scope schaltet C ein: eigene Menge, Index bleibt.
        let wanted: HashSet<String> = [c.clone()].into_iter().collect();
        let resolved = store.resolved_for(wanted);
        let c_set = resolved.block_feeds.iter().find(|f| f.id == c).unwrap();
        assert!(c_set.set.blocks("c.example"));
        assert!(Arc::ptr_eq(&before, &store.block_feed_set(&a).unwrap()));
        assert!(store.parsed(&c));

        // Scope weg: C faellt raus, Index bleibt.
        store.resolved_for(HashSet::new());
        assert!(!store.parsed(&c));
        assert!(Arc::ptr_eq(&before, &store.block_feed_set(&a).unwrap()));

        // Feed-Auswahl aendert sich: Index neu, Inhalt gleich.
        store.set_subscription_enabled(&b, false).unwrap();
        let after = store.block_feed_set(&a).unwrap();
        assert!(!Arc::ptr_eq(&before, &after));
        assert!(after.blocks("shared.example"));
        assert!(!blocker.blocks("b.example"));
    }

    #[test]
    fn disabled_feed_stays_parsed_only_while_a_scope_wants_it() {
        let (_dir, store, _blocker) = store();
        let id = store
            .add_subscription("T", "https://example.invalid/w.txt", ListKind::Block)
            .unwrap();
        store.write_cache(&id, "x.wanted.example\n").unwrap();
        store.set_subscription_enabled(&id, false).unwrap();

        // Unused: not parsed, empty object.
        let feed = |r: &ResolvedLists| {
            r.block_feeds
                .iter()
                .find(|f| f.id == id)
                .map(|f| Arc::clone(&f.set))
                .expect("feed listed")
        };
        assert!(feed(&store.resolved()).is_empty());
        assert!(!store.parsed(&id));

        // A scope switches it on: parsed and kept.
        let wanted: HashSet<String> = [id.clone()].into_iter().collect();
        assert!(feed(&store.resolved_for(wanted)).blocks("x.wanted.example"));
        assert!(store.parsed(&id));

        // Scope gone: dropped again.
        assert!(feed(&store.resolved_for(HashSet::new())).is_empty());
        assert!(!store.parsed(&id));
    }

    #[test]
    fn removing_a_feed_evicts_its_parsed_set() {
        let (_dir, store, _blocker) = store();
        let id = store
            .add_subscription("T", "https://example.invalid/l.txt", ListKind::Block)
            .unwrap();
        store.write_cache(&id, "x.evict.example\n").unwrap();
        store.set_subscription_enabled(&id, true).unwrap();
        assert!(store.parsed(&id));
        store.remove_subscription(&id).unwrap();
        assert!(!store.parsed(&id));

        let restored = store.snapshot();
        let id = store
            .add_subscription("U", "https://example.invalid/m.txt", ListKind::Block)
            .unwrap();
        store.write_cache(&id, "y.evict.example\n").unwrap();
        store.set_subscription_enabled(&id, true).unwrap();
        store.replace(restored).unwrap();
        assert!(!store.parsed(&id));
    }

    #[test]
    fn upstream_hosts_are_allowed() {
        let (_dir, store, blocker) = store();
        store.add_block("dns.quad9.net", None).unwrap();
        assert!(blocker.blocks("dns.quad9.net"));

        store.set_upstream_hosts(vec!["dns.quad9.net".into()]);
        store.rebuild(&store.read());
        assert!(
            !blocker.blocks("dns.quad9.net"),
            "upstream host must be allowed despite being on the block list"
        );
    }

    #[test]
    fn upstream_hosts_invalidate_allow_cache() {
        let (_dir, store, _blocker) = store();
        let r1 = store.resolved();
        assert!(!r1.allow.blocks("doh.ffmuc.net"));

        store.set_upstream_hosts(vec!["doh.ffmuc.net".into()]);
        let r2 = store.resolved();
        assert!(
            r2.allow.blocks("doh.ffmuc.net"),
            "upstream host must appear in the allow set after set_upstream_hosts"
        );
    }
    /// Gespeicherte Listen aus rohem JSON laden, ohne den Umweg ueber die API.
    fn load_from(json: &str) -> (tempfile::TempDir, ListStore, Arc<Blocker>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lists.json");
        std::fs::write(&path, json).unwrap();
        let blocker = Arc::new(Blocker::new());
        let store = ListStore::load(path, dir.path().join("cache"), blocker.clone()).unwrap();
        (dir, store, blocker)
    }

    /// Zwei Eintraege auf denselben Namen: `load` legt sie zusammen, die Zahl
    /// neben der Liste und die zusammengefuehrte Zahl passen danach zueinander.
    #[test]
    fn load_merges_entries_that_normalise_to_one_name() {
        let (_dir, store, blocker) = load_from(
            r#"{"allow":[{"domain":"Example.COM","note":"gross"},{"domain":"*.example.com","note":"stern"}],
                "block":[{"domain":"Ads.TEST"},{"domain":"*.ads.test"}],"migrated":true}"#,
        );
        let view = store.view();
        assert_eq!(view.allow.len(), 1, "ein Eintrag je Name");
        assert_eq!(view.allow[0].domain, "example.com");
        assert_eq!(view.allow_active, 1, "Zahl passt zur Liste");
        assert_eq!(view.block.len(), 1);
        assert_eq!(view.block[0].domain, "ads.test");
        assert_eq!(view.block_active, 1);
        // Keine Notiz verschwindet.
        assert_eq!(view.allow[0].note.as_deref(), Some("gross; stern"));
        assert!(view.allow[0].effective && view.block[0].effective);
        assert!(blocker.blocks("ads.test") && !blocker.blocks("example.com"));
    }

    /// Ein Eintrag, den die heutige Normalisierung nicht mehr liest, bleibt
    /// stehen und wird als wirkungslos gemeldet, statt still zu verschwinden.
    #[test]
    fn load_keeps_an_entry_without_effect_and_marks_it() {
        let (_dir, store, _blocker) = load_from(
            r##"{"allow":[{"domain":"# alter Kommentar","note":"bleibt"},{"domain":"gut.test"}],
                "block":[{"domain":"! kaputt"}],"migrated":true}"##,
        );
        let view = store.view();
        assert_eq!(view.allow.len(), 2, "nichts entsorgt");
        let dead = view
            .allow
            .iter()
            .find(|entry| entry.domain == "# alter Kommentar")
            .expect("der wirkungslose Eintrag steht noch da");
        assert!(!dead.effective, "als wirkungslos gekennzeichnet");
        assert_eq!(dead.note.as_deref(), Some("bleibt"));
        assert!(
            view.allow
                .iter()
                .any(|e| e.domain == "gut.test" && e.effective)
        );
        assert_eq!(view.allow_active, 1, "nur der gueltige Name wirkt");
        assert_eq!(view.block.len(), 1);
        assert!(!view.block[0].effective);
        assert_eq!(view.block_active, 0);
    }

    /// Derselbe Weg ueber `replace`, also HA-Abgleich und Backup-Wiederherstellung.
    #[test]
    fn replace_normalises_dedupes_and_keeps_entries_without_effect() {
        let (_dir, store, blocker) = store();
        store
            .replace(UserLists {
                allow: vec![
                    ListEntry {
                        domain: "Example.COM".into(),
                        note: None,
                        enabled: false,
                    },
                    ListEntry {
                        domain: "*.example.com".into(),
                        note: Some("stern".into()),
                        enabled: true,
                    },
                    ListEntry {
                        domain: "# alter Kommentar".into(),
                        note: None,
                        enabled: true,
                    },
                ],
                block: vec![
                    ListEntry {
                        domain: "Ads.TEST".into(),
                        note: None,
                        enabled: true,
                    },
                    ListEntry {
                        domain: "ads.test".into(),
                        note: None,
                        enabled: true,
                    },
                ],
                subscriptions: Vec::new(),
                custom_lists: Vec::new(),
                migrated: false,
                migration_notice_dismissed: false,
            })
            .unwrap();
        let view = store.view();
        assert_eq!(view.allow.len(), 2, "zusammengelegt, nichts entsorgt");
        let merged = view
            .allow
            .iter()
            .find(|e| e.domain == "example.com")
            .unwrap();
        assert!(merged.enabled, "aktiv bleibt aktiv, Wirkung kippt nicht");
        assert_eq!(merged.note.as_deref(), Some("stern"));
        assert_eq!(view.allow_active, 1);
        assert_eq!(view.block.len(), 1);
        assert_eq!(view.block_active, 1);
        assert!(
            view.allow.iter().any(|e| !e.effective),
            "wirkungsloser bleibt da"
        );
        assert!(blocker.blocks("ads.test"));
        assert!(!blocker.blocks("example.com"), "die Freigabe wirkt");
    }

    /// Eine bereits saubere Datei wird beim Laden nicht angefasst.
    #[test]
    fn a_clean_lists_file_is_loaded_and_written_back_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lists.json");
        let json = "{\"allow\":[\"example.com\"],\"block\":[\"ads.test\"],\"subscriptions\":[],\"migrated\":true}";
        std::fs::write(&path, json).unwrap();
        let blocker = Arc::new(Blocker::new());
        let store =
            ListStore::load(path.clone(), dir.path().join("cache"), blocker.clone()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            json,
            "Datei bleibt Byte fuer Byte liegen"
        );
        let view = store.view();
        assert_eq!(view.allow.len(), 1);
        assert_eq!(view.block.len(), 1);

        // Und ein Abgleich mit dem eigenen Stand aendert den Inhalt nicht.
        let before = store.snapshot();
        store.replace(before.clone()).unwrap();
        assert_eq!(store.snapshot(), before, "HA-Abgleich bleibt stabil");
    }

    #[test]
    fn add_block_removes_from_allow() {
        let (_dir, store, blocker) = store();
        store.add_allow("example.com", None).unwrap();
        assert!(store.view().allow.iter().any(|e| e.domain == "example.com"));

        store.add_block("example.com", None).unwrap();
        assert!(blocker.blocks("example.com"));
        assert!(!store.view().allow.iter().any(|e| e.domain == "example.com"));
    }

    #[test]
    fn add_allow_removes_from_block() {
        let (_dir, store, blocker) = store();
        store.add_block("example.com", None).unwrap();
        assert!(blocker.blocks("example.com"));

        store.add_allow("example.com", None).unwrap();
        assert!(!blocker.blocks("example.com"));
        assert!(!store.view().block.iter().any(|e| e.domain == "example.com"));
        assert!(store.view().allow.iter().any(|e| e.domain == "example.com"));
    }

    #[test]
    fn add_many_blocks_removes_from_allow() {
        let (_dir, store, _blocker) = store();
        store.add_allow("a.com", None).unwrap();
        store.add_allow("b.com", None).unwrap();
        store.add_allow("keep.com", None).unwrap();

        store.add_blocks(&["a.com", "b.com"], None).unwrap();
        let view = store.view();
        assert!(!view.allow.iter().any(|e| e.domain == "a.com"));
        assert!(!view.allow.iter().any(|e| e.domain == "b.com"));
        assert!(view.allow.iter().any(|e| e.domain == "keep.com"));
        assert!(view.block.iter().any(|e| e.domain == "a.com"));
        assert!(view.block.iter().any(|e| e.domain == "b.com"));
    }

    // ── Custom lists ────────────────────────────────────────────────

    #[test]
    fn custom_list_round_trip() {
        let list = CustomList {
            id: "custom:abc-123".into(),
            name: "Gaming Tracker".into(),
            description: "Telemetrie".into(),
            author: "tester".into(),
            kind: ListKind::Block,
            color: "#EF4444".into(),
            emoji: "\u{1F3AE}".into(),
            entries: vec![
                ListEntry::new("telemetry.epicgames.com"),
                ListEntry {
                    domain: "tracking.ea.com".into(),
                    note: Some("EA Analytics".into()),
                    enabled: false,
                },
            ],
            enabled: true,
            source_url: Some("https://example.com/gaming.justlist".into()),
            source_version: Some(2),
            created_ms: 1_700_000_000_000,
            updated_ms: 1_700_000_001_000,
        };
        let json = serde_json::to_string_pretty(&list).unwrap();
        let back: CustomList = serde_json::from_str(&json).unwrap();
        assert_eq!(list.id, back.id);
        assert_eq!(list.name, back.name);
        assert_eq!(list.description, back.description);
        assert_eq!(list.author, back.author);
        assert_eq!(list.kind, back.kind);
        assert_eq!(list.color, back.color);
        assert_eq!(list.emoji, back.emoji);
        assert_eq!(list.entries.len(), back.entries.len());
        assert_eq!(list.entries[0].domain, back.entries[0].domain);
        assert_eq!(list.entries[1].enabled, back.entries[1].enabled);
        assert_eq!(list.enabled, back.enabled);
        assert_eq!(list.source_url, back.source_url);
        assert_eq!(list.source_version, back.source_version);
        assert_eq!(list.created_ms, back.created_ms);
        assert_eq!(list.updated_ms, back.updated_ms);
    }

    #[test]
    fn user_lists_with_custom_lists_loads_from_old_format() {
        let old_json = r#"{
            "allow": ["safe.com"],
            "block": ["bad.com"],
            "subscriptions": []
        }"#;
        let lists: UserLists = serde_json::from_str(old_json).unwrap();
        assert_eq!(lists.allow.len(), 1);
        assert_eq!(lists.block.len(), 1);
        assert!(lists.custom_lists.is_empty());
        assert!(!lists.migrated);
    }

    #[test]
    fn user_lists_with_custom_lists_round_trips() {
        let lists = UserLists {
            allow: vec![ListEntry::new("ok.com")],
            block: vec![],
            subscriptions: vec![],
            custom_lists: vec![CustomList {
                id: "custom:test-1".into(),
                name: "Test".into(),
                description: String::new(),
                author: String::new(),
                kind: ListKind::Block,
                color: "#FF0000".into(),
                emoji: String::new(),
                entries: vec![ListEntry::new("x.com")],
                enabled: true,
                source_url: None,
                source_version: None,
                created_ms: 0,
                updated_ms: 0,
            }],
            migrated: true,
            migration_notice_dismissed: false,
        };
        let json = serde_json::to_string(&lists).unwrap();
        let back: UserLists = serde_json::from_str(&json).unwrap();
        assert_eq!(back.custom_lists.len(), 1);
        assert_eq!(back.custom_lists[0].name, "Test");
        assert!(back.migrated);
    }

    #[test]
    fn justlist_file_round_trip() {
        let file = JustListFile {
            justlist: 1,
            name: "Smart-TV".into(),
            description: "Block tracking, allow updates".into(),
            author: "tester".into(),
            kind: ListKind::Block,
            color: "#3B82F6".into(),
            emoji: "\u{1F4FA}".into(),
            version: 1,
            created: "2026-12-26".into(),
            entries: vec![
                JustListEntry {
                    domain: "telemetry.tv.com".into(),
                    note: None,
                },
                JustListEntry {
                    domain: "ads.tv.com".into(),
                    note: Some("pre-roll ads".into()),
                },
            ],
        };
        let json = serde_json::to_string_pretty(&file).unwrap();
        let back: JustListFile = serde_json::from_str(&json).unwrap();
        assert_eq!(file.justlist, back.justlist);
        assert_eq!(file.name, back.name);
        assert_eq!(file.entries.len(), back.entries.len());
        assert_eq!(file.entries[1].note, back.entries[1].note);
    }

    #[test]
    fn custom_list_defaults() {
        let minimal = r#"{
            "id": "custom:min",
            "name": "Minimal",
            "kind": "allow"
        }"#;
        let list: CustomList = serde_json::from_str(minimal).unwrap();
        assert_eq!(list.id, "custom:min");
        assert_eq!(list.name, "Minimal");
        assert_eq!(list.kind, ListKind::Allow);
        assert_eq!(list.color, "#6B7280");
        assert!(list.emoji.is_empty());
        assert!(list.description.is_empty());
        assert!(list.author.is_empty());
        assert!(list.entries.is_empty());
        assert!(list.enabled);
        assert!(list.source_url.is_none());
        assert!(list.source_version.is_none());
        assert_eq!(list.created_ms, 0);
        assert_eq!(list.updated_ms, 0);
    }

    #[test]
    fn custom_list_skips_empty_optional_fields_in_json() {
        let list = CustomList {
            id: "custom:sparse".into(),
            name: "Sparse".into(),
            description: String::new(),
            author: String::new(),
            kind: ListKind::Block,
            color: "#000000".into(),
            emoji: String::new(),
            entries: vec![],
            enabled: true,
            source_url: None,
            source_version: None,
            created_ms: 0,
            updated_ms: 0,
        };
        let json = serde_json::to_string(&list).unwrap();
        assert!(!json.contains("description"));
        assert!(!json.contains("author"));
        assert!(!json.contains("emoji"));
        assert!(!json.contains("sourceUrl"));
        assert!(!json.contains("sourceVersion"));
    }

    // ── Migration tests ─────────────────────────────────────────────

    #[test]
    fn own_allow_covers_custom_lists_but_not_subscribed_or_disabled() {
        let (_dir, store, _blocker) = store();
        let list = |id: &str, enabled: bool, source_url: Option<&str>| CustomList {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            author: String::new(),
            kind: ListKind::Allow,
            color: String::new(),
            emoji: String::new(),
            entries: vec![ListEntry {
                domain: format!("{id}.test"),
                note: None,
                enabled: true,
            }],
            enabled,
            source_url: source_url.map(str::to_owned),
            source_version: None,
            created_ms: 0,
            updated_ms: 0,
        };
        store
            .replace(UserLists {
                custom_lists: vec![
                    list("mine", true, None),
                    list("off", false, None),
                    list("feed", true, Some("https://example.invalid/a.justlist")),
                ],
                migrated: true,
                ..Default::default()
            })
            .unwrap();
        let resolved = store.resolved();
        let policy = justdns_filter::Policy::new(resolved.allow, DomainSet::new(), Vec::new())
            .with_own_allow(resolved.own_allow);
        assert!(policy.allows_name("mine.test"));
        assert!(!policy.allows_name("off.test"));
        assert!(!policy.allows_name("feed.test"));
    }

    #[test]
    fn migration_moves_allow_entries_to_custom_list() {
        let mut lists = UserLists {
            allow: vec![
                ListEntry { domain: "good.test".into(), note: None, enabled: true },
                ListEntry { domain: "also-good.test".into(), note: None, enabled: true },
            ],
            ..Default::default()
        };
        migrate_to_custom_lists(&mut lists, 1000);
        assert!(lists.migrated);
        assert!(lists.allow.is_empty());
        assert_eq!(lists.custom_lists.len(), 1);
        let cl = &lists.custom_lists[0];
        assert_eq!(cl.id, "custom:default-allow");
        assert_eq!(cl.kind, ListKind::Allow);
        assert_eq!(cl.entries.len(), 2);
        assert_eq!(cl.entries[0].domain, "good.test");
        assert_eq!(cl.color, "#22C55E");
        assert_eq!(cl.created_ms, 1000);
    }

    #[test]
    fn migration_moves_block_entries_to_custom_list() {
        let mut lists = UserLists {
            block: vec![
                ListEntry { domain: "bad.test".into(), note: None, enabled: true },
            ],
            ..Default::default()
        };
        migrate_to_custom_lists(&mut lists, 2000);
        assert!(lists.migrated);
        assert!(lists.block.is_empty());
        assert_eq!(lists.custom_lists.len(), 1);
        let cl = &lists.custom_lists[0];
        assert_eq!(cl.id, "custom:default-block");
        assert_eq!(cl.kind, ListKind::Block);
        assert_eq!(cl.entries.len(), 1);
        assert_eq!(cl.color, "#EF4444");
    }

    #[test]
    fn migration_handles_both_allow_and_block() {
        let mut lists = UserLists {
            allow: vec![
                ListEntry { domain: "ok.test".into(), note: None, enabled: true },
            ],
            block: vec![
                ListEntry { domain: "nope.test".into(), note: None, enabled: true },
            ],
            ..Default::default()
        };
        migrate_to_custom_lists(&mut lists, 3000);
        assert!(lists.migrated);
        assert!(lists.allow.is_empty());
        assert!(lists.block.is_empty());
        assert_eq!(lists.custom_lists.len(), 2);
        assert_eq!(lists.custom_lists[0].id, "custom:default-allow");
        assert_eq!(lists.custom_lists[1].id, "custom:default-block");
    }

    #[test]
    fn migration_skips_when_already_migrated() {
        let mut lists = UserLists {
            allow: vec![
                ListEntry { domain: "leftover.test".into(), note: None, enabled: true },
            ],
            migrated: true,
            ..Default::default()
        };
        migrate_to_custom_lists(&mut lists, 4000);
        assert!(lists.migrated);
        assert_eq!(lists.allow.len(), 1, "entries must stay untouched");
        assert!(lists.custom_lists.is_empty());
    }

    #[test]
    fn migration_skips_when_empty() {
        let mut lists = UserLists::default();
        assert!(!lists.migrated);
        migrate_to_custom_lists(&mut lists, 5000);
        assert!(lists.migrated);
        assert!(lists.custom_lists.is_empty());
    }

    #[test]
    fn migration_preserves_notes_and_enabled_state() {
        let mut lists = UserLists {
            allow: vec![
                ListEntry { domain: "noted.test".into(), note: Some("keep me".into()), enabled: true },
                ListEntry { domain: "off.test".into(), note: None, enabled: false },
            ],
            block: vec![
                ListEntry { domain: "noted-block.test".into(), note: Some("also keep".into()), enabled: false },
            ],
            ..Default::default()
        };
        migrate_to_custom_lists(&mut lists, 6000);
        let allow_list = &lists.custom_lists[0];
        assert_eq!(allow_list.entries[0].note.as_deref(), Some("keep me"));
        assert!(allow_list.entries[0].enabled);
        assert!(!allow_list.entries[1].enabled);

        let block_list = &lists.custom_lists[1];
        assert_eq!(block_list.entries[0].note.as_deref(), Some("also keep"));
        assert!(!block_list.entries[0].enabled);
    }

    // ── Custom List CRUD tests ──────────────────────────────────────

    #[test]
    fn add_and_remove_custom_list() {
        let (_dir, store, _blocker) = store();
        let cl = store
            .add_custom_list("Gaming", ListKind::Block, "Telemetrie", "", "#FF0000", "")
            .unwrap();
        assert!(cl.id.starts_with("custom:"));
        assert_eq!(cl.name, "Gaming");
        assert_eq!(cl.kind, ListKind::Block);

        let view = store.view();
        assert_eq!(view.custom_lists.len(), 1);
        assert_eq!(view.custom_lists[0].name, "Gaming");

        store.remove_custom_list(&cl.id).unwrap();
        assert!(store.view().custom_lists.is_empty());
    }

    #[test]
    fn custom_list_entry_crud() {
        let (_dir, store, blocker) = store();
        let cl = store
            .add_custom_list("Test", ListKind::Block, "", "", "#000", "")
            .unwrap();

        store.add_custom_list_entry(&cl.id, "evil.test", Some("boese")).unwrap();
        assert!(blocker.blocks("evil.test"));

        store.set_custom_list_entry_enabled(&cl.id, "evil.test", false).unwrap();
        assert!(!blocker.blocks("evil.test"));

        store.set_custom_list_entry_enabled(&cl.id, "evil.test", true).unwrap();
        assert!(blocker.blocks("evil.test"));

        store.set_custom_list_entry_note(&cl.id, "evil.test", Some("harmlos")).unwrap();
        let view = store.view();
        assert_eq!(view.custom_lists[0].entries[0].note.as_deref(), Some("harmlos"));

        store.remove_custom_list_entry(&cl.id, "evil.test").unwrap();
        assert!(!blocker.blocks("evil.test"));
    }

    #[test]
    fn custom_allow_list_allows_domain() {
        let (_dir, store, blocker) = store();
        store.add_block("tracker.test", None).unwrap();
        assert!(blocker.blocks("tracker.test"));

        let cl = store
            .add_custom_list("Freigaben", ListKind::Allow, "", "", "#0F0", "")
            .unwrap();
        store.add_custom_list_entry(&cl.id, "tracker.test", None).unwrap();
        assert!(!blocker.blocks("tracker.test"));
    }

    #[test]
    fn custom_list_toggle_enabled() {
        let (_dir, store, blocker) = store();
        let cl = store
            .add_custom_list("Block", ListKind::Block, "", "", "#000", "")
            .unwrap();
        store.add_custom_list_entry(&cl.id, "off.test", None).unwrap();
        assert!(blocker.blocks("off.test"));

        store.set_custom_list_enabled(&cl.id, false).unwrap();
        assert!(!blocker.blocks("off.test"));

        store.set_custom_list_enabled(&cl.id, true).unwrap();
        assert!(blocker.blocks("off.test"));
    }

    #[test]
    fn custom_list_update_metadata() {
        let (_dir, store, _blocker) = store();
        let cl = store
            .add_custom_list("Alt", ListKind::Block, "", "", "#000", "")
            .unwrap();
        store.update_custom_list(&cl.id, Some("Neu"), Some("Beschreibung"), Some("#FFF"), Some("X")).unwrap();
        let view = store.view();
        assert_eq!(view.custom_lists[0].name, "Neu");
        assert_eq!(view.custom_lists[0].description, "Beschreibung");
        assert_eq!(view.custom_lists[0].color, "#FFF");
        assert_eq!(view.custom_lists[0].emoji, "X");
    }

    #[test]
    fn custom_list_limit_enforced() {
        let (_dir, store, _blocker) = store();
        for i in 0..50 {
            store
                .add_custom_list(&format!("L{i}"), ListKind::Block, "", "", "#000", "")
                .unwrap();
        }
        let err = store
            .add_custom_list("overflow", ListKind::Block, "", "", "#000", "")
            .unwrap_err();
        assert!(matches!(err, ListError::TooManyLists(50)));
    }

    #[test]
    fn export_import_round_trip() {
        let (_dir, store, blocker) = store();
        let cl = store
            .add_custom_list("Shared", ListKind::Block, "shared list", "me", "#F00", "X")
            .unwrap();
        store.add_custom_list_entry(&cl.id, "ad.test", None).unwrap();
        store.add_custom_list_entry(&cl.id, "spy.test", Some("spion")).unwrap();

        let file = store.export_custom_list(&cl.id).unwrap();
        assert_eq!(file.justlist, 1);
        assert_eq!(file.name, "Shared");
        assert_eq!(file.entries.len(), 2);

        let imported = store.import_custom_list(&file, Some("https://example.test/list.justlist")).unwrap();
        assert_ne!(imported.id, cl.id);
        assert_eq!(imported.name, "Shared");
        assert!(blocker.blocks("ad.test"));
        assert!(blocker.blocks("spy.test"));
        assert_eq!(imported.source_url.as_deref(), Some("https://example.test/list.justlist"));
    }

    #[test]
    fn custom_block_list_appears_in_catalog() {
        let (_dir, store, _blocker) = store();
        let cl = store
            .add_custom_list("Katalog", ListKind::Block, "", "", "#000", "")
            .unwrap();
        let catalog = store.block_feed_catalog();
        assert!(catalog.iter().any(|e| e.id == cl.id && e.label == "Katalog"));
    }

    #[test]
    fn subscribe_creates_list_from_justlist_bytes() {
        let (_dir, store, blocker) = store();
        let file = JustListFile {
            justlist: 1,
            name: "Remote".to_owned(),
            description: "from URL".to_owned(),
            author: "tester".to_owned(),
            kind: ListKind::Block,
            color: "#F00".to_owned(),
            emoji: "🔒".to_owned(),
            version: 3,
            created: "2026-01-01".to_owned(),
            entries: vec![
                JustListEntry { domain: "bad.test".to_owned(), note: None },
                JustListEntry { domain: "evil.test".to_owned(), note: Some("evil".to_owned()) },
            ],
        };
        let imported = store.import_custom_list(&file, Some("https://example.test/remote.justlist")).unwrap();
        assert_eq!(imported.name, "Remote");
        assert_eq!(imported.source_url.as_deref(), Some("https://example.test/remote.justlist"));
        assert_eq!(imported.source_version, Some(3));
        assert_eq!(imported.entries.len(), 2);
        assert!(blocker.blocks("bad.test"));
        assert!(blocker.blocks("evil.test"));

        // Refresh with new + removed entries.
        let file2 = JustListFile {
            justlist: 1,
            name: "Remote".to_owned(),
            description: "updated".to_owned(),
            author: "tester".to_owned(),
            kind: ListKind::Block,
            color: "#F00".to_owned(),
            emoji: "🔒".to_owned(),
            version: 4,
            created: "2026-01-01".to_owned(),
            entries: vec![
                JustListEntry { domain: "evil.test".to_owned(), note: None },
                JustListEntry { domain: "new.test".to_owned(), note: None },
            ],
        };
        let bytes2 = serde_json::to_vec(&file2).unwrap();
        let result = store.refresh_custom_list_from_bytes(&imported.id, &bytes2).unwrap();
        assert_eq!(result.added, 1);
        assert_eq!(result.removed, 1);
        assert_eq!(result.kept_local, 0);
        assert!(blocker.blocks("evil.test"));
        assert!(blocker.blocks("new.test"));
        assert!(!blocker.blocks("bad.test"));
    }

    #[test]
    fn refresh_keeps_local_changes() {
        let (_dir, store, blocker) = store();
        let file = JustListFile {
            justlist: 1,
            name: "Abo".to_owned(),
            description: String::new(),
            author: String::new(),
            kind: ListKind::Block,
            color: "#000".to_owned(),
            emoji: String::new(),
            version: 1,
            created: "2026-01-01".to_owned(),
            entries: vec![
                JustListEntry { domain: "a.test".to_owned(), note: None },
                JustListEntry { domain: "b.test".to_owned(), note: None },
                JustListEntry { domain: "c.test".to_owned(), note: None },
            ],
        };
        let cl = store.import_custom_list(&file, Some("https://example.test/abo.justlist")).unwrap();

        // User disables b.test and adds a note to c.test.
        store.set_custom_list_entry_enabled(&cl.id, "b.test", false).unwrap();
        store.set_custom_list_entry_note(&cl.id, "c.test", Some("keep me")).unwrap();

        // Source removes a.test, b.test and c.test, adds d.test.
        let file2 = JustListFile {
            justlist: 1,
            name: "Abo".to_owned(),
            description: String::new(),
            author: String::new(),
            kind: ListKind::Block,
            color: "#000".to_owned(),
            emoji: String::new(),
            version: 2,
            created: "2026-01-01".to_owned(),
            entries: vec![
                JustListEntry { domain: "d.test".to_owned(), note: None },
            ],
        };
        let bytes2 = serde_json::to_vec(&file2).unwrap();
        let result = store.refresh_custom_list_from_bytes(&cl.id, &bytes2).unwrap();
        // a.test removed (no local change), b.test kept (disabled), c.test kept (note).
        assert_eq!(result.added, 1);
        assert_eq!(result.removed, 1);
        assert_eq!(result.kept_local, 2);

        assert!(blocker.blocks("d.test"));
        assert!(!blocker.blocks("a.test"));
        // b.test kept but disabled → not blocking.
        assert!(!blocker.blocks("b.test"));
        // c.test kept with note → still blocking.
        assert!(blocker.blocks("c.test"));
    }

    #[test]
    fn refresh_not_subscribed_errors() {
        let (_dir, store, _blocker) = store();
        let cl = store.add_custom_list("Local", ListKind::Block, "", "", "#000", "").unwrap();
        let err = store.refresh_custom_list(&cl.id).unwrap_err();
        assert!(matches!(err, ListError::NotSubscribed(_)));
    }
}
