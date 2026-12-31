// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The policy coordinator: fold the global lists, the groups and the devices
//! into the live, client-scoped [`PolicyEngine`] the DNS pipeline consults.
//!
//! The pieces live in three stores — [`ListStore`] owns the lists and feeds,
//! [`ClientStore`] owns the groups and devices, and the [`Settings`] carry the
//! blocked services — so none of them can build the whole picture alone. This
//! module is where they come together: on startup and after every change (each
//! store runs [`rebuild`] through its on-change hook), it resolves one effective
//! policy for the global default and one per device, and publishes them to the
//! engine. Inheritance is folded here, at rebuild time, so the DNS hot path only
//! ever matches against a ready-made policy.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::Arc;

use justdns_clients::{ClientMatch, ClientStore, Device, PolicyDelta, parse_target};
use justdns_config::Settings;
use justdns_filter::{BlockCategory, BlockSource, DomainSet, Policy, PolicyEngine};
use justdns_lists::{ListObject, ListStore};
use justdns_schedule::{EffectMode, Schedule, TargetScope};

/// One blockable service resolved into a ready-to-use block source: its
/// list-object id (`svc:<id>`), its display name and the domains it blocks.
struct ServiceObject {
    id: String,
    name: String,
    set: Arc<DomainSet>,
}

/// The building blocks every scope's policy is assembled from: the global allow
/// set and own block list, the user's block feeds, and the blockable-services
/// catalogue. Built once per rebuild and shared across scopes.
///
/// Every set rides behind an [`Arc`], so assembling a policy is reference
/// counting, not copying — a deep copy per scope is what once pushed a small
/// box past its memory limit when several large lists were switched on.
struct Catalog {
    allow: Arc<DomainSet>,
    /// Eigene globale Freigaben ohne Abos.
    own_allow: Arc<DomainSet>,
    own_block: Arc<DomainSet>,
    feeds: Vec<ListObject>,
    /// The whole compiled-in services catalogue, resolved to domain sets.
    services: Vec<ServiceObject>,
    /// The service ids (bare, e.g. `tiktok`) switched on in the global default.
    blocked_services: Vec<String>,
}

impl Catalog {
    fn build(lists: &ListStore, settings: &Settings, wanted: HashSet<String>) -> Self {
        let resolved = lists.resolved_for(wanted);
        let services = justdns_filter::services()
            .iter()
            .map(|service| ServiceObject {
                id: service.object_id(),
                name: service.name.to_owned(),
                set: Arc::new(service.domain_set()),
            })
            .collect();
        // System-Bypass: JustSpeed-Domains in Basis-Allow, nicht in own_allow
        let allow = if settings.modules.just_speed.enabled
            && settings.modules.just_speed.consent_given
        {
            let mut set = (*resolved.allow).clone();
            for domain in justdns_web::justspeed::SPEED_BYPASS_DOMAINS {
                set.add_allow_rule(domain);
            }
            Arc::new(set)
        } else {
            resolved.allow
        };

        Self {
            allow,
            own_allow: resolved.own_allow,
            own_block: Arc::new(resolved.own_block),
            feeds: resolved.block_feeds,
            services,
            blocked_services: settings.blocked_services.clone(),
        }
    }

    /// The list-object ids on in the global default: every feed per its enabled
    /// flag and the switched-on services.
    fn global_active(&self) -> HashSet<String> {
        let mut ids = HashSet::new();
        for feed in &self.feeds {
            if feed.enabled {
                ids.insert(feed.id.clone());
            }
        }
        for service in &self.services {
            let bare = service
                .id
                .strip_prefix(justdns_filter::SERVICE_PREFIX)
                .unwrap_or(&service.id);
            if self.blocked_services.iter().any(|on| on == bare) {
                ids.insert(service.id.clone());
            }
        }
        ids
    }

    /// Assemble a resolved policy from the set of active list ids, extra ad-hoc
    /// allow domains (from the applicable scopes, plus any global schedule
    /// allows) and extra ad-hoc block sources (already ordered
    /// group-then-device). Block sources are ordered own list, ad-hoc, feeds,
    /// services.
    fn policy(
        &self,
        active: &HashSet<String>,
        extra_allow: &[&[String]],
        extra_block: Vec<BlockSource>,
    ) -> Policy {
        // Only the scope's own additions are built here; the (possibly huge)
        // merged base set is shared behind its Arc.
        let mut allow_extra = DomainSet::new();
        for list in extra_allow {
            for domain in *list {
                allow_extra.add_allow_rules(domain);
            }
        }

        let mut sources = Vec::new();
        if !self.own_block.is_empty() {
            sources.push(BlockSource {
                category: BlockCategory::Custom,
                label: "Eigene Blockliste".to_owned(),
                key: justdns_lists::OWN_BLOCK_KEY.into(),
                set: Arc::clone(&self.own_block),
                rules: Arc::new(justdns_filter::RuleSet::new()),
            });
        }
        sources.extend(extra_block);
        for feed in &self.feeds {
            if active.contains(&feed.id) {
                sources.push(BlockSource {
                    category: BlockCategory::Custom,
                    label: feed.label.clone(),
                    key: feed.id.as_str().into(),
                    set: Arc::clone(&feed.set),
                    rules: Arc::clone(&feed.rules),
                });
            }
        }
        for service in &self.services {
            if active.contains(&service.id) {
                sources.push(BlockSource {
                    category: BlockCategory::Custom,
                    label: service.name.clone(),
                    key: service.id.as_str().into(),
                    set: Arc::clone(&service.set),
                    rules: Arc::new(justdns_filter::RuleSet::new()),
                });
            }
        }

        Policy::new(Arc::clone(&self.allow), allow_extra, sources)
            .with_own_allow(Arc::clone(&self.own_allow))
    }
}

