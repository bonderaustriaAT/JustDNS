// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! AdGuard Home ueber die API mit Basic-Auth
//! (`/control/filtering/status`, `/control/clients`) oder ueber eine
//! hochgeladene `AdGuardHome.yaml`.
//!
//! Aus der YAML wird nur der Filter- und Client-Teil gelesen, der Block
//! `users` mit Namen und Passwort-Hash nie.

use base64::Engine;
use serde::Deserialize;

use crate::model::{
    Import, ListKind, SkipReason, SkippedItem, SourceInfo, SourceKind, Subscription, Topic,
};
use crate::source::pihole6::{fallback_name, push_device, transport_text};
use crate::source::{check_status, enabled_default, read_capped};
use crate::{ImportError, limits, rules, validate};

/// Rohe Antworten der API.
#[derive(Default)]
pub struct Snapshot {
    pub version: Option<String>,
    pub origin: Option<String>,
    pub filtering: String,
    pub clients: String,
    pub rewrites: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Filtering {
    filters: Vec<Filter>,
    whitelist_filters: Vec<Filter>,
    user_rules: Vec<String>,
}

#[derive(Deserialize)]
struct Filter {
    url: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default = "enabled_default")]
    enabled: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Clients {
    clients: Vec<Client>,
    auto_clients: Vec<AutoClient>,
}

#[derive(Deserialize)]
struct Client {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    ids: Vec<String>,
}

#[derive(Deserialize)]
struct AutoClient {
    #[serde(default)]
    ip: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

/// Quelle ueber die API lesen. Benutzername und Passwort bleiben im Speicher
/// des Aufrufers.
pub fn read(base_url: &str, user: &str, password: &str) -> Result<Import, ImportError> {
    let base = crate::normalise_base_url(base_url)?;
    let agent = crate::agent();
    let auth = basic_auth(user, password);
    let snapshot = Snapshot {
        origin: Some(base.clone()),
        version: get(&agent, &base, &auth, "/control/status")
            .ok()
            .and_then(|body| version_from(&body)),
        filtering: get(&agent, &base, &auth, "/control/filtering/status")?,
        clients: get(&agent, &base, &auth, "/control/clients")?,
        rewrites: get(&agent, &base, &auth, "/control/rewrite/list").ok(),
    };
    parse(&snapshot)
}

/// Version abfragen, ohne etwas zu uebernehmen.
pub fn probe(base_url: &str, user: &str, password: &str) -> Result<SourceInfo, ImportError> {
    let base = crate::normalise_base_url(base_url)?;
    let agent = crate::agent();
    let auth = basic_auth(user, password);
    let body = get(&agent, &base, &auth, "/control/status")?;
    Ok(SourceInfo {
        kind: SourceKind::AdGuardHome,
        version: version_from(&body),
        origin: Some(base),
    })
}

/// Header-Wert fuer Basic-Auth. Nur fuer den Aufruf, nie gespeichert.
fn basic_auth(user: &str, password: &str) -> String {
    let raw = format!("{user}:{password}");
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(raw)
    )
}

fn get(agent: &ureq::Agent, base: &str, auth: &str, path: &str) -> Result<String, ImportError> {
    let response = agent
        .get(format!("{base}{path}"))
        .header("Authorization", auth)
        .call()
        .map_err(|error| ImportError::Unreachable(transport_text(&error)))?;
    check_status(response.status().as_u16(), path)?;
    read_capped(response.into_body().into_reader(), path)
}

/// Version aus `GET /control/status`.
pub fn version_from(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value
        .get("version")?
        .as_str()
        .map(|version| version.trim_start_matches('v').to_owned())
}

