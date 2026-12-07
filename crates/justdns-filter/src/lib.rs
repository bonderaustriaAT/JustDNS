// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Blocking engine: decide whether a queried name should be refused.
//!
//! The engine groups blocked domains by category — advertising/tracking and
//! malware/phishing — and each category is gated by a live flag so toggling it
//! in the dashboard takes effect on the next query without a restart, the same
//! way the pipeline's IPv6 flag works.
//!
//! The lists themselves are kept small and compiled in (see `lists/`), so the
//! blocker works with no network access. A later milestone adds a list updater
//! that fetches the large community feeds and merges them on top of these.

mod domain;
mod ip;
mod phishing;
mod services;
mod trackers;

pub use domain::{
    DomainSet, FEED_INDEX_MAX, FeedIndex, FeedIndexBuilder, parse_allow_rule, parse_rule,
};
pub use ip::{BUILTIN_ANSWER_ALLOW, IpBlocker, IpSet};
pub use phishing::{
    BRANDS, Brand, BrandGroup, PhishingConfig, PhishingDetector, PhishingHit, PhishingKind,
    PhishingMode,
};
pub use services::{SERVICE_PREFIX, Service, service, services};
pub use trackers::{
    CATEGORIES as TRACKER_CATEGORIES, Tracker, classify as classify_tracker,
    domains_for_org as tracker_domains_for_org, trackers,
};

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use arc_swap::ArcSwap;
use justdns_clients::ClientMatch;

/// The advertising and tracking starter list.
const ADS_LIST: &str = include_str!("../lists/ads.txt");
/// The malware and phishing starter list.
const MALWARE_LIST: &str = include_str!("../lists/malware.txt");

/// The compiled-in advertising/tracking domain set, as a standalone list object
/// the policy coordinator can switch on per scope. Built fresh on each call.
pub fn bundled_ads() -> DomainSet {
    DomainSet::from_rules(ADS_LIST)
}

/// The compiled-in malware/phishing domain set, as a standalone list object the
/// policy coordinator can switch on per scope. Built fresh on each call.
pub fn bundled_malware() -> DomainSet {
    DomainSet::from_rules(MALWARE_LIST)
}

/// Which category, if any, caused a name to be blocked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockCategory {
    /// Advertising or tracking.
    AdsTrackers,
    /// Malware, phishing or fraud.
    Malware,
    /// A domain the user added to their own block list.
    Custom,
}

impl BlockCategory {
    /// A stable machine key for the category, used by the API.
    pub fn as_str(self) -> &'static str {
        match self {
            BlockCategory::AdsTrackers => "ads",
            BlockCategory::Malware => "malware",
            BlockCategory::Custom => "custom",
        }
    }
}

/// Why a name is on a block list: the category whose list holds it and the
/// exact rule that matched. Returned by [`Blocker::explain`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockMatch {
    /// The broad category the rule belongs to.
    pub category: BlockCategory,
    /// The list entry that matched — the queried name or a parent domain of it.
    pub rule: String,
    /// For a [`BlockCategory::Custom`] hit, the display name of the exact list
    /// that matched (the user's own list or a subscribed feed). `None` for the
    /// bundled ads/malware categories, which already have fixed labels.
    pub list: Option<String>,
}

/// One named source in a resolved block set: a bundled category (ads/malware),
/// the user's own manual list, or a single subscribed feed. Sources stay separate
/// so a block can name the exact list that caught the query and its category.
///
/// The set rides behind an [`Arc`] on purpose: the same multi-million-domain
/// feed is referenced by the blocker, the policy engine and every per-device
/// policy at once, and a deep copy in any of those positions is what once
/// pushed activating a large list past a small box's memory.
#[derive(Clone, Debug)]
pub struct BlockSource {
    /// Which broad category this source belongs to. A [`Policy`] reports this as
    /// the reason a name was blocked; for [`BlockCategory::Custom`] the `label`
    /// is also surfaced as the exact list.
    pub category: BlockCategory,
    /// Display name shown in the dashboard, e.g. "Eigene Blockliste" or
    /// "Hagezi Normal".
    pub label: String,
    /// Stable id of the list row (subscription id, `ads`, `malware`, `own`,
    /// `svc:<id>`), recorded with a block. Empty when the source has no row.
    pub key: Arc<str>,
    /// The domains this source blocks, shared with every other consumer.
    pub set: Arc<DomainSet>,
}