/// Apply a scope's list delta to the running set of active ids: switch on the
/// ones it adds, switch off the ones it disables.
fn apply_delta(active: &mut HashSet<String>, delta: &PolicyDelta) {
    for id in &delta.lists_added {
        active.insert(id.clone());
    }
    for id in &delta.lists_disabled {
        active.remove(id);
    }
}

/// A block source from a scope's ad-hoc block domains, or `None` when it has
/// none. Labelled so the log can name the scope that blocked a query.
fn adhoc_block(label: String, domains: &[String]) -> Option<BlockSource> {
    if domains.is_empty() {
        return None;
    }
    let mut set = DomainSet::new();
    for domain in domains {
        set.add_rules(domain);
    }
    Some(BlockSource {
        category: BlockCategory::Custom,
        label,
        key: "".into(),
        set: Arc::new(set),
        rules: Arc::new(justdns_filter::RuleSet::new()),
    })
}

/// Rebuild every policy from the current lists, groups, devices, flags and the
/// schedules open right now, and publish them to `engine`. The global default
/// applies to any client without a device entry; each device that has a group, a
/// delta of its own, or a schedule aimed at it (or its group) gets a resolved
/// policy that folds global → group → device and then the active schedules.
///
/// A schedule in `active` is assumed open now — the caller filters by the clock in
/// the configured time zone (see [`justdns_schedule::active_now`]). Its effect is
/// either an extra [`PolicyDelta`] or a pause that blocks everything for the scope
/// (the allow set still wins). Devices that carry only a name and have no active
/// schedule are left out — they resolve to the global default.
pub fn rebuild(
    engine: &PolicyEngine,
    lists: &ListStore,
    clients: &ClientStore,
    settings: &Settings,
    active: &[&Schedule],
) {
    let groups = clients.groups();
    let devices_list = clients.view();
    // List ids switched on by a group, device or open schedule.
    let wanted: HashSet<String> = groups
        .iter()
        .map(|g| &g.policy)
        .chain(devices_list.iter().map(|d| &d.policy))
        .chain(active.iter().map(|s| &s.effect.delta))
        .flat_map(|delta| delta.lists_added.iter().cloned())
        .collect();
    let catalog = Catalog::build(lists, settings, wanted);

    // Partition the open schedules by the scope they target. Device targets are
    // normalised to match the stored device targets; one that does not parse is
    // dropped.
    let mut global_scheds: Vec<&Schedule> = Vec::new();
    let mut group_scheds: HashMap<String, Vec<&Schedule>> = HashMap::new();
    let mut device_scheds: HashMap<String, Vec<&Schedule>> = HashMap::new();
    for &schedule in active {
        match schedule.target.scope {
            TargetScope::Global => global_scheds.push(schedule),
            TargetScope::Group => {
                if let Some(id) = &schedule.target.id {
                    group_scheds.entry(id.clone()).or_default().push(schedule);
                }
            }
            TargetScope::Device => {
                if let Some(raw) = &schedule.target.id {
                    if let Some(matcher) = parse_target(raw) {
                        device_scheds
                            .entry(matcher.to_string())
                            .or_default()
                            .push(schedule);
                    }
                }
            }
        }
    }

    // Fold the global schedules once: their list switches seed the global active
    // set (so every device inherits them), their allow domains become an extra
    // set carried by every scope (the shared base stays untouched — sharing it
    // is the whole point), their ad-hoc blocks become sources carried by every
    // scope, and a global pause marks every scope paused.
    let mut global_active = catalog.global_active();
    let mut schedule_allow: Vec<String> = Vec::new();
    let mut global_block: Vec<BlockSource> = Vec::new();
    let mut global_pause: Option<String> = None;
    for &schedule in &global_scheds {
        fold_schedule(
            schedule,
            &mut global_active,
            &mut schedule_allow,
            &mut global_block,
            &mut global_pause,
        );
    }
    let mut global = catalog.policy(&global_active, &[&schedule_allow], global_block.clone());
    if let Some(label) = &global_pause {
        global = global.into_paused(label.clone());
    }

    // Named devices with settings of their own: what a scope without its own
    // settings inherits (the most specific one containing it).
    let settings_sources: Vec<(ClientMatch, &Device)> = devices_list
        .iter()
        .filter(|d| d.group.is_some() || !d.policy.is_empty())
        .filter_map(|d| parse_target(&d.target).map(|m| (m, d)))
        .collect();
    // Device-scope schedules by matcher; each applies to every scope inside it.
    let sched_scopes: Vec<(ClientMatch, &[&Schedule])> = device_scheds
        .iter()
        .filter_map(|(t, s)| parse_target(t).map(|m| (m, s.as_slice())))
        .collect();

    // Resolve one scope: global, then the settings source's group, group
    // schedules and delta, then every device schedule covering the scope,
    // broadest first.
    let resolve = |matcher: ClientMatch| -> Policy {
        let source = settings_sources
            .iter()
            .filter(|(m, _)| covers(*m, matcher))
            .max_by_key(|(m, _)| m.prefix_len())
            .map(|(_, d)| *d);

        let mut active_ids = global_active.clone();
        let mut extra_allow: Vec<&[String]> = vec![&schedule_allow];
        let mut extra_block: Vec<BlockSource> = global_block.clone();
        let mut pause = global_pause.clone();

        // Geraet ohne eigene Gruppe: Freigaben aller umfassenden Bereiche und
        // ihrer Gruppen (auch aktive Gruppen-Zeitplaene) gelten weiter. Mit
        // eigener Gruppe nicht, sonst lockert ein Bereich eine strengere Gruppe.
        if let Some(own) = source.filter(|d| d.group.is_none()) {
            for (m, outer) in &settings_sources {
                if !covers(*m, matcher) || std::ptr::eq(own, *outer) {
                    continue;
                }
                extra_allow.push(&outer.policy.allow);
                let Some(group_id) = &outer.group else {
                    continue;
                };
                if let Some(group) = groups.iter().find(|g| &g.id == group_id) {
                    extra_allow.push(&group.policy.allow);
                }
                for &schedule in group_scheds.get(group_id).into_iter().flatten() {
                    if schedule.effect.mode == EffectMode::Block {
                        extra_allow.push(&schedule.effect.delta.allow);
                    }
                }
            }
        }

        if let Some(device) = source {
            if let Some(group_id) = &device.group {
                if let Some(group) = groups.iter().find(|g| &g.id == group_id) {
                    apply_delta(&mut active_ids, &group.policy);
                    extra_allow.push(&group.policy.allow);
                    if let Some(block) =
                        adhoc_block(format!("Gruppe: {}", group.name), &group.policy.block)
                    {
                        extra_block.push(block);
                    }
                }
                for &schedule in group_scheds.get(group_id).into_iter().flatten() {
                    fold_scope_schedule(
                        schedule,
                        &mut active_ids,
                        &mut extra_allow,
                        &mut extra_block,
                        &mut pause,
                    );
                }
            }
            apply_delta(&mut active_ids, &device.policy);
            extra_allow.push(&device.policy.allow);
            if let Some(block) =
                adhoc_block(format!("Gerät: {}", device.name), &device.policy.block)
            {
                extra_block.push(block);
            }
        }

        let mut covering: Vec<&(ClientMatch, &[&Schedule])> = sched_scopes
            .iter()
            .filter(|(m, _)| covers(*m, matcher))
            .collect();
        covering.sort_by_key(|(m, _)| m.prefix_len());
        for (_, scheds) in covering {
            for &schedule in scheds.iter() {
                fold_scope_schedule(
                    schedule,
                    &mut active_ids,
                    &mut extra_allow,
                    &mut extra_block,
                    &mut pause,
                );
            }
        }

        let mut policy = catalog.policy(&active_ids, &extra_allow, extra_block);
        if let Some(label) = pause {
            policy = policy.into_paused(label);
        }
        policy
    };

    let mut devices = Vec::new();
    for device in &devices_list {
        let in_group_sched = device
            .group
            .as_ref()
            .is_some_and(|g| group_scheds.contains_key(g));
        let in_device_sched = device_scheds.contains_key(&device.target);
        if device.group.is_none() && device.policy.is_empty() && !in_group_sched && !in_device_sched
        {
            continue;
        }
        let Some(matcher) = parse_target(&device.target) else {
            continue;
        };
        devices.push((canonical(matcher), resolve(matcher)));
    }

    // Device schedules aimed at a client that is not a named device still need
    // their own resolved policy, built on the containing named range if any.
    for (matcher, _) in &sched_scopes {
        let target = matcher.to_string();
        if devices_list.iter().any(|d| d.target == target) {
            continue;
        }
        devices.push((canonical(*matcher), resolve(*matcher)));
    }

    engine.publish(global, devices);
}

