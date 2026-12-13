// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests gegen die im Testlabor aufgezeichneten Antworten und Exporte. Die
//! Fixtures unter `tests/fixtures` stammen aus Pi-hole v6, Pi-hole v5 und
//! AdGuard Home, Zugangsdaten sind entfernt. Ergaenzt wurden abgeschaltete
//! Eintraege, ein Allow-Regex, ein Client mit mehreren Kennungen, ein
//! IPv4-abgebildetes IPv6, ein Praefix ueber die volle Breite, Kosmetikregeln
//! und ein `users`-Block mit erkennbar erfundenen Werten.
//!
//! Zwei Wege derselben Quelle werden als Menge verglichen, nicht als Zahl:
//! Teleporter gegen `gravity.db` und AdGuard-API gegen `AdGuardHome.yaml`.
//! Wo sich zwei Wege zu Recht unterscheiden, steht der Unterschied als
//! Erwartung da.

use std::collections::BTreeSet;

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

/// Die Zeilen eines Bereichs als Menge aus Domain und Schalter.
fn rule_set(rules: &[justdns_import::Rule]) -> BTreeSet<(String, bool)> {
    rules
        .iter()
        .map(|rule| (rule.domain.clone(), rule.enabled))
        .collect()
}

/// Die Geraete als Menge aus Ziel und Name.
fn device_set(import: &Import) -> BTreeSet<(String, String)> {
    import
        .devices
        .iter()
        .map(|device| (device.target.clone(), device.name.clone()))
        .collect()
}

/// Die Abos als Menge aus Adresse, Wirkung und Schalter.
fn subscription_set(import: &Import) -> BTreeSet<(String, ListKind, bool)> {
    import
        .subscriptions
        .iter()
        .map(|entry| (entry.url.clone(), entry.kind, entry.enabled))
        .collect()
}

