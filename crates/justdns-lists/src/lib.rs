// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! User-managed domain lists: the dashboard's allow and block entries, their
//! subscriptions to external feeds, and a curated catalogue of one-click lists.
//!
//! This crate owns the *management and persistence* of lists; the matching
//! itself lives in [`justdns_filter`]. The [`ListStore`] keeps the user's own
//! entries and subscriptions in a JSON file on the data volume, caches each
//! fetched feed beside it, and merges everything into the live [`Blocker`] so a
//! change takes effect on the next query without a restart.
//!
//! [`Blocker`]: justdns_filter::Blocker

mod presets;
mod store;

// Der Guard liegt in einem eigenen Crate, damit ein Leser wie die Uebernahme
// ihn ohne die Listen bekommt; hier bleibt er weiter erreichbar.
pub use justdns_netguard::{
    guarded_agent_with, host_is_disallowed, host_is_ssrf_target, is_disallowed_ip, is_ssrf_target,
};
pub use presets::{Preset, preset, presets};
pub use store::{
    BlockFeedEntry, CustomList, CustomListRefreshResult, CustomListView, JustListEntry,
    JustListFile, ListEntry, ListError, ListObject, ListStore, ListsView, OWN_BLOCK_KEY,
    PresetView, RefreshOutcome, ResolvedLists, Subscription, UserLists,
};

use serde::{Deserialize, Serialize};

/// Whether a list adds names to the allow set, the block set, or the phishing
/// detector's warn set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListKind {
    /// Names that must never be blocked (an allow list wins over every block).
    Allow,
    /// Names to block.
    Block,
    /// Names the phishing detector treats as newly-registered-domain warnings.
    /// A warn feed never enters the blocking policy: the binary hands its resolved
    /// set to the [`PhishingDetector`], which warns or blocks per the user's
    /// phishing settings, not per the list.
    ///
    /// [`PhishingDetector`]: justdns_filter::PhishingDetector
    Warn,
    /// IPv4 addresses and CIDR ranges to block in resolver answers. Entries are
    /// response IPs, not names: when an answer resolves to one of them the whole
    /// answer is refused. Routed to the [`IpSet`], never to the domain blocker.
    ///
    /// [`IpSet`]: justdns_filter::IpSet
    #[serde(rename = "blockip")]
    BlockIp,
    /// A kind written by a newer release. Kept on disk as written, ignored by
    /// every set. Only produced when loading a subscription, never from the API.
    #[serde(skip)]
    Unknown,
}