/// Erste passende Quelle samt Regel, in Quellen-Reihenfolge. Sichten auf
/// denselben [`FeedIndex`] teilen sich einen Suffix-Durchlauf.
fn first_match<'s, 'n>(
    sources: &'s [BlockSource],
    name: &'n str,
) -> Option<(&'s BlockSource, &'n str)> {
    let mut walked: Option<(*const FeedIndex, domain::SuffixMasks<'n>)> = None;
    for source in sources {
        let rule = match source.set.view() {
            Some((index, bit)) => {
                let ptr = Arc::as_ptr(index);
                if !matches!(&walked, Some((seen, _)) if *seen == ptr) {
                    walked = Some((ptr, index.suffix_masks(name)));
                }
                let Some((_, masks)) = &walked else {
                    continue;
                };
                if masks.overflow {
                    source.set.matching_normalised(name)
                } else {
                    masks.rule(bit)
                }
            }
            None => source.set.matching_normalised(name),
        };
        if let Some(rule) = rule {
            return Some((source, rule));
        }
    }
    None
}

/// The blocking engine. Holds the bundled category lists (each gated by a live
/// flag) plus the user's own allow and block lists, which can be swapped at
/// runtime so a dashboard edit takes effect on the next query. The allow list
/// wins over every block list. Cheap to share: clone the [`Arc`] the binary
/// wraps it in.
#[derive(Debug)]
pub struct Blocker {
    ads: DomainSet,
    ads_on: Arc<AtomicBool>,
    malware: DomainSet,
    malware_on: Arc<AtomicBool>,
    /// The user's allow list: a match here is never blocked, whatever the block
    /// lists say. Replaced wholesale on every edit.
    allow: ArcSwap<DomainSet>,
    /// The user's own block set as an ordered list of named sources — their
    /// manual list plus each enabled block subscription. Always on (they turned
    /// them on). The first source that matches is the one a block reports.
    custom: ArcSwap<Vec<BlockSource>>,
}

impl Blocker {
    /// Build a blocker from explicit category sets and live flags, with empty
    /// user lists. Used by tests and by anything that loads its own lists.
    pub fn new(
        ads: DomainSet,
        ads_on: Arc<AtomicBool>,
        malware: DomainSet,
        malware_on: Arc<AtomicBool>,
    ) -> Self {
        Self {
            ads,
            ads_on,
            malware,
            malware_on,
            allow: ArcSwap::from_pointee(DomainSet::new()),
            custom: ArcSwap::from_pointee(Vec::new()),
        }
    }

    /// Build a blocker from the compiled-in starter lists, gated by the given
    /// live flags (typically taken from the configuration store).
    pub fn with_bundled_lists(ads_on: Arc<AtomicBool>, malware_on: Arc<AtomicBool>) -> Self {
        Self::new(
            DomainSet::from_rules(ADS_LIST),
            ads_on,
            DomainSet::from_rules(MALWARE_LIST),
            malware_on,
        )
    }

    /// Replace the user's allow list. Takes effect on the next query.
    pub fn set_allow(&self, allow: Arc<DomainSet>) {
        self.allow.store(allow);
    }

    /// Replace the user's own block set: their manual list plus each enabled
    /// subscription, as an ordered list of named sources. The order is the
    /// search order, so the first source that matches is the one reported.
    /// Takes effect on the next query.
    pub fn set_block_sources(&self, sources: Vec<BlockSource>) {
        self.custom.store(Arc::new(sources));
    }

    /// The category that blocks `name`, or `None` if it is allowed. The allow
    /// list is checked first and overrides every block list; a bundled category
    /// whose flag is off never blocks.
    pub fn classify(&self, name: &str) -> Option<BlockCategory> {
        let name = &domain::normalise(name);
        if self.allow.load().blocks_normalised(name) {
            return None;
        }
        if self.malware_on.load(Ordering::Relaxed) && self.malware.blocks_normalised(name) {
            return Some(BlockCategory::Malware);
        }
        if first_match(&self.custom.load(), name).is_some() {
            return Some(BlockCategory::Custom);
        }
        if self.ads_on.load(Ordering::Relaxed) && self.ads.blocks_normalised(name) {
            return Some(BlockCategory::AdsTrackers);
        }
        None
    }

    /// Whether `name` is blocked under the current flags and lists.
    pub fn blocks(&self, name: &str) -> bool {
        self.classify(name).is_some()
    }

    /// Explain why `name` would be blocked, *ignoring* the bundled on/off flags,
    /// so a query already logged as blocked can be explained even if a category
    /// was since switched off. The allow list still wins, so an allow-listed
    /// name explains to `None`. Order matches [`classify`]: malware, custom, ads.
    ///
    /// [`classify`]: Self::classify
    pub fn explain(&self, name: &str) -> Option<BlockMatch> {
        let name = &domain::normalise(name);
        if self.allow.load().blocks_normalised(name) {
            return None;
        }
        if let Some(rule) = self.malware.matching_normalised(name) {
            return Some(BlockMatch {
                category: BlockCategory::Malware,
                rule: rule.to_owned(),
                list: None,
            });
        }
        if let Some((source, rule)) = first_match(&self.custom.load(), name) {
            return Some(BlockMatch {
                category: BlockCategory::Custom,
                rule: rule.to_owned(),
                list: Some(source.label.clone()),
            });
        }
        if let Some(rule) = self.ads.matching_normalised(name) {
            return Some(BlockMatch {
                category: BlockCategory::AdsTrackers,
                rule: rule.to_owned(),
                list: None,
            });
        }
        None
    }

    /// Number of domains in the advertising/tracking list.
    pub fn ads_len(&self) -> usize {
        self.ads.len()
    }

    /// Number of domains in the malware/phishing list.
    pub fn malware_len(&self) -> usize {
        self.malware.len()
    }

    /// Number of domains on the user's allow list.
    pub fn allow_len(&self) -> usize {
        self.allow.load().len()
    }

    /// Total number of domains across the user's own block sources (manual list
    /// plus enabled subscriptions). Overlaps across sources are counted once per
    /// source, so this is an upper bound on the distinct blocked names.
    pub fn custom_len(&self) -> usize {
        self.custom
            .load()
            .iter()
            .map(|source| source.set.len())
            .sum()
    }
}

/// A fully resolved filtering policy for one scope — global, a group, or a
/// device. Holds the allow set that wins over everything plus an ordered list
/// of block sources. The policy coordinator builds it by folding the global
/// lists with a group's and a device's deltas, so matching on the hot path is a
/// plain set lookup with no inheritance to walk at query time. The source order
/// is the search order: the first source that matches is the one a block reports,
/// and the coordinator orders them malware, custom, ads.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    /// The allow set this scope shares with everyone else — user entries plus
    /// every enabled allow feed, merged once and handed out behind an `Arc`
    /// rather than copied per scope.
    allow: Arc<DomainSet>,
    /// This scope's own additions on top (a group's or device's allow entries).
    /// Kept separate and small so sharing the base costs nothing.
    allow_extra: DomainSet,
    /// Eigene globale Freigaben ohne Abos. Nur eigene Freigaben heben
    /// Phishing/NRD, CNAME-Uncloaking und Antwort-IP auf.
    allow_own: Arc<DomainSet>,
    block_sources: Vec<BlockSource>,
    /// When set, this scope blocks *every* name — a scheduled "internet pause".
    /// The allow set still wins, so allow-listed names stay reachable even during
    /// a pause. Holds the label (the schedule's name) a block reports.
    block_all: Option<String>,
}

