// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Local DNS rewrites: hostnames the resolver answers itself from a fixed IP,
//! instead of forwarding them upstream.
//!
//! A rewrite maps one exact name to one or more IP addresses (for example
//! `nas.home` → `192.168.20.5`). The resolver answers a matching A query with
//! the IPv4 addresses and a matching AAAA query with the IPv6 ones; any other
//! name falls through to the normal cache and upstream path.
//!
//! This crate owns both the live lookup table the DNS pipeline reads per query
//! ([`Rewriter`], swapped atomically so an edit takes effect at once) and the
//! persistence of the user's entries ([`RewriteStore`], a JSON file on the data
//! volume). It mirrors the split between [`justdns_filter`] and `justdns_lists`.

mod store;

pub use store::{RewriteError, RewriteStore, RewritesView};

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};

use arc_swap::ArcSwap;
use serde::{Deserialize, Serialize};

/// One rewrite: an exact name and the addresses it resolves to. Serialised in
/// camelCase to match the dashboard's JSON directly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rewrite {
    /// The name this rewrite answers, already normalised (lowercase, no trailing
    /// dot).
    pub name: String,
    /// The addresses the name resolves to. IPv4 addresses answer A queries,
    /// IPv6 addresses answer AAAA queries.
    pub ips: Vec<IpAddr>,
    /// Names of the reusable address objects (aliases) this rewrite points at,
    /// resolved to each object's current addresses when the live table is built —
    /// so changing one object updates every rewrite that references it. A rewrite
    /// answers with its own `ips` plus every referenced object's.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// Whether the rewrite is active. A disabled entry stays in the list and the
    /// file but is left out of the live table, so the name falls through to the
    /// normal upstream path until it is switched on again.
    #[serde(default = "enabled_default")]
    pub enabled: bool,
    /// Linked certificate.
    #[serde(flatten)]
    pub cert: CertLink,
}

/// Certificate linked to a name: a stored one or a JustACME order, at most one.
/// Informational, the DNS answer stays the same.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CertLink {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acme_order_id: Option<String>,
}

const MAX_LINK_ID: usize = 64;

impl CertLink {
    pub fn is_empty(&self) -> bool {
        self.cert_id.is_none() && self.acme_order_id.is_none()
    }

    /// Blank ids dropped; `None` for a bad id or both kinds set.
    pub fn cleaned(&self) -> Option<CertLink> {
        fn one(value: &Option<String>) -> Result<Option<String>, ()> {
            match value.as_deref().map(str::trim) {
                None | Some("") => Ok(None),
                Some(id)
                    if id.len() <= MAX_LINK_ID
                        && id
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') =>
                {
                    Ok(Some(id.to_owned()))
                }
                Some(_) => Err(()),
            }
        }
        let link = CertLink {
            cert_id: one(&self.cert_id).ok()?,
            acme_order_id: one(&self.acme_order_id).ok()?,
        };
        (link.cert_id.is_none() || link.acme_order_id.is_none()).then_some(link)
    }
}

/// A rewrite with no stored `enabled` flag is active.
fn enabled_default() -> bool {
    true
}

/// A reusable address object: a short name that stands for one or more IP
/// addresses. A rewrite can point at an object by name instead of repeating the
/// address, and changing the object's addresses updates every rewrite that
/// references it. Serialised in camelCase to match the dashboard's JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Alias {
    /// The object's name, already normalised (lowercase), used by rewrites to
    /// reference it.
    pub name: String,
    /// The addresses the object stands for. A referencing rewrite answers A
    /// queries from the IPv4 ones and AAAA queries from the IPv6 ones.
    pub ips: Vec<IpAddr>,
}

/// The compiled lookup table: normalised name → resolved addresses. Built fresh
/// on every change (alias references already resolved to concrete IPs) and
/// swapped into the live [`Rewriter`] in one step.
#[derive(Debug, Default)]
struct RewriteTable {
    by_name: HashMap<String, Vec<IpAddr>>,
}

/// One SRV answer a module serves (JustPort): port and target host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SrvRecord {
    pub priority: u16,
    pub weight: u16,
    pub port: u16,
    /// Target host, normalised.
    pub target: String,
}

