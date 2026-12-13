// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Pi-hole v6 ueber die REST-API: Anmeldung per `POST /api/auth`, danach
//! `GET /api/domains`, `/api/lists`, `/api/clients`. Gruppen, lokale Zone und
//! CNAME werden nur gezaehlt.

use serde::Deserialize;

use crate::model::{
    Device, Import, ListKind, Rule, SkipReason, SkippedItem, SourceInfo, SourceKind, Subscription,
    Topic,
};
use crate::source::{check_status, enabled_default, read_capped};
use crate::{ImportError, limits, rules, validate};

/// Rohe Antworten einer Quelle, so wie sie gelesen wurden.
#[derive(Default)]
pub struct Snapshot {
    pub version: Option<String>,
    pub origin: Option<String>,
    pub domains: String,
    pub lists: String,
    pub clients: String,
    pub groups: Option<String>,
    pub dns: Option<String>,
}

/// Quelle anmelden, lesen und abmelden. Das Passwort bleibt im Speicher des
/// Aufrufers und wird nirgends vermerkt.
pub fn read(base_url: &str, password: &str) -> Result<Import, ImportError> {
    let base = crate::normalise_base_url(base_url)?;
    let agent = crate::agent();
    let sid = login(&agent, &base, password)?;
    let result = (|| {
        let mut snapshot = Snapshot {
            origin: Some(base.clone()),
            version: get(&agent, &base, &sid, "/api/info/version")
                .ok()
                .and_then(|body| version_from(&body)),
            domains: get(&agent, &base, &sid, "/api/domains")?,
            lists: get(&agent, &base, &sid, "/api/lists")?,
            clients: get(&agent, &base, &sid, "/api/clients")?,
            ..Snapshot::default()
        };
        snapshot.groups = get(&agent, &base, &sid, "/api/groups").ok();
        snapshot.dns = get(&agent, &base, &sid, "/api/config/dns").ok();
        parse(&snapshot)
    })();
    // Die Session wird in jedem Fall beendet, damit kein Zugang offen bleibt.
    let _ = agent
        .delete(format!("{base}/api/auth"))
        .header("X-FTL-SID", &sid)
        .call();
    result
}

/// Version der Quelle abfragen, ohne etwas zu uebernehmen.
pub fn probe(base_url: &str, password: &str) -> Result<SourceInfo, ImportError> {
    let base = crate::normalise_base_url(base_url)?;
    let agent = crate::agent();
    let sid = login(&agent, &base, password)?;
    let version = get(&agent, &base, &sid, "/api/info/version")
        .ok()
        .and_then(|body| version_from(&body));
    let _ = agent
        .delete(format!("{base}/api/auth"))
        .header("X-FTL-SID", &sid)
        .call();
    Ok(SourceInfo {
        kind: SourceKind::PiHole6,
        version,
        origin: Some(base),
    })
}

fn login(agent: &ureq::Agent, base: &str, password: &str) -> Result<String, ImportError> {
    // Rumpf von Hand, damit das Passwort nur in dieser Zeichenkette steht.
    let body = serde_json::json!({ "password": password }).to_string();
    let response = agent
        .post(format!("{base}/api/auth"))
        .header("Content-Type", "application/json")
        .send(&body)
        .map_err(|error| ImportError::Unreachable(transport_text(&error)))?;
    check_status(response.status().as_u16(), "/api/auth")?;
    let body = read_capped(response.into_body().into_reader(), "/api/auth")?;
    #[derive(Deserialize)]
    struct Auth {
        session: Session,
    }
    #[derive(Deserialize)]
    struct Session {
        valid: bool,
        sid: Option<String>,
    }
    let auth: Auth = serde_json::from_str(&body).map_err(|_| ImportError::Malformed {
        path: "/api/auth".to_owned(),
    })?;
    match auth.session.sid {
        Some(sid) if auth.session.valid && !sid.is_empty() => Ok(sid),
        _ => Err(ImportError::Unauthorized),
    }
}

fn get(agent: &ureq::Agent, base: &str, sid: &str, path: &str) -> Result<String, ImportError> {
    let response = agent
        .get(format!("{base}{path}"))
        .header("X-FTL-SID", sid)
        .call()
        .map_err(|error| ImportError::Unreachable(transport_text(&error)))?;
    check_status(response.status().as_u16(), path)?;
    read_capped(response.into_body().into_reader(), path)
}