impl Policy {
    /// Build a policy from the shared allow base, this scope's own allow
    /// additions (may be empty) and already-ordered block sources.
    pub fn new(
        allow: Arc<DomainSet>,
        allow_extra: DomainSet,
        block_sources: Vec<BlockSource>,
    ) -> Self {
        Self {
            allow_own: Arc::clone(&allow),
            allow,
            allow_extra,
            block_sources,
            block_all: None,
        }
    }

    /// Eigene globale Freigaben (ohne Abos) setzen, siehe [`allows_name`](Self::allows_name).
    /// Ohne Aufruf zaehlt die ganze Basis.
    #[must_use]
    pub fn with_own_allow(mut self, own: Arc<DomainSet>) -> Self {
        self.allow_own = own;
        self
    }

    /// Turn this resolved policy into a paused one: block everything, keeping the
    /// allow sets so allow-listed names still get through. `label`
    /// is what a block reports (the schedule's name). Used when a schedule's pause
    /// is active for the scope.
    pub fn into_paused(mut self, label: String) -> Self {
        self.block_sources.clear();
        self.block_all = Some(label);
        self
    }

    /// Whether `name` is allow-listed under this policy: the scope's own
    /// additions first, then the shared base.
    fn allows(&self, name: &str) -> bool {
        self.allow_extra.blocks_normalised(name) || self.allow.blocks_normalised(name)
    }

    /// Ob `name` per eigener Freigabe dieses Geltungsbereichs frei ist
    /// (global, Gruppe, Geraet, Zeitplan; ohne Abos). Solche Freigaben
    /// schlagen auch Phishing/NRD, CNAME-Uncloaking und Antwort-IP.
    pub fn allows_name(&self, name: &str) -> bool {
        let name = &domain::normalise(name);
        self.allow_extra.blocks_normalised(name) || self.allow_own.blocks_normalised(name)
    }

    /// The category that blocks `name`, or `None` if it is allowed or on no
    /// list. The allow sets are checked first and override every block source and
    /// a pause. A pause then blocks everything else as [`BlockCategory::Custom`].
    pub fn classify(&self, name: &str) -> Option<BlockCategory> {
        let name = &domain::normalise(name);
        if self.allows(name) {
            return None;
        }
        if self.block_all.is_some() {
            return Some(BlockCategory::Custom);
        }
        first_match(&self.block_sources, name).map(|(source, _)| source.category)
    }

    /// Whether `name` is blocked under this policy.
    pub fn blocks(&self, name: &str) -> bool {
        self.classify(name).is_some()
    }