/// What one module owns: address names and SRV names.
#[derive(Clone, Debug, Default)]
struct ManagedPart {
    by_name: HashMap<String, Vec<IpAddr>>,
    srv: HashMap<String, Vec<SrvRecord>>,
}

/// All module-owned names, merged for the lookup.
#[derive(Debug, Default)]
struct ManagedTable {
    by_name: HashMap<String, Vec<IpAddr>>,
    srv: HashMap<String, Vec<SrvRecord>>,
}

/// The live rewrite table the DNS pipeline reads on every query. Lock-free: an
/// edit builds a new table and swaps it in, so a lookup never waits on a writer.
#[derive(Debug, Default)]
pub struct Rewriter {
    table: ArcSwap<RewriteTable>,
    /// Names other modules own (JustHome, JustPort), merged. A manual rewrite wins.
    managed: ArcSwap<ManagedTable>,
    /// Per module parts, source of `managed`. Writers only.
    parts: Mutex<BTreeMap<String, ManagedPart>>,
    /// Address objects by name, for JustZone entries that point at them.
    aliases: ArcSwap<HashMap<String, Vec<IpAddr>>>,
}

impl Rewriter {
    /// An empty rewriter — nothing is answered locally until entries are added.
    pub fn new() -> Self {
        Self {
            table: ArcSwap::from_pointee(RewriteTable::default()),
            managed: ArcSwap::from_pointee(ManagedTable::default()),
            parts: Mutex::new(BTreeMap::new()),
            aliases: ArcSwap::from_pointee(HashMap::new()),
        }
    }

    /// Current addresses of address object `name`.
    pub fn alias_ips(&self, name: &str) -> Option<Vec<IpAddr>> {
        self.aliases.load().get(name).cloned()
    }

    /// Names of all address objects.
    pub fn alias_names(&self) -> Vec<String> {
        self.aliases.load().keys().cloned().collect()
    }

    /// Replace the address objects other modules resolve against.
    pub fn set_aliases<I>(&self, aliases: I)
    where
        I: IntoIterator<Item = (String, Vec<IpAddr>)>,
    {
        self.aliases.store(Arc::new(aliases.into_iter().collect()));
    }

    /// The addresses `name` resolves to locally, or `None` if it has no rewrite.
    /// The name is normalised before the lookup, so a trailing dot or odd case
    /// from the wire still matches a stored entry.
    pub fn lookup(&self, name: &str) -> Option<Vec<IpAddr>> {
        let normalised = normalise(name);
        if let Some(ips) = self.table.load().by_name.get(&normalised) {
            return Some(ips.clone());
        }
        self.managed.load().by_name.get(&normalised).cloned()
    }

    /// Replace the names module `owner` serves. Kept apart from the manual table,
    /// so a rewrite save never drops them and they never show up as manual
    /// rewrites. Other modules' names stay.
    pub fn set_managed<I>(&self, owner: &str, entries: I)
    where
        I: IntoIterator<Item = (String, Vec<IpAddr>)>,
    {
        let by_name: HashMap<String, Vec<IpAddr>> = entries
            .into_iter()
            .map(|(name, ips)| (normalise(&name), ips))
            .filter(|(_, ips)| !ips.is_empty())
            .collect();
        self.update_part(owner, |part| part.by_name = by_name);
    }

    /// Replace the SRV names module `owner` serves (full owner name, e.g.
    /// `_minecraft._tcp.mc.justdns`).
    pub fn set_managed_srv<I>(&self, owner: &str, entries: I)
    where
        I: IntoIterator<Item = (String, SrvRecord)>,
    {
        let mut srv: HashMap<String, Vec<SrvRecord>> = HashMap::new();
        for (name, mut record) in entries {
            record.target = normalise(&record.target);
            srv.entry(normalise(&name)).or_default().push(record);
        }
        self.update_part(owner, |part| part.srv = srv);
    }

    /// The SRV records module-owned `name` answers with, if any.
    pub fn lookup_srv(&self, name: &str) -> Option<Vec<SrvRecord>> {
        self.managed.load().srv.get(&normalise(name)).cloned()
    }

