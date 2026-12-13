// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests gegen die im Testlabor aufgezeichneten Antworten und Exporte. Die
//! Fixtures unter `tests/fixtures` stammen aus Pi-hole v6, Pi-hole v5 und
//! AdGuard Home, Zugangsdaten sind entfernt.

use justdns_import::Import;
use justdns_import::model::{ListKind, SkipReason, SkippedItem, SourceKind, Topic};
use justdns_import::source::{adguard, pihole5, pihole6};

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn count(import: &Import, item: SkippedItem, reason: SkipReason) -> usize {
    import
        .skipped
        .iter()
        .filter(|entry| entry.item == item && entry.reason == reason)
        .count()
}

/// Ob eine Domain in einem Bereich steht.
fn has(rules: &[justdns_import::Rule], domain: &str) -> bool {
    rules.iter().any(|rule| rule.domain == domain)
}

fn note(import: &Import, topic: Topic) -> usize {
    import
        .notes
        .iter()
        .find(|note| note.topic == topic)
        .map_or(0, |note| note.count)
}

/// Kein Eintrag im Zwischenformat traegt jemals ein Zugangsdatum der Quelle.
fn assert_free_of_credentials(import: &Import) {
    let dump = serde_json::to_string(import).expect("serialisierbar");
    for secret in ["Importlab2026", "laboradmin", "password", "sid"] {
        assert!(
            !dump
                .to_ascii_lowercase()
                .contains(&secret.to_ascii_lowercase()),
            "{secret} steht im Zwischenformat"
        );
    }
}

#[test]
fn pihole6_api_matches_the_lab() {
    let snapshot = pihole6::Snapshot {
        version: pihole6::version_from(&fixture("pihole6-version.json")),
        origin: Some("http://192.168.20.180".to_owned()),
        domains: fixture("pihole6-domains.json"),
        lists: fixture("pihole6-lists.json"),
        clients: fixture("pihole6-clients.json"),
        groups: Some(fixture("pihole6-groups.json")),
        dns: Some(fixture("pihole6-config-dns.json")),
    };
    let import = pihole6::parse(&snapshot).expect("gelesen");

    assert_eq!(import.source.kind, SourceKind::PiHole6);
    assert_eq!(import.source.version.as_deref(), Some("v6.6"));
    // 200 Deny exakt plus 4 Wildcards, die Pi-hole als Regex fuehrt.
    assert_eq!(import.block.len(), 204);
    assert!(has(&import.block, "werbung001.tracker1.com"));
    assert!(has(&import.block, "beispiel.de"));
    assert_eq!(import.allow.len(), 20);
    assert!(has(&import.allow, "freigabe01.beispiel.de"));
    // 5 freie Regex bleiben liegen.
    assert_eq!(count(&import, SkippedItem::BlockRule, SkipReason::Regex), 5);

    assert_eq!(import.subscriptions.len(), 6);
    assert_eq!(
        import
            .subscriptions
            .iter()
            .filter(|entry| entry.kind == ListKind::Allow)
            .count(),
        1
    );
    assert_eq!(
        import
            .subscriptions
            .iter()
            .filter(|entry| !entry.enabled)
            .count(),
        1
    );

    // 7 Clients: 2 ohne Namen, 1 per MAC, bleiben 4.
    assert_eq!(import.devices.len(), 4);
    assert!(
        import
            .devices
            .iter()
            .any(|device| device.target == "192.168.30.0/24")
    );
    assert_eq!(count(&import, SkippedItem::Device, SkipReason::NoName), 2);
    assert_eq!(
        count(&import, SkippedItem::Device, SkipReason::MacAddress),
        1
    );

    assert_eq!(note(&import, Topic::Groups), 3);
    assert_eq!(note(&import, Topic::LocalRecords), 4);
    assert_eq!(note(&import, Topic::Rewrites), 3);
    assert_eq!(note(&import, Topic::Upstreams), 2);
    assert_free_of_credentials(&import);
}

#[test]
fn pihole5_teleporter_matches_the_lab() {
    let import = pihole5::read_teleporter(
        &fixture_bytes("pihole5-teleporter.tar.gz"),
        Some("pihole5-teleporter.tar.gz".to_owned()),
    )
    .expect("gelesen");

    assert_eq!(import.source.kind, SourceKind::PiHole5);
    assert_eq!(import.block.len(), 204);
    // 20 Allow exakt plus die eine Allow-Wildcard.
    assert_eq!(import.allow.len(), 21);
    assert!(has(&import.allow, "freigabe-ausnahme.beispiel.de"));
    assert_eq!(count(&import, SkippedItem::BlockRule, SkipReason::Regex), 5);
    assert_eq!(count(&import, SkippedItem::AllowRule, SkipReason::Regex), 0);

    assert_eq!(import.subscriptions.len(), 5);
    assert!(
        import
            .subscriptions
            .iter()
            .all(|entry| entry.kind == ListKind::Block)
    );
    assert_eq!(
        import
            .subscriptions
            .iter()
            .filter(|entry| !entry.enabled)
            .count(),
        1
    );

    assert_eq!(import.devices.len(), 4);
    assert_eq!(count(&import, SkippedItem::Device, SkipReason::NoName), 2);
    assert_eq!(
        count(&import, SkippedItem::Device, SkipReason::MacAddress),
        1
    );

    assert_eq!(note(&import, Topic::Groups), 3);
    assert_eq!(note(&import, Topic::LocalRecords), 4);
    assert_eq!(note(&import, Topic::Rewrites), 3);
    assert_free_of_credentials(&import);
}

