// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Pi-hole v5 ueber den Dateiweg: entweder das Teleporter-Archiv oder die
//! `gravity.db` selbst. Beide tragen dieselben Tabellen, `domainlist` mit
//! Typ 0 Allow exakt, 1 Deny exakt, 2 Allow Regex, 3 Deny Regex.
//!
//! `setupVars.conf` wird nie gelesen: dort steht das Webpasswort.

use std::io::Read;

use serde::Deserialize;

use crate::model::{
    Import, ListKind, SkipReason, SkippedItem, SourceInfo, SourceKind, Subscription, Topic,
};
use crate::source::pihole6::{fallback_name, push_device};
use crate::sqlite::Database;
use crate::{ImportError, limits, rules, validate};

/// Typ einer Zeile in `domainlist`.
const TYPE_ALLOW_EXACT: i64 = 0;
const TYPE_DENY_EXACT: i64 = 1;
const TYPE_ALLOW_REGEX: i64 = 2;
const TYPE_DENY_REGEX: i64 = 3;

/// Eine Zeile aus `domainlist`, in beiden Wegen gleich.
struct DomainRow {
    kind: i64,
    domain: String,
}

/// Ein Abo aus `adlist`.
struct ListRow {
    address: String,
    comment: Option<String>,
    enabled: bool,
}

/// Ein Client aus `client`.
struct ClientRow {
    target: String,
    comment: Option<String>,
}

/// Was beide Wege liefern, bevor validiert wird.
#[derive(Default)]
struct Raw {
    version: Option<String>,
    domains: Vec<DomainRow>,
    lists: Vec<ListRow>,
    clients: Vec<ClientRow>,
    groups: Vec<String>,
    local_records: Vec<String>,
    cnames: Vec<String>,
}

/// `gravity.db` lesen.
pub fn read_gravity_db(bytes: Vec<u8>, origin: Option<String>) -> Result<Import, ImportError> {
    if bytes.len() as u64 > limits::MAX_UPLOAD_BYTES {
        return Err(ImportError::TooLarge);
    }
    let db = Database::open(bytes)?;
    let mut raw = Raw {
        version: gravity_version(&db),
        ..Raw::default()
    };
    for row in db.rows("domainlist")? {
        let pick = |name: &str| column(&db, "domainlist", name).and_then(|at| row.get(at));
        let (Some(kind), Some(domain)) = (
            pick("type").and_then(crate::sqlite::Value::int),
            pick("domain").and_then(crate::sqlite::Value::text),
        ) else {
            continue;
        };
        raw.domains.push(DomainRow {
            kind,
            domain: domain.to_owned(),
        });
    }
    for row in db.rows("adlist")? {
        let pick = |name: &str| column(&db, "adlist", name).and_then(|at| row.get(at));
        let Some(address) = pick("address").and_then(crate::sqlite::Value::text) else {
            continue;
        };
        raw.lists.push(ListRow {
            address: address.to_owned(),
            comment: pick("comment")
                .and_then(crate::sqlite::Value::text)
                .map(str::to_owned),
            enabled: pick("enabled")
                .and_then(crate::sqlite::Value::int)
                .is_none_or(|value| value != 0),
        });
    }
    for row in db.rows("client")? {
        let pick = |name: &str| column(&db, "client", name).and_then(|at| row.get(at));
        let Some(target) = pick("ip").and_then(crate::sqlite::Value::text) else {
            continue;
        };
        raw.clients.push(ClientRow {
            target: target.to_owned(),
            comment: pick("comment")
                .and_then(crate::sqlite::Value::text)
                .map(str::to_owned),
        });
    }
    if let Ok(rows) = db.rows("group") {
        for row in rows {
            if let Some(name) = column(&db, "group", "name")
                .and_then(|at| row.get(at))
                .and_then(crate::sqlite::Value::text)
            {
                raw.groups.push(name.to_owned());
            }
        }
    }
    Ok(build(raw, origin))
}