    /// The key of the source that blocks `name`: `None` when not blocked, an
    /// empty key for a pause or a source without a list row.
    pub fn block_list(&self, name: &str) -> Option<Arc<str>> {
        let name = &domain::normalise(name);
        if self.allows(name) {
            return None;
        }
        if self.block_all.is_some() {
            return Some(Arc::from(""));
        }
        first_match(&self.block_sources, name).map(|(source, _)| Arc::clone(&source.key))
    }

    /// Explain why `name` is blocked: the category, the exact rule that matched,
    /// and — for a custom source — the list's display name. The allow sets still
    /// win, so an allow-listed name explains to `None`.
    pub fn explain(&self, name: &str) -> Option<BlockMatch> {
        let name = &domain::normalise(name);
        if self.allows(name) {
            return None;
        }
        if let Some(label) = &self.block_all {
            return Some(BlockMatch {
                category: BlockCategory::Custom,
                rule: "(alle)".to_owned(),
                list: Some(label.clone()),
            });
        }
        first_match(&self.block_sources, name).map(|(source, rule)| BlockMatch {
            category: source.category,
            rule: rule.to_owned(),
            list: match source.category {
                BlockCategory::Custom => Some(source.label.clone()),
                _ => None,
            },
        })
    }
}

/// The live, client-scoped filtering engine the DNS pipeline consults. Holds a
/// global default policy plus a per-device policy for every named device, and
/// resolves a query's client address to the policy that applies — an exact
/// single-address device first, then the most specific range containing it,
/// otherwise the global default. Swapped wholesale on every change (lists,
/// groups, devices, flags) so a dashboard edit takes effect on the next query
/// without a restart.
pub struct PolicyEngine {
    resolved: ArcSwap<Resolved>,
}

/// The resolved snapshot behind the engine. Devices are split into an exact
/// single-address map and a prefix-sorted range list, so resolving a client is
/// a hash lookup and then at most a short scan of the ranges.
#[derive(Default)]
struct Resolved {
    global: Policy,
    by_ip: HashMap<IpAddr, Arc<Policy>>,
    nets: Vec<(ClientMatch, Arc<Policy>)>,
}

impl Default for PolicyEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PolicyEngine {
    /// An engine that blocks nothing: an empty global policy and no devices.
    pub fn new() -> Self {
        Self {
            resolved: ArcSwap::from_pointee(Resolved::default()),
        }
    }

    /// Replace the whole resolved set. `devices` pairs each device's client
    /// matcher with its fully resolved policy; order does not matter, the engine
    /// indexes them by specificity. Among duplicate single addresses the first
    /// wins. Takes effect on the next query.
    pub fn publish(&self, global: Policy, devices: Vec<(ClientMatch, Policy)>) {
        let mut by_ip: HashMap<IpAddr, Arc<Policy>> = HashMap::new();
        let mut nets: Vec<(ClientMatch, Arc<Policy>)> = Vec::new();
        for (matcher, policy) in devices {
            let policy = Arc::new(policy);
            match matcher {
                ClientMatch::Ip(addr) => {
                    by_ip.entry(addr).or_insert(policy);
                }
                net @ ClientMatch::Net { .. } => nets.push((net, policy)),
            }
        }
        // Longest prefix first, so resolution takes the first containing range.
        nets.sort_by_key(|(matcher, _)| std::cmp::Reverse(matcher.prefix_len()));
        self.resolved.store(Arc::new(Resolved {
            global,
            by_ip,
            nets,
        }));
    }

    /// The category that blocks `name` for `client`, or `None`.
    pub fn classify(&self, client: IpAddr, name: &str) -> Option<BlockCategory> {
        self.resolved.load().policy_for(client).classify(name)
    }

    /// Ob `name` fuer `client` per eigener Freigabe frei ist, siehe
    /// [`Policy::allows_name`].
    pub fn allows(&self, client: IpAddr, name: &str) -> bool {
        self.resolved.load().policy_for(client).allows_name(name)
    }

    /// Whether `name` is blocked for `client`.
    pub fn blocks(&self, client: IpAddr, name: &str) -> bool {
        self.classify(client, name).is_some()
    }

    /// The key of the list that blocks `name` for `client`, see
    /// [`Policy::block_list`]. `None` when not blocked.
    pub fn block_list(&self, client: IpAddr, name: &str) -> Option<Arc<str>> {
        self.resolved.load().policy_for(client).block_list(name)
    }

    /// Explain why `name` is blocked for `client`, ignoring nothing — the
    /// resolved policy already reflects every active flag and list.
    pub fn explain(&self, client: IpAddr, name: &str) -> Option<BlockMatch> {
        self.resolved.load().policy_for(client).explain(name)
    }
}

