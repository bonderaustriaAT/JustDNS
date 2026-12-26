// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Loads hand-written data files in the formats older releases wrote, saves
//! them with the current code and loads them again.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use justdns_auth::{Role, UserStore};
use justdns_clients::{ClientStore, DeviceKind};
use justdns_config::{BlockResponse, ConfigStore, CustomTransport, Settings, SpeedProfile};
use justdns_filter::{Blocker, DomainSet, Policy};
use justdns_lists::{ListKind, ListStore};
use justdns_rewrite::{RewriteStore, Rewriter};
use justdns_schedule::{EffectMode, ScheduleStore, TargetScope};
use justdns_secret::Sealer;

const FILES: [&str; 6] = [
    "config.json",
    "auth.json",
    "lists.json",
    "rewrites.json",
    "clients.json",
    "schedules.json",
];

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/upgrade/legacy")
}

fn copy_fixtures() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for file in FILES {
        std::fs::copy(fixture_dir().join(file), dir.path().join(file)).unwrap();
    }
    dir
}

fn ip(raw: &str) -> IpAddr {
    raw.parse().unwrap()
}

fn check_config(dir: &Path, sealer: &Sealer) -> ConfigStore {
    let store = ConfigStore::load(dir.join("config.json"), Settings::default(), sealer).unwrap();
    let settings = store.get();
    assert!(!settings.modules.just_zone.enabled);
    assert!(settings.safe_search);
    assert_eq!(settings.speed_profile, SpeedProfile::Privacy);
    assert!(settings.custom_upstreams_enabled);
    assert_eq!(settings.custom_upstreams.len(), 1);
    assert_eq!(settings.custom_upstreams[0].address, "9.9.9.9");
    assert_eq!(settings.custom_upstreams[0].port, Some(853));
    assert_eq!(settings.custom_upstreams[0].transport, CustomTransport::Dot);
    assert_eq!(settings.log_retention_days, 14);
    assert_eq!(settings.instance_name, "Legacy Home");
    assert_eq!(settings.block_response, BlockResponse::NxDomain);
    assert_eq!(settings.timezone, "Europe/Vienna");
    assert!(settings.require_mfa);
    assert_eq!(settings.blocked_services, vec!["tiktok".to_owned()]);
    // Alte "blockPage"-Einstellung: Adresse, Zertifikat und Proxy-Schalter wandern
    // in den Modul-Webserver, die Felder der entfernten Blockseite fallen weg.
    assert_eq!(settings.portal.server_ipv4, "192.168.20.2");
    assert_eq!(settings.portal.server_ipv6, "fd00::2");
    assert_eq!(settings.portal.cert_id.as_deref(), Some("legacy-cert"));
    assert!(settings.portal.behind_reverse_proxy);
    store
}

fn check_auth(dir: &Path, sealer: &Sealer) -> UserStore {
    let store = UserStore::load(dir.join("auth.json"), sealer).unwrap();
    assert!(store.is_configured());
    assert_eq!(store.role_of("admin"), Some(Role::Admin));
    assert!(store.verify_password("admin", "legacy-password-1"));
    assert!(!store.verify_password("admin", "wrong-password"));
    assert!(store.mfa_enabled("admin"));
    let user = store
        .snapshot()
        .into_iter()
        .find(|user| user.username == "admin")
        .unwrap();
    let mfa = user.mfa.unwrap();
    assert!(mfa.confirmed);
    assert_eq!(mfa.secret, "JBSWY3DPEHPK3PXP");
    store
}

fn check_lists(dir: &Path) -> (ListStore, Arc<Blocker>) {
    let blocker = Arc::new(Blocker::new());
    let store =
        ListStore::load(dir.join("lists.json"), dir.join("cache"), blocker.clone()).unwrap();
    let view = store.view();
    // Alte Freigaben und Sperren wandern einmalig in zwei eigene Listen.
    assert!(view.allow.is_empty() && view.block.is_empty());
    let custom: Vec<_> = view
        .custom_lists
        .iter()
        .map(|list| {
            let entries: Vec<_> = list
                .entries
                .iter()
                .map(|e| (e.domain.as_str(), e.note.as_deref(), e.enabled))
                .collect();
            (list.id.as_str(), list.kind, list.enabled, entries)
        })
        .collect();
    assert_eq!(
        custom,
        vec![
            (
                "custom:default-allow",
                ListKind::Allow,
                true,
                vec![
                    ("allowed-bare.test", None, true),
                    ("allowed-noted.test", Some("bank login"), true)
                ]
            ),
            (
                "custom:default-block",
                ListKind::Block,
                true,
                vec![
                    ("blocked-bare.test", None, true),
                    ("blocked-noted.test", Some("kids"), true)
                ]
            ),
        ]
    );
    // Eigene Freigaben behalten den vollen Vorrang (Phishing, CNAME, Antwort-IP).
    let resolved = store.resolved();
    let policy = Policy::new(resolved.allow, DomainSet::new(), Vec::new())
        .with_own_allow(resolved.own_allow);
    assert!(policy.allows_name("allowed-bare.test"));
    assert!(policy.allows_name("allowed-noted.test"));
    let kinds: Vec<_> = view
        .subscriptions
        .iter()
        .map(|s| (s.id.as_str(), s.kind, s.enabled))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("sub-allow", ListKind::Allow, true),
            ("sub-block", ListKind::Block, false),
            ("preset-nrd", ListKind::Warn, true),
            ("sub-ip", ListKind::BlockIp, true),
        ]
    );
    let sub_block = &view.subscriptions[1];
    assert_eq!(sub_block.last_fetched_ms, Some(1_700_000_000_000));
    assert_eq!(sub_block.last_count, Some(3));
    assert_eq!(view.subscriptions[2].preset.as_deref(), Some("nrd"));
    assert_eq!(view.subscriptions[3].last_error.as_deref(), Some("timeout"));
    assert!(blocker.blocks("blocked-bare.test"));
    assert!(blocker.blocks("blocked-noted.test"));
    (store, blocker)
}