/// Die gelesenen Antworten in das Zwischenformat uebersetzen.
pub fn parse(snapshot: &Snapshot) -> Result<Import, ImportError> {
    let filtering: Filtering =
        serde_json::from_str(&snapshot.filtering).map_err(|_| ImportError::Malformed {
            path: "/control/filtering/status".to_owned(),
        })?;
    let clients: Clients =
        serde_json::from_str(&snapshot.clients).map_err(|_| ImportError::Malformed {
            path: "/control/clients".to_owned(),
        })?;
    let rewrites = snapshot
        .rewrites
        .as_deref()
        .map(rewrite_names)
        .unwrap_or_default();
    Ok(build(
        snapshot.version.clone(),
        snapshot.origin.clone(),
        filtering,
        clients,
        rewrites,
    ))
}

/// `AdGuardHome.yaml` lesen. Der Block `users` wird nicht ausgewertet.
pub fn read_yaml(text: &str, origin: Option<String>) -> Result<Import, ImportError> {
    if text.len() as u64 > limits::MAX_UPLOAD_BYTES {
        return Err(ImportError::TooLarge);
    }

    #[derive(Deserialize)]
    struct Config {
        #[serde(default)]
        filtering: Option<FilteringSection>,
        #[serde(default)]
        filters: Vec<Filter>,
        #[serde(default)]
        whitelist_filters: Vec<Filter>,
        #[serde(default)]
        user_rules: Vec<String>,
        #[serde(default)]
        clients: Option<ClientsSection>,
        #[serde(default)]
        schema_version: Option<u32>,
        /// Nur gezaehlt. `Account` nimmt keine Werte auf, damit Name und
        /// Passwort-Hash gar nicht erst im Speicher landen.
        #[serde(default)]
        users: Vec<Account>,
    }
    #[derive(Deserialize)]
    struct Account {}
    #[derive(Deserialize)]
    struct FilteringSection {
        #[serde(default)]
        rewrites: Vec<Rewrite>,
    }
    #[derive(Deserialize)]
    struct ClientsSection {
        #[serde(default)]
        persistent: Vec<Client>,
    }

    yaml_guard(text)?;
    let config: Config = serde_yaml_ng::from_str(text)
        .map_err(|_| ImportError::BadFile("AdGuardHome.yaml unverstaendlich".into()))?;
    // Nur die Zahl der Konten, nie Name oder Hash: der Posten gehoert in den
    // Bericht, damit sichtbar bleibt, was von Hand anzulegen ist.
    let accounts = config.users.len();
    let rewrites = config
        .filtering
        .map(|section| {
            section
                .rewrites
                .iter()
                .map(|entry| format!("{} {}", entry.domain, entry.answer))
                .collect()
        })
        .unwrap_or_default();
    let clients = Clients {
        clients: config
            .clients
            .map(|section| section.persistent)
            .unwrap_or_default(),
        auto_clients: Vec::new(),
    };
    let mut import = build(
        config
            .schema_version
            .map(|version| format!("Schema {version}")),
        origin,
        Filtering {
            filters: config.filters,
            whitelist_filters: config.whitelist_filters,
            user_rules: config.user_rules,
        },
        clients,
        rewrites,
    );
    import.note(Topic::Accounts, accounts, Vec::new());
    Ok(import)
}

/// Kosmetikregel von AdGuard: blendet Teile einer Seite aus. Die Trenner
/// stehen am Zeilenanfang oder nach dem Geltungsbereich (`example.com##.ad`).
fn is_cosmetic(line: &str) -> bool {
    for marker in ["##", "#%#", "#@#", "#?#", "#$#", "#@$#", "#@%#", "#@?#"] {
        if let Some(at) = line.find(marker) {
            // Vor dem Trenner darf nur ein Geltungsbereich stehen, kein `!`.
            if !line[..at].contains(['!', ' ']) {
                return true;
            }
        }
    }
    false
}

/// Ob an `at` ein Anker oder Verweis beginnt: davor Wertanfang, danach ein
/// Namenszeichen.
fn starts_a_name(bytes: &[u8], at: usize) -> bool {
    let before = at
        .checked_sub(1)
        .map(|index| bytes[index])
        .unwrap_or(b' ');
    let after = bytes.get(at + 1).copied().unwrap_or(b' ');
    matches!(before, b' ' | b'[' | b'{' | b',' | b'-')
        && (after.is_ascii_alphanumeric() || after == b'_')
}