impl Resolved {
    /// The policy that governs `client`: an exact device match first, then the
    /// most specific range containing it, otherwise the global default.
    fn policy_for(&self, client: IpAddr) -> &Policy {
        // An IPv4-mapped IPv6 peer is the IPv4 device.
        let client = client.to_canonical();
        if let Some(policy) = self.by_ip.get(&client) {
            return policy;
        }
        self.nets
            .iter()
            .find(|(matcher, _)| matcher.contains(client))
            .map(|(_, policy)| policy.as_ref())
            .unwrap_or(&self.global)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag(on: bool) -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(on))
    }

    fn blocker(ads_on: bool, malware_on: bool) -> Blocker {
        Blocker::new(
            DomainSet::from_rules("ads.example\n"),
            flag(ads_on),
            DomainSet::from_rules("malware.example\n"),
            flag(malware_on),
        )
    }

    #[test]
    fn blocks_only_enabled_categories() {
        let b = blocker(true, false);
        assert_eq!(b.classify("ads.example"), Some(BlockCategory::AdsTrackers));
        assert_eq!(
            b.classify("sub.ads.example"),
            Some(BlockCategory::AdsTrackers)
        );
        assert_eq!(b.classify("malware.example"), None, "malware flag is off");
        assert_eq!(b.classify("allowed.example"), None);
    }

    #[test]
    fn flags_take_effect_live() {
        let ads_on = flag(false);
        let b = Blocker::new(
            DomainSet::from_rules("ads.example\n"),
            ads_on.clone(),
            DomainSet::new(),
            flag(false),
        );
        assert!(!b.blocks("ads.example"));
        ads_on.store(true, Ordering::Relaxed);
        assert!(
            b.blocks("ads.example"),
            "flip without rebuilding the blocker"
        );
    }

    #[test]
    fn malware_is_reported_ahead_of_ads() {
        let b = Blocker::new(
            DomainSet::from_rules("both.example\n"),
            flag(true),
            DomainSet::from_rules("both.example\n"),
            flag(true),
        );
        assert_eq!(b.classify("both.example"), Some(BlockCategory::Malware));
    }

    #[test]
    fn bundled_lists_load_and_match() {
        let b = Blocker::with_bundled_lists(flag(true), flag(true));
        assert!(b.ads_len() > 10, "ads starter list should be non-trivial");
        assert!(b.malware_len() >= 1);
        // A domain from the shipped ads list and a sub-domain of it.
        assert!(b.blocks("doubleclick.net"));
        assert!(b.blocks("ad.doubleclick.net"));
        // An ordinary name is left alone.
        assert!(!b.blocks("example.com"));
    }

    #[test]
    fn disabled_blocker_allows_everything() {
        let b = Blocker::with_bundled_lists(flag(false), flag(false));
        assert!(!b.blocks("doubleclick.net"));
    }

    #[test]
    fn allow_list_overrides_every_block_list() {
        let b = Blocker::with_bundled_lists(flag(true), flag(true));
        assert!(b.blocks("doubleclick.net"), "blocked before allow-listing");

        b.set_allow(Arc::new(DomainSet::from_rules("doubleclick.net\n")));
        assert!(!b.blocks("doubleclick.net"), "allow list wins");
        assert!(!b.blocks("ad.doubleclick.net"), "and covers sub-domains");
        assert_eq!(b.classify("doubleclick.net"), None);
        // explain also respects the allow list.
        assert_eq!(b.explain("doubleclick.net"), None);
    }

    #[test]
    fn custom_block_list_is_always_on_and_live() {
        // Both bundled categories off, so only the custom list can block.
        let b = blocker(false, false);
        assert!(!b.blocks("tracker.test"));

        b.set_block_sources(vec![BlockSource {
            category: BlockCategory::Custom,
            label: "Eigene Blockliste".into(),
            key: "".into(),
            set: Arc::new(DomainSet::from_rules("tracker.test\n")),
        }]);
        assert_eq!(b.classify("tracker.test"), Some(BlockCategory::Custom));
        assert_eq!(b.classify("a.tracker.test"), Some(BlockCategory::Custom));
        assert_eq!(BlockCategory::Custom.as_str(), "custom");

        // Clearing it stops blocking, live.
        b.set_block_sources(vec![]);
        assert!(!b.blocks("tracker.test"));
    }

    #[test]
    fn explain_names_the_specific_block_source() {
        let b = blocker(false, false);
        b.set_block_sources(vec![
            BlockSource {
                category: BlockCategory::Custom,
                label: "Eigene Blockliste".into(),
                key: "".into(),
                set: Arc::new(DomainSet::from_rules("mine.test\n")),
            },
            BlockSource {
                category: BlockCategory::Custom,
                label: "Hagezi Normal".into(),
                key: "".into(),
                set: Arc::new(DomainSet::from_rules("ads.feed.test\n")),
            },
        ]);

        let m = b.explain("x.ads.feed.test").expect("on the feed");
        assert_eq!(m.category, BlockCategory::Custom);
        assert_eq!(m.list.as_deref(), Some("Hagezi Normal"));
        assert_eq!(m.rule, "ads.feed.test", "reports the parent rule that hit");

        let m = b.explain("mine.test").expect("on the own list");
        assert_eq!(m.list.as_deref(), Some("Eigene Blockliste"));
    }

    #[test]
    fn allow_list_beats_custom_block_for_the_same_name() {
        let b = blocker(false, false);
        b.set_block_sources(vec![BlockSource {
            category: BlockCategory::Custom,
            label: "Eigene Blockliste".into(),
            key: "".into(),
            set: Arc::new(DomainSet::from_rules("intra.test\n")),
        }]);
        b.set_allow(Arc::new(DomainSet::from_rules("intra.test\n")));
        assert!(!b.blocks("intra.test"), "allow wins over custom block");
    }

    #[test]
    fn explain_names_the_list_and_rule_regardless_of_flags() {
        // Both flags off, yet explain still reports why a name is on a list.
        let b = blocker(false, false);
        let m = b.explain("sub.ads.example").expect("on the ads list");
        assert_eq!(m.category, BlockCategory::AdsTrackers);
        assert_eq!(m.category.as_str(), "ads");
        assert_eq!(m.rule, "ads.example", "reports the parent rule that hit");

        let m = b.explain("malware.example").expect("on the malware list");
        assert_eq!(m.category, BlockCategory::Malware);

        assert_eq!(b.explain("allowed.example"), None);
    }

    // --- Policy and the client-scoped PolicyEngine ---

    fn source(category: BlockCategory, label: &str, rules: &str) -> BlockSource {
        BlockSource {
            category,
            label: label.to_owned(),
            key: label.into(),
            set: Arc::new(DomainSet::from_rules(rules)),
        }
    }

    /// A policy from allow rules (none when empty) and block sources, sharing
    /// the base allow set the way production code does.
    fn policy(allow: &str, sources: Vec<BlockSource>) -> Policy {
        Policy::new(
            Arc::new(DomainSet::from_rules(allow)),
            DomainSet::new(),
            sources,
        )
    }

    #[test]
    fn policy_allow_wins_and_reports_the_source_category() {
        let guarded = policy(
            "safe.example\n",
            vec![
                source(BlockCategory::Malware, "Malware", "evil.example\n"),
                source(BlockCategory::Custom, "Eigene Blockliste", "ads.example\n"),
            ],
        );
        assert_eq!(
            guarded.classify("evil.example"),
            Some(BlockCategory::Malware)
        );
        assert_eq!(
            guarded.classify("x.ads.example"),
            Some(BlockCategory::Custom)
        );
        // The allow set wins even when a block source would catch the name.
        let overridden = policy(
            "ads.example\n",
            vec![source(
                BlockCategory::Custom,
                "Eigene Blockliste",
                "ads.example\n",
            )],
        );
        assert_eq!(overridden.classify("ads.example"), None, "allow wins");
        assert!(overridden.explain("ads.example").is_none());
    }

    fn view_source(index: &Arc<FeedIndex>, bit: usize, key: &str) -> BlockSource {
        BlockSource {
            category: BlockCategory::Custom,
            label: key.to_owned(),
            key: key.into(),
            set: Arc::new(index.view(bit)),
        }
    }

    #[test]
    fn shared_index_sources_keep_order_and_attribution() {
        let mut builder = FeedIndexBuilder::new(3, 0, 0);
        for (bit, text) in [
            "ads.example
both.example
",
            "both.example
example.org
",
            "late.example
",
        ]
        .iter()
        .enumerate()
        {
            for line in text.lines() {
                builder.add_rule(bit, line);
            }
        }
        let index = builder.finish();
        // Reihenfolge: eigene Liste (eigene Menge) vor den Feeds, Feed 1 vor Feed 0.
        let p = policy(
            "allowed.example.org
",
            vec![
                source(
                    BlockCategory::Custom,
                    "own",
                    "mine.example
",
                ),
                view_source(&index, 1, "feed-1"),
                view_source(&index, 0, "feed-0"),
            ],
        );
        assert_eq!(p.block_list("mine.example").as_deref(), Some("own"));
        assert_eq!(p.block_list("x.both.example").as_deref(), Some("feed-1"));
        assert_eq!(p.block_list("ads.example").as_deref(), Some("feed-0"));
        assert_eq!(
            p.block_list("late.example"),
            None,
            "feed 2 not in this policy"
        );
        assert_eq!(p.block_list("allowed.example.org"), None);
        let hit = p.explain("deep.sub.example.org").unwrap();
        assert_eq!(hit.rule, "example.org");
        assert_eq!(hit.list.as_deref(), Some("feed-1"));

        let blocker = Blocker::new(
            DomainSet::new(),
            Arc::default(),
            DomainSet::new(),
            Arc::default(),
        );
        blocker.set_block_sources(vec![
            view_source(&index, 2, "feed-2"),
            view_source(&index, 0, "feed-0"),
        ]);
        assert_eq!(
            blocker.explain("late.example").unwrap().list.as_deref(),
            Some("feed-2")
        );
        assert_eq!(
            blocker.explain("both.example").unwrap().list.as_deref(),
            Some("feed-0")
        );
        assert!(blocker.explain("example.org").is_none());
    }

    fn one_feed_index(text: &str) -> Arc<FeedIndex> {
        let mut builder = FeedIndexBuilder::new(1, 0, 0);
        for line in text.lines() {
            builder.add_rule(0, line);
        }
        builder.finish()
    }

    #[test]
    fn views_on_two_indexes_and_many_suffix_hits() {
        let a = one_feed_index(
            "x.example
",
        );
        let b = one_feed_index(
            "y.example
",
        );
        let p = policy(
            "",
            vec![
                view_source(&a, 0, "a"),
                view_source(&b, 0, "b"),
                view_source(&a, 0, "a2"),
            ],
        );
        assert_eq!(p.block_list("y.example").as_deref(), Some("b"));
        assert_eq!(p.block_list("q.x.example").as_deref(), Some("a"));

        // 20 Suffixe im Index: Ueberlauf, Rueckfall auf Einzel-Lookup.
        let labels: Vec<String> = (0..20).map(|i| format!("l{i}")).collect();
        let name = format!("{}.example", labels.join("."));
        let rules: String = (0..20)
            .map(|i| {
                format!(
                    "{}.example
",
                    labels[i..].join(".")
                )
            })
            .collect();
        let deep = one_feed_index(&rules);
        let p = policy("", vec![view_source(&deep, 0, "deep")]);
        let hit = p.explain(&name).unwrap();
        assert_eq!(hit.rule, name);
        assert_eq!(hit.list.as_deref(), Some("deep"));
    }

    #[test]
    fn block_list_reports_the_first_matching_source_key() {
        let p = policy(
            "safe.example\n",
            vec![
                source(BlockCategory::Malware, "malware", "evil.example\n"),
                source(
                    BlockCategory::Custom,
                    "sub-1",
                    "ads.example\nevil.example\n",
                ),
            ],
        );
        assert_eq!(p.block_list("evil.example").as_deref(), Some("malware"));
        assert_eq!(p.block_list("x.ads.example").as_deref(), Some("sub-1"));
        assert_eq!(p.block_list("safe.example"), None);
        assert_eq!(p.block_list("other.example"), None);
        let paused = p.into_paused("Abend".to_owned());
        assert_eq!(paused.block_list("other.example").as_deref(), Some(""));

        let engine = PolicyEngine::new();
        engine.publish(
            policy(
                "",
                vec![source(BlockCategory::Custom, "sub-2", "t.example\n")],
            ),
            vec![],
        );
        let client: IpAddr = "10.0.0.1".parse().unwrap();
        assert_eq!(
            engine.block_list(client, "t.example").as_deref(),
            Some("sub-2")
        );
        assert_eq!(engine.block_list(client, "u.example"), None);
    }

    #[test]
    fn policy_explain_names_the_list_only_for_custom() {
        let policy = policy(
            "",
            vec![
                source(BlockCategory::Malware, "Malware", "evil.example\n"),
                source(BlockCategory::Custom, "Hagezi", "ads.feed\n"),
            ],
        );
        assert_eq!(policy.explain("evil.example").unwrap().list, None);
        assert_eq!(
            policy.explain("x.ads.feed").unwrap().list.as_deref(),
            Some("Hagezi")
        );
    }

    #[test]
    fn paused_policy_blocks_everything_but_the_allow_set() {
        // A normal policy, then paused: it now blocks any name, yet the allow set
        // still wins and the block reports the schedule's label.
        let policy = policy(
            "school.example\n",
            vec![source(BlockCategory::Custom, "Eigene", "ads.example\n")],
        )
        .into_paused("Schlafenszeit".to_owned());

        assert_eq!(
            policy.classify("anything.example"),
            Some(BlockCategory::Custom),
            "a pause blocks every name"
        );
        assert!(policy.blocks("news.example"));
        assert_eq!(
            policy.classify("school.example"),
            None,
            "allow pierces the pause"
        );

        let hit = policy
            .explain("games.example")
            .expect("blocked by the pause");
        assert_eq!(hit.category, BlockCategory::Custom);
        assert_eq!(hit.list.as_deref(), Some("Schlafenszeit"));
        assert!(
            policy.explain("school.example").is_none(),
            "allow still wins"
        );
    }

    #[test]
    fn engine_allows_reports_each_scope() {
        let engine = PolicyEngine::new();
        let global = Policy::new(
            Arc::new(DomainSet::from_rules(
                "global.example
",
            )),
            DomainSet::new(),
            vec![],
        );
        let device = Policy::new(
            Arc::new(DomainSet::from_rules(
                "global.example
",
            )),
            DomainSet::from_rules(
                "device.example
",
            ),
            vec![],
        )
        .into_paused("Pause".to_owned());
        let matcher = justdns_clients::parse_target("10.0.0.7").unwrap();
        engine.publish(global, vec![(matcher, device)]);
        let dev: IpAddr = "10.0.0.7".parse().unwrap();
        let other: IpAddr = "10.0.0.8".parse().unwrap();
        assert!(engine.allows(dev, "WWW.Global.Example."));
        assert!(engine.allows(dev, "cdn.device.example"));
        assert!(engine.allows(other, "global.example"));
        assert!(!engine.allows(other, "device.example"), "device scope only");
        assert!(!engine.allows(dev, "other.example"));
    }

    #[test]
    fn feed_allows_lift_list_blocks_but_not_the_security_layers() {
        // Basis = eigene Eintraege + Abo; eigene allein = own.example.
        let p = Policy::new(
            Arc::new(DomainSet::from_rules(
                "own.example
feed.example
",
            )),
            DomainSet::new(),
            vec![source(
                BlockCategory::Custom,
                "Liste",
                "own.example
feed.example
",
            )],
        )
        .with_own_allow(Arc::new(DomainSet::from_rules(
            "own.example
",
        )));
        assert!(!p.blocks("feed.example"), "Abo hebt Listenblock auf");
        assert!(!p.blocks("own.example"));
        assert!(p.allows_name("www.own.example"));
        assert!(
            !p.allows_name("feed.example"),
            "Abo hebt keine Sicherheitsschicht auf"
        );
    }

    #[test]
    fn engine_unknown_client_falls_back_to_global() {
        let engine = PolicyEngine::new();
        let global = policy(
            "",
            vec![source(BlockCategory::Custom, "Global", "blocked.example\n")],
        );
        engine.publish(global, vec![]);
        let client = "10.0.0.5".parse().unwrap();
        assert!(engine.blocks(client, "blocked.example"));
        assert!(!engine.blocks(client, "open.example"));
    }

    #[test]
    fn engine_device_policy_overrides_global_for_that_client() {
        let engine = PolicyEngine::new();
        let global = policy(
            "",
            vec![source(BlockCategory::Custom, "Global", "ads.example\n")],
        );
        // The device both un-blocks ads (empty block set) by having its own
        // resolved policy and blocks a name of its own instead.
        let device = policy(
            "",
            vec![source(BlockCategory::Custom, "Kids", "games.example\n")],
        );
        let matcher = justdns_clients::parse_target("192.168.20.10").unwrap();
        engine.publish(global, vec![(matcher, device)]);

        let kid = "192.168.20.10".parse().unwrap();
        let other = "192.168.20.11".parse().unwrap();
        // The named device gets its own policy ...
        assert!(engine.blocks(kid, "games.example"));
        assert!(!engine.blocks(kid, "ads.example"));
        // ... while everyone else still falls to the global default.
        assert!(engine.blocks(other, "ads.example"));
        assert!(!engine.blocks(other, "games.example"));
    }

    #[test]
    fn engine_matches_an_ipv4_mapped_client_to_its_ipv4_device() {
        let engine = PolicyEngine::new();
        let device = policy(
            "",
            vec![source(BlockCategory::Custom, "Kids", "games.example\n")],
        );
        let matcher = justdns_clients::parse_target("192.168.20.10").unwrap();
        engine.publish(policy("", vec![]), vec![(matcher, device)]);

        let mapped = "::ffff:192.168.20.10".parse().unwrap();
        assert!(engine.blocks(mapped, "games.example"));
    }

    #[test]
    fn engine_prefers_the_most_specific_device_match() {
        let engine = PolicyEngine::new();
        let global = policy("", vec![]);
        let range = policy(
            "",
            vec![source(BlockCategory::Custom, "Guest range", "r.example\n")],
        );
        let host = policy(
            "",
            vec![source(BlockCategory::Custom, "Guest host", "h.example\n")],
        );
        engine.publish(
            global,
            vec![
                (
                    justdns_clients::parse_target("192.168.30.0/24").unwrap(),
                    range,
                ),
                (
                    justdns_clients::parse_target("192.168.30.10").unwrap(),
                    host,
                ),
            ],
        );
        let host_ip = "192.168.30.10".parse().unwrap();
        let range_ip = "192.168.30.20".parse().unwrap();
        // The exact host uses the host policy, not the enclosing range.
        assert!(engine.blocks(host_ip, "h.example"));
        assert!(!engine.blocks(host_ip, "r.example"));
        // Another address in the range uses the range policy.
        assert!(engine.blocks(range_ip, "r.example"));
    }
}