fn check_rewrites(dir: &Path) -> RewriteStore {
    let rewriter = Arc::new(Rewriter::new());
    let store = RewriteStore::load(dir.join("rewrites.json"), rewriter.clone()).unwrap();
    assert_eq!(rewriter.lookup("nas.home"), Some(vec![ip("192.168.20.5")]));
    assert_eq!(rewriter.lookup("app.home"), Some(vec![ip("192.168.20.9")]));
    assert_eq!(rewriter.lookup("media.home"), None, "disabled stays off");
    let legacy = rewriter.lookup("legacy.home").unwrap();
    assert!(legacy.contains(&ip("192.168.20.7")) && legacy.contains(&ip("fd00::7")));
    let view = store.view();
    assert_eq!(view.rewrites.len(), 4);
    assert_eq!(view.aliases.len(), 1);
    assert_eq!(view.aliases[0].name, "server");
    let media = view
        .rewrites
        .iter()
        .find(|r| r.name == "media.home")
        .unwrap();
    assert!(!media.enabled);
    assert_eq!(media.aliases, vec!["server".to_owned()]);
    store
}

fn check_clients(dir: &Path) -> ClientStore {
    let store = ClientStore::load(dir.join("clients.json")).unwrap();
    let devices = store.view();
    assert_eq!(devices.len(), 2);
    let laptop = devices.iter().find(|d| d.name == "Laptop").unwrap();
    assert_eq!(laptop.target, "192.168.20.10");
    assert_eq!(laptop.note.as_deref(), Some("work"));
    assert_eq!(laptop.kind, DeviceKind::Laptop);
    assert_eq!(laptop.group.as_deref(), Some("grp-kids"));
    assert_eq!(laptop.policy.lists_added, vec!["malware".to_owned()]);
    assert_eq!(laptop.policy.allow, vec!["ok.test".to_owned()]);
    let net = devices.iter().find(|d| d.name == "Heimnetz").unwrap();
    assert_eq!(net.target, "192.168.20.0/24");
    assert_eq!(net.kind, DeviceKind::Other);
    let groups = store.groups();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].id, "grp-kids");
    assert_eq!(groups[0].policy.block, vec!["games.test".to_owned()]);
    assert_eq!(
        groups[0].policy.lists_disabled,
        vec!["sub-block".to_owned()]
    );
    store
}

fn check_schedules(dir: &Path) -> ScheduleStore {
    let store = ScheduleStore::load(dir.join("schedules.json")).unwrap();
    let schedules = store.view();
    assert_eq!(schedules.len(), 2);
    let bed = schedules.iter().find(|s| s.id == "sch-1").unwrap();
    assert_eq!(bed.name, "Bedtime");
    assert!(bed.enabled, "missing enabled defaults to on");
    assert_eq!(bed.days.len(), 3);
    assert_eq!((bed.start.as_str(), bed.end.as_str()), ("21:00", "06:30"));
    assert_eq!(bed.target.scope, TargetScope::Group);
    assert_eq!(bed.target.id.as_deref(), Some("grp-kids"));
    assert_eq!(bed.effect.mode, EffectMode::Block);
    assert_eq!(bed.effect.delta.block, vec!["youtube.com".to_owned()]);
    let pause = schedules.iter().find(|s| s.id == "sch-2").unwrap();
    assert!(!pause.enabled);
    assert_eq!(pause.target.scope, TargetScope::Global);
    assert_eq!(pause.effect.mode, EffectMode::Pause);
    store
}

#[test]
fn legacy_files_load_save_and_reload() {
    let dir = copy_fixtures();
    let dir = dir.path();
    let sealer = Sealer::ephemeral();

    // First load with current code, then force a save of every store.
    {
        let config = check_config(dir, &sealer);
        config.set(config.get()).unwrap();

        let users = check_auth(dir, &sealer);
        assert!(users.consume_recovery("admin", "AAAA-BBBB-CCCC"));

        let (lists, _blocker) = check_lists(dir);
        lists.replace(lists.snapshot()).unwrap();

        let rewrites = check_rewrites(dir);
        rewrites
            .replace_all(rewrites.snapshot(), rewrites.alias_snapshot())
            .unwrap();

        let clients = check_clients(dir);
        clients
            .replace(clients.snapshot(), clients.snapshot_groups())
            .unwrap();

        let schedules = check_schedules(dir);
        schedules.replace(schedules.snapshot()).unwrap();
    }

    // The secret files are sealed now.
    for file in ["config.json", "auth.json"] {
        let bytes = std::fs::read(dir.join(file)).unwrap();
        assert!(justdns_secret::is_sealed(&bytes), "{file} sealed on save");
    }

    // Reload what the current code wrote.
    check_config(dir, &sealer);
    let users = check_auth(dir, &sealer);
    assert!(
        !users.consume_recovery("admin", "AAAA-BBBB-CCCC"),
        "used code stays used"
    );
    assert!(users.consume_recovery("admin", "DDDD-EEEE-FFFF"));
    check_lists(dir);
    check_rewrites(dir);
    check_clients(dir);
    check_schedules(dir);
}