#[test]
fn pihole5_gravity_db_matches_the_teleporter() {
    let import = pihole5::read_gravity_db(
        fixture_bytes("pihole5-gravity.db"),
        Some("gravity.db".to_owned()),
    )
    .expect("gelesen");

    assert_eq!(import.source.kind, SourceKind::PiHole5);
    assert_eq!(
        import.source.version.as_deref(),
        Some("gravity.db Schema 15")
    );
    assert_eq!(import.block.len(), 204);
    assert_eq!(import.allow.len(), 21);
    assert_eq!(count(&import, SkippedItem::BlockRule, SkipReason::Regex), 5);
    assert_eq!(import.subscriptions.len(), 5);
    assert_eq!(import.devices.len(), 4);
    assert_eq!(count(&import, SkippedItem::Device, SkipReason::NoName), 2);
    assert_eq!(
        count(&import, SkippedItem::Device, SkipReason::MacAddress),
        1
    );
    assert_eq!(note(&import, Topic::Groups), 3);
    assert_free_of_credentials(&import);
}

#[test]
fn adguard_api_matches_the_lab() {
    let snapshot = adguard::Snapshot {
        version: adguard::version_from(&fixture("adguard-status.json")),
        origin: Some("http://192.168.20.182:3000".to_owned()),
        filtering: fixture("adguard-filtering-status.json"),
        clients: fixture("adguard-clients.json"),
        rewrites: Some(fixture("adguard-rewrite-list.json")),
    };
    let import = adguard::parse(&snapshot).expect("gelesen");

    assert_eq!(import.source.kind, SourceKind::AdGuardHome);
    assert_eq!(import.source.version.as_deref(), Some("1.0.2"));
    // 200 Blockzeilen plus 4 Wildcards in Adblock-Schreibweise.
    assert_eq!(import.block.len(), 204);
    assert!(has(&import.block, "beispiel.de"));
    // 20 Ausnahmen plus die eine mit `$important`, die den Umfang nicht einschraenkt.
    assert_eq!(import.allow.len(), 21);
    assert_eq!(count(&import, SkippedItem::BlockRule, SkipReason::Regex), 5);
    assert_eq!(
        count(
            &import,
            SkippedItem::BlockRule,
            SkipReason::RestrictiveOption
        ),
        1
    );

    assert_eq!(import.subscriptions.len(), 5);
    assert_eq!(
        import
            .subscriptions
            .iter()
            .filter(|entry| entry.kind == ListKind::Allow)
            .count(),
        1
    );
    assert_eq!(
        import
            .subscriptions
            .iter()
            .filter(|entry| !entry.enabled)
            .count(),
        1
    );

    // 6 benannte Clients: MAC und ClientID fallen weg.
    assert_eq!(import.devices.len(), 4);
    assert_eq!(
        count(&import, SkippedItem::Device, SkipReason::MacAddress),
        1
    );
    assert_eq!(count(&import, SkippedItem::Device, SkipReason::ClientId), 1);
    assert_eq!(
        count(&import, SkippedItem::Device, SkipReason::RuntimeClient),
        6
    );

    assert_eq!(note(&import, Topic::Rewrites), 7);
    assert_free_of_credentials(&import);
}

#[test]
fn adguard_yaml_matches_the_api() {
    let import = adguard::read_yaml(
        &fixture("AdGuardHome.yaml"),
        Some("AdGuardHome.yaml".to_owned()),
    )
    .expect("gelesen");

    assert_eq!(import.source.kind, SourceKind::AdGuardHome);
    assert_eq!(import.source.version.as_deref(), Some("Schema 35"));
    assert_eq!(import.block.len(), 204);
    assert_eq!(import.allow.len(), 21);
    assert_eq!(count(&import, SkippedItem::BlockRule, SkipReason::Regex), 5);
    assert_eq!(import.subscriptions.len(), 5);
    assert_eq!(import.devices.len(), 4);
    assert_eq!(
        count(&import, SkippedItem::Device, SkipReason::MacAddress),
        1
    );
    assert_eq!(count(&import, SkippedItem::Device, SkipReason::ClientId), 1);
    assert_eq!(note(&import, Topic::Rewrites), 7);
    assert_free_of_credentials(&import);
}

#[test]
fn a_broken_file_is_refused_instead_of_read_empty() {
    assert!(pihole5::read_gravity_db(b"kein SQLite".to_vec(), None).is_err());
    assert!(pihole5::read_teleporter(b"kein Archiv", None).is_err());
    assert!(adguard::read_yaml("\tnicht: [yaml", None).is_err());
}