/// Whether `outer` contains every address of `inner` (equal counts).
fn covers(outer: ClientMatch, inner: ClientMatch) -> bool {
    let (outer, inner) = (canonical(outer), canonical(inner));
    let base = match inner {
        ClientMatch::Ip(addr) => addr,
        ClientMatch::Net { base, .. } => base,
    };
    outer.prefix_len() <= inner.prefix_len() && outer.contains(base)
}

/// Unwrap an IPv4-mapped matcher (`::ffff:a.b.c.d`, `::ffff:0:0/96+`) to plain
/// IPv4, so it matches the address an IPv4 client is seen with.
fn canonical(matcher: ClientMatch) -> ClientMatch {
    match matcher {
        ClientMatch::Ip(addr) => ClientMatch::Ip(addr.to_canonical()),
        ClientMatch::Net {
            base: IpAddr::V6(v6),
            prefix,
        } if prefix >= 96 => match v6.to_ipv4_mapped() {
            Some(v4) => ClientMatch::Net {
                base: IpAddr::V4(v4),
                prefix: prefix - 96,
            },
            None => matcher,
        },
        other => other,
    }
}

/// Fold one active *global* schedule into the global base: list switches into
/// `active`, allow domains into `schedule_allow` (an extra carried by every
/// scope, so the shared base set stays untouched), ad-hoc blocks into
/// `block`, and a pause into `pause` (first pause wins the label).
fn fold_schedule(
    schedule: &Schedule,
    active: &mut HashSet<String>,
    schedule_allow: &mut Vec<String>,
    block: &mut Vec<BlockSource>,
    pause: &mut Option<String>,
) {
    match schedule.effect.mode {
        EffectMode::Pause => {
            pause.get_or_insert_with(|| schedule.name.clone());
        }
        EffectMode::Block => {
            apply_delta(active, &schedule.effect.delta);
            for domain in &schedule.effect.delta.allow {
                schedule_allow.push(domain.clone());
            }
            if let Some(source) = adhoc_block(
                format!("Zeitplan: {}", schedule.name),
                &schedule.effect.delta.block,
            ) {
                block.push(source);
            }
        }
    }
}