/// Teleporter-Archiv lesen: `tar.gz` mit den Tabellen als JSON.
pub fn read_teleporter(bytes: &[u8], origin: Option<String>) -> Result<Import, ImportError> {
    if bytes.len() as u64 > limits::MAX_UPLOAD_BYTES {
        return Err(ImportError::TooLarge);
    }
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let entries = archive
        .entries()
        .map_err(|_| ImportError::BadFile("Archiv nicht lesbar".into()))?;
    let mut files: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for entry in entries {
        let mut entry = entry.map_err(|_| ImportError::BadFile("Archiv nicht lesbar".into()))?;
        if entry.size() > limits::MAX_ARCHIVE_ENTRY_BYTES {
            return Err(ImportError::TooLarge);
        }
        let name = entry
            .path()
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let name = name.trim_start_matches("./").to_owned();
        // Nur die gebrauchten Dateien, nie `setupVars.conf`.
        let wanted = matches!(
            name.as_str(),
            "adlist.json"
                | "blacklist.exact.json"
                | "blacklist.regex.json"
                | "whitelist.exact.json"
                | "whitelist.regex.json"
                | "client.json"
                | "group.json"
                | "custom.list"
        ) || name.ends_with("05-pihole-custom-cname.conf");
        if !wanted {
            continue;
        }
        let mut text = String::new();
        if entry.read_to_string(&mut text).is_err() {
            continue;
        }
        let key = if name.ends_with("05-pihole-custom-cname.conf") {
            "cname.conf".to_owned()
        } else {
            name
        };
        files.insert(key, text);
    }
    if files.is_empty() {
        return Err(ImportError::BadFile(
            "kein Teleporter-Archiv von Pi-hole v5".into(),
        ));
    }

    #[derive(Deserialize)]
    struct DomainFile {
        #[serde(default)]
        #[serde(rename = "type")]
        kind: Option<i64>,
        domain: String,
    }
    #[derive(Deserialize)]
    struct ListFile {
        address: String,
        #[serde(default)]
        comment: Option<String>,
        #[serde(default)]
        enabled: Option<i64>,
    }
    #[derive(Deserialize)]
    struct ClientFile {
        ip: String,
        #[serde(default)]
        comment: Option<String>,
    }
    #[derive(Deserialize)]
    struct GroupFile {
        name: String,
    }

    let mut raw = Raw::default();
    for (file, fallback) in [
        ("blacklist.exact.json", TYPE_DENY_EXACT),
        ("blacklist.regex.json", TYPE_DENY_REGEX),
        ("whitelist.exact.json", TYPE_ALLOW_EXACT),
        ("whitelist.regex.json", TYPE_ALLOW_REGEX),
    ] {
        let Some(text) = files.get(file) else {
            continue;
        };
        let entries: Vec<DomainFile> = serde_json::from_str(text)
            .map_err(|_| ImportError::BadFile(format!("{file} unverstaendlich")))?;
        for entry in entries {
            raw.domains.push(DomainRow {
                kind: entry.kind.unwrap_or(fallback),
                domain: entry.domain,
            });
        }
    }
    if let Some(text) = files.get("adlist.json") {
        let entries: Vec<ListFile> = serde_json::from_str(text)
            .map_err(|_| ImportError::BadFile("adlist.json unverstaendlich".into()))?;
        for entry in entries {
            raw.lists.push(ListRow {
                address: entry.address,
                comment: entry.comment,
                enabled: entry.enabled.is_none_or(|value| value != 0),
            });
        }
    }
    if let Some(text) = files.get("client.json") {
        let entries: Vec<ClientFile> = serde_json::from_str(text)
            .map_err(|_| ImportError::BadFile("client.json unverstaendlich".into()))?;
        for entry in entries {
            raw.clients.push(ClientRow {
                target: entry.ip,
                comment: entry.comment,
            });
        }
    }
    if let Some(text) = files.get("group.json")
        && let Ok(entries) = serde_json::from_str::<Vec<GroupFile>>(text)
    {
        raw.groups = entries.into_iter().map(|group| group.name).collect();
    }
    if let Some(text) = files.get("custom.list") {
        raw.local_records = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_owned)
            .collect();
    }
    if let Some(text) = files.get("cname.conf") {
        raw.cnames = text
            .lines()
            .filter_map(|line| line.trim().strip_prefix("cname="))
            .map(str::to_owned)
            .collect();
    }
    Ok(build(raw, origin))
}

/// Schemaversion aus der Tabelle `info`, nur als Hinweis.
fn gravity_version(db: &Database) -> Option<String> {
    let rows = db.rows("info").ok()?;
    let key = column(db, "info", "property")?;
    let value = column(db, "info", "value")?;
    rows.iter()
        .find(|row| row.get(key).and_then(crate::sqlite::Value::text) == Some("version"))
        .and_then(|row| row.get(value))
        .and_then(crate::sqlite::Value::text)
        .map(|version| format!("gravity.db Schema {version}"))
}

fn column(db: &Database, table: &str, name: &str) -> Option<usize> {
    db.columns(table)?
        .iter()
        .position(|column| column.eq_ignore_ascii_case(name))
}

/// Rohdaten beider Wege in das Zwischenformat uebersetzen.
fn build(raw: Raw, origin: Option<String>) -> Import {
    let mut import = Import::new(SourceInfo {
        kind: SourceKind::PiHole5,
        version: raw.version,
        origin,
    });

    for row in &raw.domains {
        let allow = matches!(row.kind, TYPE_ALLOW_EXACT | TYPE_ALLOW_REGEX);
        let item = if allow {
            SkippedItem::AllowRule
        } else {
            SkippedItem::BlockRule
        };
        if matches!(row.kind, TYPE_ALLOW_REGEX | TYPE_DENY_REGEX) {
            match validate::wildcard_from_regex(&row.domain) {
                Some(domain) if allow => import.allow.push(domain),
                Some(domain) => import.block.push(domain),
                None => rules::skip(&mut import, item, &row.domain, SkipReason::Regex),
            }
            continue;
        }
        if allow {
            rules::push_allow(&mut import, &row.domain);
        } else {
            rules::push_block(&mut import, &row.domain);
        }
    }

    for row in &raw.lists {
        if import.subscriptions.len() >= limits::MAX_SUBSCRIPTIONS {
            rules::skip(
                &mut import,
                SkippedItem::Subscription,
                &row.address,
                SkipReason::LimitReached,
            );
            continue;
        }
        match validate::subscription_url(&row.address) {
            Ok(url) => {
                let name =
                    validate::name(row.comment.as_deref()).unwrap_or_else(|| fallback_name(&url));
                import.subscriptions.push(Subscription {
                    url,
                    name,
                    // v5 kennt nur Blocklisten in `adlist`.
                    kind: ListKind::Block,
                    enabled: row.enabled,
                });
            }
            Err(reason) => {
                rules::skip(&mut import, SkippedItem::Subscription, &row.address, reason)
            }
        }
    }

    for row in &raw.clients {
        let name = validate::name(row.comment.as_deref());
        push_device(&mut import, &row.target, name);
    }

    import.note(Topic::Groups, raw.groups.len(), raw.groups.clone());
    import.note(
        Topic::LocalRecords,
        raw.local_records.len(),
        raw.local_records.clone(),
    );
    import.note(Topic::Rewrites, raw.cnames.len(), raw.cnames.clone());
    import.dedup();
    import
}