/// Die nicht uebernommenen Posten als Menge aus Bereich, Rohwert und Grund.
fn skipped_set(import: &Import) -> BTreeSet<(SkippedItem, String, SkipReason)> {
    import
        .skipped
        .iter()
        .map(|entry| (entry.item, entry.raw.clone(), entry.reason))
        .collect()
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
    // 200 Deny exakt plus 4 Wildcards als Regex, dazu je ein abgeschalteter
    // Eintrag beider Formen.
    assert_eq!(import.block.len(), 206);
    assert!(has(&import.block, "werbung001.tracker1.com"));
    assert!(has(&import.block, "beispiel.de"));
    // Abgeschaltet in der Quelle, abgeschaltet uebernommen, beide Formen.
    assert!(
        import
            .block
            .iter()
            .any(|rule| rule.domain == "ruht001.tracker.test" && !rule.enabled)
    );
    assert!(
        import
            .block
            .iter()
            .any(|rule| rule.domain == "ruht-wild.test" && !rule.enabled)
    );
    assert_eq!(Import::disabled_rules(&import.block), 2);
    // 20 Allow exakt, die Allow-Wildcard als Regex, ein abgeschalteter Allow.
    assert_eq!(import.allow.len(), 22);
    assert!(has(&import.allow, "freigabe01.beispiel.de"));
    assert!(has(&import.allow, "freigabe-ausnahme.beispiel.de"));
    assert!(
        import
            .allow
            .iter()
            .any(|rule| rule.domain == "ruht-frei.beispiel.de" && !rule.enabled)
    );
    // 5 freie Regex bleiben liegen, dazu die eine freie Allow-Regex.
    assert_eq!(count(&import, SkippedItem::BlockRule, SkipReason::Regex), 5);
    assert_eq!(count(&import, SkippedItem::AllowRule, SkipReason::Regex), 1);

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

    // 8 Clients: 2 ohne Namen, 1 per MAC, und `192.168.20.184/32` ist dieselbe
    // Adresse wie `192.168.20.184`, bleiben 4.
    assert_eq!(import.devices.len(), 4);
    assert_eq!(
        import
            .devices
            .iter()
            .filter(|device| device.target == "192.168.20.184")
            .count(),
        1
    );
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
    // 200 Deny exakt plus 4 Wildcards, dazu je ein abgeschalteter Eintrag
    // beider Formen.
    assert_eq!(import.block.len(), 206);
    assert_eq!(Import::disabled_rules(&import.block), 2);
    // 20 Allow exakt, die Allow-Wildcard, ein abgeschalteter Allow.
    assert_eq!(import.allow.len(), 22);
    assert_eq!(Import::disabled_rules(&import.allow), 1);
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

    // `192.168.20.184/32` ist dieselbe Adresse wie `192.168.20.184`.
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
fn pihole5_gravity_db_carries_the_same_sets_as_the_teleporter() {
    let teleporter = pihole5::read_teleporter(
        &fixture_bytes("pihole5-teleporter.tar.gz"),
        Some("pihole5-teleporter.tar.gz".to_owned()),
    )
    .expect("gelesen");
    let gravity = pihole5::read_gravity_db(
        fixture_bytes("pihole5-gravity.db"),
        Some("gravity.db".to_owned()),
    )
    .expect("gelesen");

    // Beide Wege lesen dieselbe Installation: Block, Allow, Geraete und Abos
    // muessen Zeichen fuer Zeichen dieselbe Menge ergeben, Schalter inklusive.
    assert_eq!(rule_set(&gravity.block), rule_set(&teleporter.block));
    assert_eq!(rule_set(&gravity.allow), rule_set(&teleporter.allow));
    assert_eq!(device_set(&gravity), device_set(&teleporter));
    assert_eq!(subscription_set(&gravity), subscription_set(&teleporter));
    assert_eq!(skipped_set(&gravity), skipped_set(&teleporter));
    assert_eq!(note(&gravity, Topic::Groups), note(&teleporter, Topic::Groups));

    // Hier unterscheiden sich die Wege zu Recht: die Version meldet nur die
    // Datenbank, und lokale Eintraege und CNAME stehen in Pi-hole v5 nicht in
    // der Datenbank, sondern in Dateien, die nur das Archiv mitbringt.
    assert_eq!(
        gravity.source.version.as_deref(),
        Some("gravity.db Schema 15")
    );
    assert_eq!(teleporter.source.version, None);
    assert_eq!(note(&teleporter, Topic::LocalRecords), 4);
    assert_eq!(note(&gravity, Topic::LocalRecords), 0);
    assert_eq!(note(&teleporter, Topic::Rewrites), 3);
    assert_eq!(note(&gravity, Topic::Rewrites), 0);
    assert_free_of_credentials(&gravity);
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
    // 200 Blockzeilen plus 4 Wildcards in Adblock-Schreibweise, dazu die eine
    // mit `$important`: die Option schraenkt den Umfang nicht ein, bei Sperren
    // so wenig wie bei Freigaben.
    assert_eq!(import.block.len(), 205);
    assert!(has(&import.block, "beispiel.de"));
    assert!(has(&import.block, "wichtig.test"));
    // Kosmetikregeln sind keine Kommentare: sie stehen mit Grund im Bericht.
    assert_eq!(
        count(&import, SkippedItem::BlockRule, SkipReason::CosmeticRule),
        2
    );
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

    // 8 benannte Clients: MAC, ClientID und der mit zwei Adressen fallen weg,
    // das IPv4-abgebildete IPv6 kommt als IPv4-Adresse an.
    assert_eq!(import.devices.len(), 5);
    assert!(
        import
            .devices
            .iter()
            .any(|device| device.target == "192.168.20.195" && device.name == "Konsole")
    );
    assert_eq!(
        count(&import, SkippedItem::Device, SkipReason::MacAddress),
        1
    );
    assert_eq!(count(&import, SkippedItem::Device, SkipReason::ClientId), 1);
    assert_eq!(
        count(&import, SkippedItem::Device, SkipReason::ManyAddresses),
        1
    );
    assert_eq!(
        count(&import, SkippedItem::Device, SkipReason::RuntimeClient),
        6
    );

    assert_eq!(note(&import, Topic::Rewrites), 7);
    assert_free_of_credentials(&import);
}

#[test]
fn adguard_yaml_carries_the_same_sets_as_the_api() {
    let api = adguard::parse(&adguard::Snapshot {
        version: adguard::version_from(&fixture("adguard-status.json")),
        origin: Some("http://192.168.20.182:3000".to_owned()),
        filtering: fixture("adguard-filtering-status.json"),
        clients: fixture("adguard-clients.json"),
        rewrites: Some(fixture("adguard-rewrite-list.json")),
    })
    .expect("gelesen");
    let yaml = adguard::read_yaml(
        &fixture("AdGuardHome.yaml"),
        Some("AdGuardHome.yaml".to_owned()),
    )
    .expect("gelesen");

    assert_eq!(rule_set(&yaml.block), rule_set(&api.block));
    assert_eq!(rule_set(&yaml.allow), rule_set(&api.allow));
    assert_eq!(device_set(&yaml), device_set(&api));
    assert_eq!(subscription_set(&yaml), subscription_set(&api));
    assert_eq!(note(&yaml, Topic::Rewrites), note(&api, Topic::Rewrites));

    // Zu Recht verschieden: die Datei meldet die Schemaversion statt der
    // Programmversion, sie fuehrt den Block `users` und kennt keine nur zur
    // Laufzeit erkannten Clients, die nur die API meldet.
    assert_eq!(yaml.source.version.as_deref(), Some("Schema 35"));
    assert_eq!(api.source.version.as_deref(), Some("1.0.2"));
    assert_eq!(note(&yaml, Topic::Accounts), 1);
    assert_eq!(note(&api, Topic::Accounts), 0);
    assert_eq!(
        count(&api, SkippedItem::Device, SkipReason::RuntimeClient),
        6
    );
    assert_eq!(
        count(&yaml, SkippedItem::Device, SkipReason::RuntimeClient),
        0
    );
    // Abgesehen von den Laufzeit-Clients bleiben dieselben Posten liegen.
    let runtime_free = |import: &Import| {
        skipped_set(import)
            .into_iter()
            .filter(|(_, _, reason)| *reason != SkipReason::RuntimeClient)
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(runtime_free(&yaml), runtime_free(&api));
    assert_free_of_credentials(&yaml);
}

#[test]
fn the_users_block_of_the_yaml_is_counted_and_never_read() {
    let text = fixture("AdGuardHome.yaml");
    // Die Fixture fuehrt genau ein erfundenes Konto, sonst traegt der Test nichts.
    assert!(text.contains("laborweb"));
    let import = adguard::read_yaml(&text, None).expect("gelesen");

    // Gezaehlt wird es, mit Namen nie.
    let accounts = import
        .notes
        .iter()
        .find(|note| note.topic == Topic::Accounts)
        .expect("Posten Konten gemeldet");
    assert_eq!(accounts.count, 1);
    assert!(accounts.items.is_empty());

    // Weder Name noch Hash stehen irgendwo im Zwischenformat.
    let dump = serde_json::to_string(&import).expect("serialisierbar");
    for secret in ["laborweb", "$2a$10$", "password"] {
        assert!(!dump.contains(secret), "{secret} steht im Zwischenformat");
    }
}

#[test]
fn a_yaml_against_the_parser_is_refused_before_it_is_parsed() {
    // Tief verschachtelt: der Leser bricht ab, statt den Stack zu fuellen.
    assert!(adguard::read_yaml(&fixture("yaml-deep.yaml"), None).is_err());
    // Alias-Bombe: wenige Anker, exponentiell viele Verweise.
    assert!(adguard::read_yaml(&fixture("yaml-alias-bomb.yaml"), None).is_err());
    // Eine gewoehnliche Datei laeuft weiter durch.
    assert!(adguard::read_yaml(&fixture("AdGuardHome.yaml"), None).is_ok());
}

#[test]
fn a_broken_file_is_refused_instead_of_read_empty() {
    assert!(pihole5::read_gravity_db(b"kein SQLite".to_vec(), None).is_err());
    assert!(pihole5::read_teleporter(b"kein Archiv", None).is_err());
    assert!(adguard::read_yaml("\tnicht: [yaml", None).is_err());
}