    /// Whether `name` is served by a module other than `owner`.
    pub fn managed_by_other(&self, owner: &str, name: &str) -> bool {
        let name = normalise(name);
        self.parts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|(key, part)| key != owner && part.by_name.contains_key(&name))
    }

    fn update_part(&self, owner: &str, change: impl FnOnce(&mut ManagedPart)) {
        let mut parts = self.parts.lock().unwrap_or_else(PoisonError::into_inner);
        change(parts.entry(owner.to_owned()).or_default());
        parts.retain(|_, part| !part.by_name.is_empty() || !part.srv.is_empty());
        // First owner (sorted) wins a name clash; the API refuses clashes anyway.
        let mut merged = ManagedTable::default();
        for part in parts.values() {
            for (name, ips) in &part.by_name {
                merged
                    .by_name
                    .entry(name.clone())
                    .or_insert_with(|| ips.clone());
            }
            for (name, records) in &part.srv {
                merged
                    .srv
                    .entry(name.clone())
                    .or_insert_with(|| records.clone());
            }
        }
        self.managed.store(Arc::new(merged));
    }

    /// Whether `name` has a manual rewrite (enabled), ignoring managed names.
    pub fn has_manual(&self, name: &str) -> bool {
        self.table.load().by_name.contains_key(&normalise(name))
    }

    /// Replace the whole table from already-resolved `(name, ips)` pairs. The
    /// store resolves each rewrite's own addresses and its alias references to
    /// concrete IPs before calling this, so the live table only ever holds plain
    /// addresses and a lookup stays a single map hit.
    pub fn set_resolved<I>(&self, entries: I)
    where
        I: IntoIterator<Item = (String, Vec<IpAddr>)>,
    {
        let by_name: HashMap<String, Vec<IpAddr>> = entries.into_iter().collect();
        self.table.store(Arc::new(RewriteTable { by_name }));
    }

    /// Replace the whole table from `rewrites`, skipping disabled ones. A
    /// convenience for callers with no address objects to resolve (tests and the
    /// pipeline); it ignores the `aliases` field.
    pub fn set(&self, rewrites: &[Rewrite]) {
        self.set_resolved(
            rewrites
                .iter()
                .filter(|rewrite| rewrite.enabled)
                .map(|rewrite| (rewrite.name.clone(), rewrite.ips.clone())),
        );
    }

    /// How many names currently have a rewrite.
    pub fn len(&self) -> usize {
        self.table.load().by_name.len()
    }

    /// Whether no name is rewritten.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Normalise a name for storage and lookup: trim surrounding space, drop a