/// Grenzen gegen eine praeparierte YAML-Datei: zu tiefe Verschachtelung und zu
/// viele Alias-Verweise, die beim Aufloesen beliebig viel Speicher kosten.
fn yaml_guard(text: &str) -> Result<(), ImportError> {
    let bad = || ImportError::BadFile("AdGuardHome.yaml ist zu tief verschachtelt".into());
    let mut aliases = 0usize;
    let mut anchors = 0usize;
    for line in text.lines() {
        let body = line.trim_start();
        // Einrueckung in Leerzeichen: jede Ebene kostet mindestens eines.
        let indent = line.len() - body.len();
        if indent > limits::MAX_YAML_DEPTH {
            return Err(bad());
        }
        // Fluss-Form zaehlt eigene Ebenen, in einer Zeile.
        let mut depth = 0usize;
        let bytes = body.as_bytes();
        for (at, byte) in bytes.iter().enumerate() {
            match byte {
                b'[' | b'{' => {
                    depth += 1;
                    if depth > limits::MAX_YAML_DEPTH {
                        return Err(bad());
                    }
                }
                b']' | b'}' => depth = depth.saturating_sub(1),
                // Anker und Verweis stehen am Anfang eines Werts und tragen
                // einen Namen; ein Stern in einer Regel ist keiner.
                b'*' | b'&' if starts_a_name(bytes, at) => {
                    if *byte == b'*' {
                        aliases += 1;
                    } else {
                        anchors += 1;
                    }
                }
                _ => {}
            }
        }
    }
    if anchors > limits::MAX_YAML_ANCHORS || aliases > limits::MAX_YAML_ALIASES {
        return Err(ImportError::BadFile(
            "AdGuardHome.yaml hat zu viele Verweise".into(),
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
struct Rewrite {
    #[serde(default)]
    domain: String,
    #[serde(default)]
    answer: String,
}

fn rewrite_names(body: &str) -> Vec<String> {
    serde_json::from_str::<Vec<Rewrite>>(body)
        .map(|entries| {
            entries
                .iter()
                .map(|entry| format!("{} {}", entry.domain, entry.answer))
                .collect()
        })
        .unwrap_or_default()
}

fn build(
    version: Option<String>,
    origin: Option<String>,
    filtering: Filtering,
    clients: Clients,
    rewrites: Vec<String>,
) -> Import {
    let mut import = Import::new(SourceInfo {
        kind: SourceKind::AdGuardHome,
        version,
        origin,
    });

    for (list, kind) in [
        (&filtering.filters, ListKind::Block),
        (&filtering.whitelist_filters, ListKind::Allow),
    ] {
        for filter in list {
            if import.subscriptions.len() >= limits::MAX_SUBSCRIPTIONS {
                rules::skip(
                    &mut import,
                    SkippedItem::Subscription,
                    &filter.url,
                    SkipReason::LimitReached,
                );
                continue;
            }
            match validate::subscription_url(&filter.url) {
                Ok(url) => {
                    let name = validate::name(filter.name.as_deref())
                        .unwrap_or_else(|| fallback_name(&url));
                    import.subscriptions.push(Subscription {
                        url,
                        name,
                        kind,
                        enabled: filter.enabled,
                    });
                }
                Err(reason) => {
                    rules::skip(&mut import, SkippedItem::Subscription, &filter.url, reason);
                }
            }
        }
    }

    for line in &filtering.user_rules {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('!') {
            continue;
        }
        // Kosmetikregeln beginnen mit `#` wie ein Kommentar, sind aber Regeln:
        // sie werden mit Grund gemeldet statt stillschweigend verworfen.
        if is_cosmetic(trimmed) {
            rules::skip(
                &mut import,
                SkippedItem::BlockRule,
                trimmed,
                SkipReason::CosmeticRule,
            );
            continue;
        }
        if trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with("@@") {
            rules::push_allow(&mut import, trimmed, true);
        } else {
            rules::push_block(&mut import, trimmed, true);
        }
    }

    for client in &clients.clients {
        let name = validate::name(client.name.as_deref());
        let usable: Vec<&String> = client
            .ids
            .iter()
            .filter(|id| validate::device_target(id).is_ok())
            .collect();
        // Mehrere Adressen lassen sich nicht auf ein Geraet abbilden, der
        // ganze Client bleibt liegen und wird mit Grund gemeldet.
        if usable.len() > 1 {
            let raw = usable
                .iter()
                .map(|id| id.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            match &name {
                Some(name) => rules::skip_with(
                    &mut import,
                    SkippedItem::Device,
                    &raw,
                    SkipReason::ManyAddresses,
                    name,
                ),
                None => rules::skip(
                    &mut import,
                    SkippedItem::Device,
                    &raw,
                    SkipReason::ManyAddresses,
                ),
            }
            continue;
        }
        for id in &client.ids {
            if validate::device_target(id).is_err() {
                // Grund und Name kommen aus `push_device`.
                push_device(&mut import, id, name.clone());
            }
        }
        match usable.first() {
            Some(raw) => push_device(&mut import, raw, name.clone()),
            None if client.ids.is_empty() => {
                rules::skip(
                    &mut import,
                    SkippedItem::Device,
                    "",
                    SkipReason::UnknownTarget,
                );
            }
            None => {}
        }
    }

    for auto in &clients.auto_clients {
        let raw = auto.ip.as_deref().unwrap_or_default();
        let detail = validate::name(auto.name.as_deref()).unwrap_or_default();
        rules::skip_with(
            &mut import,
            SkippedItem::Device,
            raw,
            SkipReason::RuntimeClient,
            &detail,
        );
    }

    import.note(Topic::Rewrites, rewrites.len(), rewrites);
    import.dedup();
    import
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_clients(body: &str) -> Import {
        parse(&Snapshot {
            filtering: r#"{}"#.to_owned(),
            clients: body.to_owned(),
            ..Snapshot::default()
        })
        .expect("gelesen")
    }

    #[test]
    fn wildcards_in_rules_are_no_alias_bomb() {
        // Viele Sterne in Regeln, kein einziger Verweis: die Datei bleibt gut.
        let mut text = String::from("filters: []\nuser_rules:\n");
        for index in 0..500 {
            text.push_str(&format!("  - '||werbung{index}*.test^'\n"));
        }
        assert!(read_yaml(&text, None).is_ok());

        // Wenige Anker, viele Verweise: die Datei wird abgewiesen.
        let mut bomb = String::from("a: &a [x, x, x]\n");
        for index in 0..30 {
            bomb.push_str(&format!("k{index}: [*a, *a, *a]\n"));
        }
        assert!(read_yaml(&bomb, None).is_err());
    }

    #[test]
    fn a_client_with_several_addresses_is_skipped_with_a_reason() {
        let import = parse_clients(
            r#"{"clients":[{"name":"Arbeitsplatz","ids":["192.168.20.10","192.168.20.11"]}]}"#,
        );
        assert!(import.devices.is_empty());
        let skipped = import.skipped.first().expect("gemeldet");
        assert_eq!(skipped.reason, SkipReason::ManyAddresses);
        assert_eq!(skipped.raw, "192.168.20.10, 192.168.20.11");
        assert_eq!(skipped.detail.as_deref(), Some("Arbeitsplatz"));
    }

    #[test]
    fn a_client_with_one_address_beside_a_mac_still_comes_over() {
        let import = parse_clients(
            r#"{"clients":[{"name":"Laptop","ids":["aa:bb:cc:dd:ee:01","192.168.20.12"]}]}"#,
        );
        assert_eq!(import.devices.len(), 1);
        assert_eq!(import.devices[0].target, "192.168.20.12");
        assert_eq!(
            import
                .skipped
                .iter()
                .filter(|entry| entry.reason == SkipReason::MacAddress)
                .count(),
            1
        );
    }
}