/// Fehlertext der Verbindung, ohne Adresse und ohne Zugangsdaten.
pub(crate) fn transport_text(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Io(_) => "Verbindung fehlgeschlagen".to_owned(),
        ureq::Error::Timeout(_) => "Zeitgrenze erreicht".to_owned(),
        _ => "Verbindung abgebrochen".to_owned(),
    }
}

/// Core-Version aus `GET /api/info/version`.
pub fn version_from(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value
        .pointer("/version/core/local/version")?
        .as_str()
        .map(str::to_owned)
}

#[derive(Deserialize)]
struct DomainsBody {
    domains: Vec<DomainEntry>,
}

#[derive(Deserialize)]
struct DomainEntry {
    domain: String,
    /// `allow` oder `deny`.
    #[serde(rename = "type")]
    kind: String,
    /// `exact` oder `regex`.
    #[serde(rename = "kind")]
    form: String,
    #[serde(default = "enabled_default")]
    enabled: bool,
}

#[derive(Deserialize)]
struct ListsBody {
    lists: Vec<ListEntry>,
}

#[derive(Deserialize)]
struct ListEntry {
    address: String,
    #[serde(default)]
    comment: Option<String>,
    #[serde(default = "enabled_default")]
    enabled: bool,
    /// `block` oder `allow`.
    #[serde(rename = "type", default)]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct ClientsBody {
    clients: Vec<ClientEntry>,
}

#[derive(Deserialize)]
struct ClientEntry {
    client: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    comment: Option<String>,
}

/// Die gelesenen Antworten in das Zwischenformat uebersetzen.
pub fn parse(snapshot: &Snapshot) -> Result<Import, ImportError> {
    let mut import = Import::new(SourceInfo {
        kind: SourceKind::PiHole6,
        version: snapshot.version.clone(),
        origin: snapshot.origin.clone(),
    });

    let domains: DomainsBody =
        serde_json::from_str(&snapshot.domains).map_err(|_| ImportError::Malformed {
            path: "/api/domains".to_owned(),
        })?;
    for entry in &domains.domains {
        let allow = entry.kind.eq_ignore_ascii_case("allow");
        let item = if allow {
            SkippedItem::AllowRule
        } else {
            SkippedItem::BlockRule
        };
        if entry.form.eq_ignore_ascii_case("regex") {
            // Pi-hole schreibt Wildcards als Regex, nur diese Form bleibt uebernehmbar.
            match validate::wildcard_from_regex(&entry.domain) {
                Some(domain) if allow => import.allow.push(Rule {
                    domain,
                    enabled: entry.enabled,
                }),
                Some(domain) => import.block.push(Rule {
                    domain,
                    enabled: entry.enabled,
                }),
                None => rules::skip(&mut import, item, &entry.domain, SkipReason::Regex),
            }
            continue;
        }
        if allow {
            rules::push_allow(&mut import, &entry.domain, entry.enabled);
        } else {
            rules::push_block(&mut import, &entry.domain, entry.enabled);
        }
    }

    let lists: ListsBody =
        serde_json::from_str(&snapshot.lists).map_err(|_| ImportError::Malformed {
            path: "/api/lists".to_owned(),
        })?;
    for entry in &lists.lists {
        if import.subscriptions.len() >= limits::MAX_SUBSCRIPTIONS {
            rules::skip(
                &mut import,
                SkippedItem::Subscription,
                &entry.address,
                SkipReason::LimitReached,
            );
            continue;
        }
        match validate::subscription_url(&entry.address) {
            Ok(url) => {
                let kind = match entry.kind.as_deref() {
                    Some(kind) if kind.eq_ignore_ascii_case("allow") => ListKind::Allow,
                    _ => ListKind::Block,
                };
                let name =
                    validate::name(entry.comment.as_deref()).unwrap_or_else(|| fallback_name(&url));
                import.subscriptions.push(Subscription {
                    url,
                    name,
                    kind,
                    enabled: entry.enabled,
                });
            }
            Err(reason) => rules::skip(
                &mut import,
                SkippedItem::Subscription,
                &entry.address,
                reason,
            ),
        }
    }

    let clients: ClientsBody =
        serde_json::from_str(&snapshot.clients).map_err(|_| ImportError::Malformed {
            path: "/api/clients".to_owned(),
        })?;
    for entry in &clients.clients {
        // Pi-hole fuehrt den vergebenen Namen im Kommentar, `name` ist der
        // aufgeloeste Hostname und meist leer.
        let name = validate::name(entry.comment.as_deref())
            .or_else(|| validate::name(entry.name.as_deref()));
        push_device(&mut import, &entry.client, name);
    }

    if let Some(body) = &snapshot.groups {
        note_groups(&mut import, body);
    }
    if let Some(body) = &snapshot.dns {
        note_local_zone(&mut import, body);
    }
    import.note(Topic::Accounts, 0, Vec::new());
    import.dedup();
    Ok(import)
}