/// single trailing dot (the root label as it arrives on the wire) and lowercase
/// it, so `NAS.Home.` and `nas.home` are the same entry.
pub fn normalise(name: &str) -> String {
    name.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// Whether `name` is a usable rewrite target: one or more dot-separated labels,
/// each 1–63 characters of ASCII letters, digits or hyphen, and no leading or
/// trailing hyphen on a label. A single label (for example `router`) is allowed,
/// so short LAN names work.
pub fn valid_host(name: &str) -> bool {
    let name = normalise(name);
    if name.is_empty() || name.len() > 253 {
        return false;
    }
    name.split('.').all(valid_label)
}

fn valid_label(label: &str) -> bool {
    if label.is_empty() || label.len() > 63 {
        return false;
    }
    if label.starts_with('-') || label.ends_with('-') {
        return false;
    }
    label
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Whether `name` is a usable address-object (alias) name: a single label of
/// 1–63 ASCII letters, digits or hyphen, with no leading or trailing hyphen and
/// no dots.
pub fn valid_alias_name(name: &str) -> bool {
    valid_label(&normalise(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn normalise_strips_dot_and_case() {
        assert_eq!(normalise("NAS.Home."), "nas.home");
        assert_eq!(normalise("  Router  "), "router");
    }

    #[test]
    fn valid_host_accepts_lan_names_and_rejects_junk() {
        assert!(valid_host("nas.home"));
        assert!(valid_host("router"));
        assert!(valid_host("git-server.lan."));
        assert!(!valid_host(""));
        assert!(!valid_host("bad_label.home")); // underscore not allowed
        assert!(!valid_host("-leading.home"));
        assert!(!valid_host("has space.home"));
    }

    #[test]
    fn lookup_matches_normalised_name() {
        let rewriter = Rewriter::new();
        rewriter.set(&[Rewrite {
            name: "nas.home".to_owned(),
            ips: vec![
                IpAddr::V4(Ipv4Addr::new(192, 168, 20, 5)),
                IpAddr::V6(Ipv6Addr::LOCALHOST),
            ],
            aliases: Vec::new(),
            enabled: true,
            cert: Default::default(),
        }]);

        // A wire-form name (trailing dot, mixed case) still hits the entry.
        let ips = rewriter.lookup("NAS.Home.").expect("name is rewritten");
        assert_eq!(ips.len(), 2);
        assert!(rewriter.lookup("other.home").is_none());
        assert_eq!(rewriter.len(), 1);
    }

    #[test]
    fn managed_names_resolve_but_manual_rewrite_wins() {
        let rewriter = Rewriter::new();
        let lan = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 5));
        let other = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        rewriter.set_managed(
            "home",
            [
                ("Home.LAN.".to_owned(), vec![lan]),
                ("nas.home".to_owned(), vec![lan]),
                ("empty.lan".to_owned(), Vec::new()),
            ],
        );
        rewriter.set(&[Rewrite {
            name: "nas.home".to_owned(),
            ips: vec![other],
            aliases: Vec::new(),
            enabled: true,
            cert: Default::default(),
        }]);
        assert_eq!(rewriter.lookup("home.lan"), Some(vec![lan]));
        assert_eq!(rewriter.lookup("nas.home"), Some(vec![other]));
        assert!(rewriter.lookup("empty.lan").is_none());
        assert!(rewriter.has_manual("nas.home"));
        assert!(!rewriter.has_manual("home.lan"));
        rewriter.set_managed("home", Vec::new());
        assert!(rewriter.lookup("home.lan").is_none());
    }

    #[test]
    fn managed_owners_do_not_clobber_each_other() {
        let rewriter = Rewriter::new();
        let a = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 5));
        let b = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 6));
        rewriter.set_managed("home", [("home.justdns".to_owned(), vec![a])]);
        rewriter.set_managed("port", [("kino.justdns".to_owned(), vec![b])]);
        assert_eq!(rewriter.lookup("home.justdns"), Some(vec![a]));
        assert_eq!(rewriter.lookup("kino.justdns"), Some(vec![b]));
        assert!(rewriter.managed_by_other("port", "home.justdns"));
        assert!(!rewriter.managed_by_other("home", "home.justdns"));
        rewriter.set_managed("home", Vec::new());
        assert!(rewriter.lookup("home.justdns").is_none());
        assert_eq!(rewriter.lookup("kino.justdns"), Some(vec![b]));
    }

    #[test]
    fn managed_srv_is_served_and_replaced() {
        let rewriter = Rewriter::new();
        let record = SrvRecord {
            priority: 0,
            weight: 5,
            port: 25566,
            target: "MC.justdns.".to_owned(),
        };
        rewriter.set_managed_srv("port", [("_minecraft._tcp.mc.justdns".to_owned(), record)]);
        let got = rewriter
            .lookup_srv("_Minecraft._tcp.MC.justdns.")
            .expect("srv served");
        assert_eq!(got[0].port, 25566);
        assert_eq!(got[0].target, "mc.justdns");
        rewriter.set_managed_srv("port", Vec::new());
        assert!(rewriter.lookup_srv("_minecraft._tcp.mc.justdns").is_none());
    }

    #[test]
    fn disabled_rewrite_is_not_answered() {
        let rewriter = Rewriter::new();
        rewriter.set(&[
            Rewrite {
                name: "on.home".to_owned(),
                ips: vec![IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))],
                aliases: Vec::new(),
                enabled: true,
                cert: Default::default(),
            },
            Rewrite {
                name: "off.home".to_owned(),
                ips: vec![IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2))],
                aliases: Vec::new(),
                enabled: false,
                cert: Default::default(),
            },
        ]);

        assert!(rewriter.lookup("on.home").is_some());
        assert!(
            rewriter.lookup("off.home").is_none(),
            "disabled falls through"
        );
        assert_eq!(rewriter.len(), 1, "only enabled entries are live");
    }
}