/// Fold one active group- or device-scoped schedule into a scope being resolved:
/// list switches into `active`, allow domains referenced into `extra_allow`,
/// ad-hoc blocks into `extra_block`, and a pause into `pause`.
fn fold_scope_schedule<'a>(
    schedule: &'a Schedule,
    active: &mut HashSet<String>,
    extra_allow: &mut Vec<&'a [String]>,
    extra_block: &mut Vec<BlockSource>,
    pause: &mut Option<String>,
) {
    match schedule.effect.mode {
        EffectMode::Pause => {
            pause.get_or_insert_with(|| schedule.name.clone());
        }
        EffectMode::Block => {
            apply_delta(active, &schedule.effect.delta);
            extra_allow.push(&schedule.effect.delta.allow);
            if let Some(source) = adhoc_block(
                format!("Zeitplan: {}", schedule.name),
                &schedule.effect.delta.block,
            ) {
                extra_block.push(source);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::sync::Arc;

    use justdns_clients::{ClientStore, PolicyDelta};
    use justdns_config::Settings;
    use justdns_filter::{Blocker, PolicyEngine};
    use justdns_lists::ListStore;
    use justdns_schedule::{
        Day, EffectMode, Schedule, ScheduleEffect, ScheduleTarget, TargetScope,
    };

    use super::rebuild;

    /// Empty stores on a throwaway data dir, plus the flags both off so only the
    /// schedules decide. Returns the engine and the stores to drive a rebuild.
    fn harness() -> (tempfile::TempDir, ListStore, ClientStore, Settings) {
        let dir = tempfile::tempdir().unwrap();
        let blocker = Arc::new(Blocker::new());
        let lists = ListStore::load(
            dir.path().join("lists.json"),
            dir.path().join("cache"),
            blocker,
        )
        .unwrap();
        let clients = ClientStore::load(dir.path().join("clients.json")).unwrap();
        let settings = Settings::default();
        (dir, lists, clients, settings)
    }

    fn all_days() -> Vec<Day> {
        vec![
            Day::Mon,
            Day::Tue,
            Day::Wed,
            Day::Thu,
            Day::Fri,
            Day::Sat,
            Day::Sun,
        ]
    }

    fn pause(id: &str, name: &str, scope: TargetScope, target_id: Option<&str>) -> Schedule {
        Schedule {
            id: id.to_owned(),
            name: name.to_owned(),
            enabled: true,
            days: all_days(),
            start: "00:00".to_owned(),
            end: "00:00".to_owned(),
            target: ScheduleTarget {
                scope,
                id: target_id.map(str::to_owned),
            },
            effect: ScheduleEffect {
                mode: EffectMode::Pause,
                delta: PolicyDelta::default(),
            },
        }
    }

    #[test]
    fn fresh_install_blocks_nothing() {
        // Ohne hinterlegte Liste wird alles aufgeloest, auch frueher eingebaute Namen.
        let (_dir, lists, clients, settings) = harness();
        let engine = PolicyEngine::new();
        let client: IpAddr = "10.0.0.5".parse().unwrap();
        rebuild(&engine, &lists, &clients, &settings, &[]);

        for name in [
            "doubleclick.net",
            "ad.doubleclick.net",
            "example.com",
            "phishing.example",
        ] {
            assert!(!engine.blocks(client, name), "{name} darf nicht blocken");
            assert!(engine.block_list(client, name).is_none(), "{name}");
        }
    }

    #[test]
    fn feed_rules_with_options_take_effect_on_the_query_path() {
        // Regeln mit Optionen lagen nur im Blocker, den die Oberflaeche nutzt.
        // Jede aufgeloeste Policy bekam einen leeren Regelsatz, also wirkten sie
        // auf dem DNS-Pfad fuer niemanden, auch nicht global.
        let (_dir, lists, clients, settings) = harness();
        let engine = PolicyEngine::new();
        let client: IpAddr = "10.0.0.7".parse().unwrap();

        let id = lists
            .add_subscription(
                "AdGuard",
                "https://example.invalid/ag.txt",
                justdns_lists::ListKind::Block,
            )
            .unwrap();
        // Cache-Datei schreiben, wie es ein echter Abruf taete.
        let cache = _dir.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(
            cache.join(format!("{id}.txt")),
            "||nur-v6.example^$dnstype=AAAA\nplain.example\n||frei.example^\n@@||frei.example^\n",
        )
        .unwrap();
        rebuild(&engine, &lists, &clients, &settings, &[]);

        // $dnstype greift nur beim genannten Record-Typ.
        assert!(
            engine.block_list_ext(client, "nur-v6.example", 28).is_some(),
            "AAAA muss blocken"
        );
        assert!(
            engine.block_list_ext(client, "nur-v6.example", 1).is_none(),
            "A darf nicht blocken"
        );
        // Klartextnamen aus demselben Feed weiterhin.
        assert!(engine.blocks(client, "plain.example"));
        // Die @@-Ausnahme desselben Feeds nimmt den Namen aus.
        assert!(
            engine.block_list_ext(client, "frei.example", 1).is_none(),
            "@@ muss die Sperre desselben Feeds aufheben"
        );
    }

    #[test]
    fn own_block_entry_blocks_a_cname_target_with_own_key() {
        // Eigene Blockliste traegt den Block, den CNAME-Uncloaking nutzt.
        let (_dir, lists, clients, settings) = harness();
        let engine = PolicyEngine::new();
        let client: IpAddr = "10.0.0.6".parse().unwrap();

        lists.add_block("tracker.example", None).unwrap();
        rebuild(&engine, &lists, &clients, &settings, &[]);

        assert_eq!(
            engine
                .block_list_on_answer(client, "cdn.tracker.example")
                .as_deref(),
            Some(justdns_lists::OWN_BLOCK_KEY)
        );
    }

    #[test]
    fn a_pause_does_not_block_on_the_answer_check() {
        // Die Namenspruefung hat die Pause schon angewendet; die Antwort-Pruefung
        // darf einen durchgelassenen Namen nicht nachtraeglich blocken.
        let (_dir, lists, clients, settings) = harness();
        let engine = PolicyEngine::new();
        let client: IpAddr = "10.0.0.7".parse().unwrap();

        let sched = pause("p", "Schlafenszeit", TargetScope::Global, None);
        rebuild(&engine, &lists, &clients, &settings, &[&sched]);
        assert!(
            engine.blocks(client, "example.com"),
            "Pause blockt den Namen"
        );
        assert!(
            engine
                .block_list_on_answer(client, "cdn.example.com")
                .is_none(),
            "Pause blockt nicht noch einmal an der Antwort"
        );
    }

    #[test]
    fn global_pause_blocks_every_client_when_active() {
        let (_dir, lists, clients, settings) = harness();
        let engine = PolicyEngine::new();
        let client: IpAddr = "10.0.0.9".parse().unwrap();

        // No schedules: nothing blocked.
        rebuild(&engine, &lists, &clients, &settings, &[]);
        assert!(!engine.blocks(client, "example.com"));

        // A global pause blocks everyone.
        let sched = pause("p", "Schlafenszeit", TargetScope::Global, None);
        rebuild(&engine, &lists, &clients, &settings, &[&sched]);
        assert!(engine.blocks(client, "example.com"));
        assert!(engine.blocks(client, "anything.test"));
    }

    #[test]
    fn device_pause_blocks_only_its_target_even_if_unnamed() {
        let (_dir, lists, clients, settings) = harness();
        let engine = PolicyEngine::new();
        let target: IpAddr = "192.168.50.5".parse().unwrap();
        let other: IpAddr = "192.168.50.6".parse().unwrap();

        // The target is not a named device, yet a device-scoped pause still gets
        // its own resolved policy.
        let sched = pause("d", "Lernzeit", TargetScope::Device, Some("192.168.50.5"));
        rebuild(&engine, &lists, &clients, &settings, &[&sched]);
        assert!(
            engine.blocks(target, "example.com"),
            "the targeted client is paused"
        );
        assert!(
            !engine.blocks(other, "example.com"),
            "others fall to the open global"
        );
    }

    #[test]
    fn global_schedule_allow_lifts_a_block_for_everyone() {
        // A global schedule's allow domains used to mutate the shared base set;
        // they now ride as a small extra on every scope. Behaviour is unchanged:
        // everyone, named or not, stops being blocked.
        let (_dir, lists, clients, settings) = harness();
        let engine = PolicyEngine::new();
        let named: IpAddr = "192.168.70.10".parse().unwrap();
        let anonymous: IpAddr = "10.0.0.99".parse().unwrap();
        clients
            .set_device_policy(
                "192.168.70.10",
                None,
                PolicyDelta {
                    block: vec!["games.example".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();

        // Without the schedule, games.example is blocked for the named device.
        rebuild(&engine, &lists, &clients, &settings, &[]);
        assert!(engine.blocks(named, "games.example"));

        // A global block-mode schedule whose delta allows games.example lifts
        // the block for the named device and for an unnamed client alike.
        let sched = Schedule {
            id: "ga".to_owned(),
            name: "Ferien".to_owned(),
            enabled: true,
            days: all_days(),
            start: "00:00".to_owned(),
            end: "00:00".to_owned(),
            target: ScheduleTarget {
                scope: TargetScope::Global,
                id: None,
            },
            effect: ScheduleEffect {
                mode: EffectMode::Block,
                delta: PolicyDelta {
                    allow: vec!["games.example".to_owned()],
                    ..Default::default()
                },
            },
        };
        rebuild(&engine, &lists, &clients, &settings, &[&sched]);
        assert!(
            !engine.blocks(named, "games.example"),
            "the schedule's allow lifts the device's own block"
        );
        assert!(
            !engine.blocks(anonymous, "games.example"),
            "the global allow applies to unnamed clients too"
        );
    }

    #[test]
    fn group_block_schedule_adds_a_block_for_members() {
        let (_dir, lists, clients, settings) = harness();
        let group = clients.add_group("Kids", PolicyDelta::default()).unwrap();
        clients
            .set_device_policy("192.168.60.10", Some(&group.id), PolicyDelta::default())
            .unwrap();
        let member: IpAddr = "192.168.60.10".parse().unwrap();
        let engine = PolicyEngine::new();

        let sched = Schedule {
            id: "g".to_owned(),
            name: "Fokus".to_owned(),
            enabled: true,
            days: all_days(),
            start: "00:00".to_owned(),
            end: "00:00".to_owned(),
            target: ScheduleTarget {
                scope: TargetScope::Group,
                id: Some(group.id.clone()),
            },
            effect: ScheduleEffect {
                mode: EffectMode::Block,
                delta: PolicyDelta {
                    block: vec!["youtube.com".to_owned()],
                    ..Default::default()
                },
            },
        };
        // Without the schedule the member is not blocked; with it, youtube is.
        rebuild(&engine, &lists, &clients, &settings, &[]);
        assert!(!engine.blocks(member, "youtube.com"));
        rebuild(&engine, &lists, &clients, &settings, &[&sched]);
        assert!(engine.blocks(member, "youtube.com"));
        assert!(engine.blocks(member, "sub.youtube.com"));
        assert!(
            !engine.blocks(member, "example.com"),
            "only the scheduled name"
        );
    }

    #[test]
    fn global_blocked_service_applies_and_a_device_can_override_it() {
        let (_dir, lists, clients, mut settings) = harness();
        // TikTok is blocked globally; a device blocks YouTube for itself and
        // un-blocks TikTok for itself.
        settings.blocked_services = vec!["tiktok".to_owned()];
        let device: IpAddr = "192.168.70.10".parse().unwrap();
        let other: IpAddr = "192.168.70.11".parse().unwrap();
        clients
            .set_device_policy(
                "192.168.70.10",
                None,
                PolicyDelta {
                    lists_added: vec!["svc:youtube".to_owned()],
                    lists_disabled: vec!["svc:tiktok".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        let engine = PolicyEngine::new();
        rebuild(&engine, &lists, &clients, &settings, &[]);

        // Global default: TikTok blocked, YouTube open, for an unnamed client.
        assert!(engine.blocks(other, "tiktok.com"));
        assert!(engine.blocks(other, "www.tiktok.com"), "sub-domains too");
        assert!(!engine.blocks(other, "youtube.com"));

        // The device flips both: YouTube blocked, TikTok allowed again.
        assert!(engine.blocks(device, "youtube.com"));
        assert!(!engine.blocks(device, "tiktok.com"));
        assert!(!engine.blocks(device, "example.com"));
    }

    fn block_sched(id: &str, target: &str, domain: &str) -> Schedule {
        Schedule {
            effect: ScheduleEffect {
                mode: EffectMode::Block,
                delta: PolicyDelta {
                    block: vec![domain.to_owned()],
                    ..Default::default()
                },
            },
            ..pause(id, id, TargetScope::Device, Some(target))
        }
    }

    /// A named range with a group blocking `games.example`.
    fn kids_range(clients: &ClientStore) {
        let group = clients
            .add_group(
                "Kids",
                PolicyDelta {
                    block: vec!["games.example".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        clients
            .set_device_policy("192.168.80.0/24", Some(&group.id), PolicyDelta::default())
            .unwrap();
    }

    #[test]
    fn device_schedule_inside_a_named_range_keeps_the_range_restrictions() {
        let (_dir, lists, clients, settings) = harness();
        kids_range(&clients);
        let engine = PolicyEngine::new();
        let ip: IpAddr = "192.168.80.7".parse().unwrap();
        let sched = block_sched("s", "192.168.80.7", "video.example");

        rebuild(&engine, &lists, &clients, &settings, &[&sched]);
        assert!(engine.blocks(ip, "video.example"), "schedule applies");
        assert!(
            engine.blocks(ip, "games.example"),
            "range group still applies during the schedule"
        );
        let neighbour: IpAddr = "192.168.80.8".parse().unwrap();
        assert!(engine.blocks(neighbour, "games.example"));
        assert!(!engine.blocks(neighbour, "video.example"));
    }

    #[test]
    fn range_schedule_reaches_named_devices_inside_it() {
        let (_dir, lists, clients, settings) = harness();
        clients
            .set_device_policy(
                "192.168.90.10",
                None,
                PolicyDelta {
                    block: vec!["own.example".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        let engine = PolicyEngine::new();
        let named: IpAddr = "192.168.90.10".parse().unwrap();
        let outside: IpAddr = "192.168.91.10".parse().unwrap();
        let range = pause("r", "Nacht", TargetScope::Device, Some("192.168.90.0/24"));

        rebuild(&engine, &lists, &clients, &settings, &[&range]);
        assert!(
            engine.blocks(named, "anything.example"),
            "range pause reaches it"
        );
        assert!(!engine.blocks(outside, "anything.example"));

        rebuild(&engine, &lists, &clients, &settings, &[]);
        assert!(!engine.blocks(named, "anything.example"));
        assert!(engine.blocks(named, "own.example"));
    }

    #[test]
    fn named_device_without_settings_but_with_a_schedule_keeps_its_range() {
        let (_dir, lists, clients, settings) = harness();
        kids_range(&clients);
        clients
            .set_device_policy("192.168.80.20", None, PolicyDelta::default())
            .ok();
        let engine = PolicyEngine::new();
        let ip: IpAddr = "192.168.80.20".parse().unwrap();
        let sched = block_sched("s", "192.168.80.20", "video.example");
        rebuild(&engine, &lists, &clients, &settings, &[&sched]);
        assert!(engine.blocks(ip, "video.example"));
        assert!(engine.blocks(ip, "games.example"));
    }

    #[test]
    fn ipv4_mapped_device_target_matches_the_ipv4_client() {
        assert_eq!(
            super::canonical(justdns_clients::parse_target("::ffff:10.0.0.5").unwrap()),
            justdns_clients::parse_target("10.0.0.5").unwrap()
        );
        assert_eq!(
            super::canonical(justdns_clients::parse_target("::ffff:10.0.0.0/120").unwrap()),
            justdns_clients::parse_target("10.0.0.0/24").unwrap()
        );
        let v6 = justdns_clients::parse_target("2001:db8::/64").unwrap();
        assert_eq!(super::canonical(v6), v6);
    }

    #[test]
    fn allow_list_still_wins_over_a_blocked_service() {
        let (_dir, lists, clients, mut settings) = harness();
        settings.blocked_services = vec!["youtube".to_owned()];
        lists.add_allow("youtube.com", None).unwrap();
        let client: IpAddr = "10.1.2.3".parse().unwrap();
        let engine = PolicyEngine::new();
        rebuild(&engine, &lists, &clients, &settings, &[]);
        assert!(
            !engine.blocks(client, "youtube.com"),
            "an allow entry pierces a blocked service"
        );
    }

    #[test]
    fn device_and_group_allows_typed_as_url_or_exception_take_effect() {
        let (_dir, lists, clients, settings) = harness();
        lists.add_block("tracker.example", None).unwrap();
        lists.add_block("cdn.example", None).unwrap();
        let group = clients
            .add_group(
                "Buero",
                PolicyDelta {
                    allow: vec!["@@||cdn.example^".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        clients
            .set_device_policy(
                "192.168.20.10",
                Some(&group.id),
                PolicyDelta {
                    allow: vec!["https://www.tracker.example/pfad".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        let engine = PolicyEngine::new();
        rebuild(&engine, &lists, &clients, &settings, &[]);
        let device: IpAddr = "192.168.20.10".parse().unwrap();
        let other: IpAddr = "192.168.20.11".parse().unwrap();
        assert!(!engine.blocks(device, "www.tracker.example"), "URL allow");
        assert!(
            engine.blocks(device, "tracker.example"),
            "only the URL host"
        );
        assert!(
            !engine.blocks(device, "img.cdn.example"),
            "@@ allow on the group"
        );
        assert!(
            engine.blocks(other, "www.tracker.example"),
            "scope stays the device"
        );
    }

    #[test]
    fn host_device_inside_a_range_keeps_the_range_and_group_allows() {
        let (_dir, lists, clients, settings) = harness();
        for domain in [
            "school.example",
            "range.example",
            "game.example",
            "ads.example",
        ] {
            lists.add_block(domain, None).unwrap();
        }
        let group = clients
            .add_group(
                "Kids",
                PolicyDelta {
                    allow: vec!["school.example".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        clients
            .set_device_policy(
                "192.168.80.0/24",
                Some(&group.id),
                PolicyDelta {
                    allow: vec!["range.example".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        // Benanntes Host-Geraet ohne Gruppe mit eigener Freigabe.
        clients
            .set_device_policy(
                "192.168.80.7",
                None,
                PolicyDelta {
                    allow: vec!["game.example".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        let engine = PolicyEngine::new();
        rebuild(&engine, &lists, &clients, &settings, &[]);
        let host: IpAddr = "192.168.80.7".parse().unwrap();
        let neighbour: IpAddr = "192.168.80.8".parse().unwrap();
        let outside: IpAddr = "192.168.81.7".parse().unwrap();
        assert!(!engine.blocks(host, "game.example"), "own allow");
        assert!(
            !engine.blocks(host, "school.example"),
            "group allow of the range"
        );
        assert!(!engine.blocks(host, "range.example"), "allow of the range");
        assert!(engine.blocks(host, "ads.example"));
        assert!(!engine.blocks(neighbour, "school.example"));
        assert!(
            engine.blocks(neighbour, "game.example"),
            "host allow stays on the host"
        );
        assert!(engine.blocks(outside, "school.example"));
        assert!(engine.blocks(outside, "range.example"));
    }

    #[test]
    fn device_in_a_stricter_group_inside_a_looser_range_inherits_nothing() {
        let (_dir, lists, clients, settings) = harness();
        lists.add_block("tiktok.example", None).unwrap();
        let adults = clients
            .add_group(
                "Erwachsene",
                PolicyDelta {
                    allow: vec!["tiktok.example".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        let kids = clients.add_group("Kinder", PolicyDelta::default()).unwrap();
        clients
            .set_device_policy(
                "192.168.20.0/24",
                Some(&adults.id),
                PolicyDelta {
                    allow: vec!["range.example".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        clients
            .set_device_policy("192.168.20.50", Some(&kids.id), PolicyDelta::default())
            .unwrap();
        lists.add_block("range.example", None).unwrap();
        let engine = PolicyEngine::new();
        rebuild(&engine, &lists, &clients, &settings, &[]);
        let tablet: IpAddr = "192.168.20.50".parse().unwrap();
        let laptop: IpAddr = "192.168.20.9".parse().unwrap();
        assert!(
            engine.blocks(tablet, "tiktok.example"),
            "Kinder-Gruppe bleibt streng"
        );
        assert!(engine.blocks(tablet, "range.example"));
        assert!(!engine.allows(tablet, "tiktok.example"));
        assert!(!engine.blocks(laptop, "tiktok.example"));
    }

    #[test]
    fn groupless_host_inherits_range_group_schedule_allows_but_not_range_blocks() {
        let (_dir, lists, clients, settings) = harness();
        lists.add_block("school.example", None).unwrap();
        let kids = clients
            .add_group(
                "Kids",
                PolicyDelta {
                    block: vec!["games.example".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        clients
            .set_device_policy("192.168.80.0/24", Some(&kids.id), PolicyDelta::default())
            .unwrap();
        clients
            .set_device_policy(
                "192.168.80.7",
                None,
                PolicyDelta {
                    allow: vec!["own.example".to_owned()],
                    ..Default::default()
                },
            )
            .unwrap();
        let homework = Schedule {
            id: "h".to_owned(),
            name: "Hausaufgaben".to_owned(),
            enabled: true,
            days: all_days(),
            start: "00:00".to_owned(),
            end: "00:00".to_owned(),
            target: ScheduleTarget {
                scope: TargetScope::Group,
                id: Some(kids.id.clone()),
            },
            effect: ScheduleEffect {
                mode: EffectMode::Block,
                delta: PolicyDelta {
                    allow: vec!["school.example".to_owned()],
                    ..Default::default()
                },
            },
        };
        let engine = PolicyEngine::new();
        rebuild(&engine, &lists, &clients, &settings, &[&homework]);
        let host: IpAddr = "192.168.80.7".parse().unwrap();
        assert!(
            !engine.blocks(host, "school.example"),
            "Zeitplan-Freigabe der Bereichsgruppe"
        );
        assert!(
            !engine.blocks(host, "games.example"),
            "Sperren des Bereichs werden weiter nicht geerbt"
        );
        rebuild(&engine, &lists, &clients, &settings, &[]);
        assert!(
            engine.blocks(host, "school.example"),
            "ausserhalb des Zeitfensters"
        );
    }
}