/// Geraet uebernehmen, sonst mit Grund vermerken.
pub(crate) fn push_device(import: &mut Import, raw: &str, name: Option<String>) {
    let Some(name) = name else {
        rules::skip(import, SkippedItem::Device, raw, SkipReason::NoName);
        return;
    };
    if import.devices.len() >= limits::MAX_DEVICES {
        rules::skip(import, SkippedItem::Device, raw, SkipReason::LimitReached);
        return;
    }
    match validate::device_target(raw) {
        Ok(target) => import.devices.push(Device { target, name }),
        Err(reason) => {
            if import.skipped.len() < limits::MAX_SKIPPED {
                import.skip_with(SkippedItem::Device, raw, reason, &name);
            }
        }
    }
}

/// Name aus der URL, wenn die Quelle keinen Kommentar fuehrt.
pub(crate) fn fallback_name(url: &str) -> String {
    let host = url
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("Liste");
    validate::safe_text(host, limits::MAX_NAME)
}

fn note_groups(import: &mut Import, body: &str) {
    #[derive(Deserialize)]
    struct Groups {
        groups: Vec<Group>,
    }
    #[derive(Deserialize)]
    struct Group {
        name: String,
    }
    let Ok(groups) = serde_json::from_str::<Groups>(body) else {
        return;
    };
    let names: Vec<String> = groups
        .groups
        .iter()
        .map(|group| group.name.clone())
        .collect();
    import.note(Topic::Groups, names.len(), names);
}

fn note_local_zone(import: &mut Import, body: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return;
    };
    for (pointer, topic) in [
        ("/config/dns/hosts", Topic::LocalRecords),
        ("/config/dns/cnameRecords", Topic::Rewrites),
    ] {
        let entries: Vec<String> = value
            .pointer(pointer)
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        import.note(topic, entries.len(), entries);
    }
    for (pointer, topic) in [
        ("/config/dns/upstreams", Topic::Upstreams),
        ("/config/dns/revServers", Topic::DnsOptions),
    ] {
        let count = value
            .pointer(pointer)
            .and_then(serde_json::Value::as_array)
            .map_or(0, Vec::len);
        import.note(topic, count, Vec::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(domains: &str) -> Snapshot {
        Snapshot {
            domains: domains.to_owned(),
            lists: r#"{"lists":[]}"#.to_owned(),
            clients: r#"{"clients":[]}"#.to_owned(),
            ..Snapshot::default()
        }
    }

    #[test]
    fn a_switched_off_entry_arrives_switched_off() {
        let import = parse(&snapshot(
            r#"{"domains":[
                {"domain":"aktiv.test","type":"deny","kind":"exact","enabled":true},
                {"domain":"ruht.test","type":"deny","kind":"exact","enabled":false},
                {"domain":"frei.test","type":"allow","kind":"exact","enabled":false},
                {"domain":"(\\.|^)wild\\.test$","type":"deny","kind":"regex","enabled":false}
            ]}"#,
        ))
        .expect("gelesen");
        assert_eq!(
            import
                .block
                .iter()
                .map(|rule| (rule.domain.as_str(), rule.enabled))
                .collect::<Vec<_>>(),
            [
                ("aktiv.test", true),
                ("ruht.test", false),
                ("wild.test", false)
            ]
        );
        assert_eq!(
            import.allow,
            [crate::model::Rule {
                domain: "frei.test".to_owned(),
                enabled: false
            }]
        );
    }

    #[test]
    fn a_missing_switch_counts_as_on() {
        let import = parse(&snapshot(
            r#"{"domains":[{"domain":"ohne.test","type":"deny","kind":"exact"}]}"#,
        ))
        .expect("gelesen");
        assert!(import.block.iter().all(|rule| rule.enabled));
    }
}
