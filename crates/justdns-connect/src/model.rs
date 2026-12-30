// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Stored JustConnect data and its validation.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

pub const MAX_FOLDERS: usize = 100;
pub const MAX_HOSTS: usize = 1000;
pub const MAX_CREDENTIALS: usize = 500;
pub const MAX_GRANTS: usize = 200;
pub const MAX_SCRIPTS: usize = 100;
pub const MAX_SCRIPT_CONTENT: usize = 64_000;
pub const MAX_SCRIPT_PARAMS: usize = 20;
const MAX_NAME: usize = 64;
const MAX_DESCRIPTION: usize = 256;
const MAX_ADDRESS: usize = 253;
const MAX_HOST_KEY: usize = 512;
const MAX_CRON_EXPRESSION: usize = 128;
const MAX_PARAM_KEY: usize = 32;

fn is_false(v: &bool) -> bool {
    !v
}

/// Everything in `justconnect.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Data {
    pub folders: Vec<Folder>,
    pub hosts: Vec<Host>,
    pub credentials: Vec<Credential>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<Script>,
}

/// Shared folder. Its grants apply to every host in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub grants: Vec<Grant>,
}

/// One SSH target.
///
/// Shared: `folder` set, `owner` empty. Private: `owner` set, `folder` empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Host {
    pub id: String,
    pub name: String,
    /// IP or hostname.
    pub address: String,
    pub port: u16,
    pub username: String,
    #[serde(default)]
    pub protocol: HostProtocol,
    pub folder: Option<String>,
    pub owner: Option<String>,
    /// Credential id; `None` asks at every connect.
    pub credential: Option<String>,
    /// Trusted host key (`<alg> SHA256:<fp>`), set on first connect.
    pub host_key: Option<String>,
    /// Replaces the folder grants for this host when set.
    pub grants: Option<Vec<Grant>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Forward the host SSH agent to the remote.
    #[serde(default, skip_serializing_if = "is_false")]
    pub agent_forwarding: bool,
    /// Record terminal I/O (asciicast v2 JSONL).
    #[serde(default, skip_serializing_if = "is_false")]
    pub record_session: bool,
}

impl Host {
    pub fn is_private(&self) -> bool {
        self.owner.is_some()
    }
}

/// What one JustDNS user may do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Grant {
    pub user: String,
    pub connect: bool,
    pub use_credential: bool,
    pub manage: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CredentialKind {
    #[default]
    Key,
    Password,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostProtocol {
    #[default]
    Ssh,
    Rdp,
}

/// Metadata of a stored key or password. The secret itself is sealed elsewhere.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Credential {
    pub id: String,
    pub name: String,
    pub kind: CredentialKind,
    /// Set for a private credential.
    pub owner: Option<String>,
    /// OpenSSH public key line, keys only.
    pub public_key: Option<String>,
}

/// Shell for script execution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptShell {
    #[default]
    Bash,
    Sh,
}

/// A reusable script that can run on one or more hosts via SSH.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Script {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub content: String,
    pub shell: ScriptShell,
    /// Seconds before the command is killed on a host.
    #[serde(default = "default_script_timeout")]
    pub timeout_secs: u32,
    // immer senden, auch leer: die UI liest die Laenge direkt
    #[serde(default)]
    pub parameters: Vec<ScriptParam>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<CronSchedule>,
}

fn default_script_timeout() -> u32 {
    60
}

/// A user-defined parameter that is substituted into the script content
/// as `{{key}}` before execution.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScriptParam {
    pub key: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub default_value: String,
    #[serde(default)]
    pub required: bool,
}

/// Recurring execution schedule for a script.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CronSchedule {
    pub expression: String,
    pub enabled: bool,
    pub target_hosts: Vec<String>,
}

/// 5-field cron: minute hour dom month dow. Ranges, lists, steps, wildcards.
fn validate_cron(expr: &str) -> Result<(), String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!("cron: expected 5 fields, got {}", fields.len()));
    }
    let limits: [(u32, u32); 5] = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 7)];
    let names: [&str; 5] = ["minute", "hour", "day-of-month", "month", "day-of-week"];
    for (i, field) in fields.iter().enumerate() {
        let (lo, hi) = limits[i];
        for part in field.split(',') {
            let (range, step) = match part.split_once('/') {
                Some((r, s)) => {
                    let sv: u32 = s.parse().map_err(|_| format!("cron {}: invalid step {s:?}", names[i]))?;
                    if sv == 0 || sv > hi {
                        return Err(format!("cron {}: step {sv} out of range", names[i]));
                    }
                    (r, Some(sv))
                }
                None => (part, None),
            };
            if range == "*" {
                continue;
            }
            let (a, b) = match range.split_once('-') {
                Some((a, b)) => (a, Some(b)),
                None => (range, None),
            };
            let av: u32 = a.parse().map_err(|_| format!("cron {}: invalid value {a:?}", names[i]))?;
            if av < lo || av > hi {
                return Err(format!("cron {}: {av} out of range {lo}-{hi}", names[i]));
            }
            if let Some(b) = b {
                let bv: u32 = b.parse().map_err(|_| format!("cron {}: invalid value {b:?}", names[i]))?;
                if bv < lo || bv > hi {
                    return Err(format!("cron {}: {bv} out of range {lo}-{hi}", names[i]));
                }
            }
            if step.is_some() && range == "*" {
                // already handled
            }
        }
    }
    Ok(())
}

fn check_name(what: &str, name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(format!("{what}: name is empty"));
    }
    if trimmed != name {
        return Err(format!("{what}: name has leading or trailing spaces"));
    }
    if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(format!("{what}: name too long or has control characters"));
    }
    Ok(())
}

fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 32 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(format!("invalid id {id:?}"));
    }
    Ok(())
}

/// IPv4, IPv6 (optionally in brackets) or DNS name.
pub fn valid_address(address: &str) -> bool {
    if address.is_empty() || address.len() > MAX_ADDRESS {
        return false;
    }
    let bare = address
        .strip_prefix('[')
        .and_then(|a| a.strip_suffix(']'))
        .unwrap_or(address);
    if bare.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    bare.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

fn valid_username(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'@' | b'\\' | b'$')
        })
}

fn check_grants(what: &str, grants: &[Grant]) -> Result<(), String> {
    if grants.len() > MAX_GRANTS {
        return Err(format!("{what}: too many grants"));
    }
    let mut seen = HashSet::new();
    for grant in grants {
        if grant.user.is_empty() || grant.user.len() > MAX_NAME {
            return Err(format!("{what}: grant without user"));
        }
        if !seen.insert(grant.user.as_str()) {
            return Err(format!("{what}: user {:?} granted twice", grant.user));
        }
    }
    Ok(())
}

/// One grant per user, rights joined, sorted by user.
fn merge_grants(grants: Vec<Grant>) -> Vec<Grant> {
    let mut out: Vec<Grant> = Vec::new();
    for g in grants {
        match out.iter_mut().find(|o| o.user == g.user) {
            Some(o) => {
                o.connect |= g.connect;
                o.use_credential |= g.use_credential;
                o.manage |= g.manage;
            }
            None => out.push(g),
        }
    }
    out.sort_by(|a, b| a.user.cmp(&b.user));
    out
}

impl Grant {
    /// `manage` implies the rest, `use_credential` implies `connect`.
    pub fn normalised(mut self) -> Self {
        if self.manage {
            self.use_credential = true;
            self.connect = true;
        }
        if self.use_credential {
            self.connect = true;
        }
        self
    }
}

impl Data {
    /// Normalise grants in place.
    pub fn normalise(&mut self) {
        for folder in &mut self.folders {
            folder.grants = std::mem::take(&mut folder.grants)
                .into_iter()
                .map(Grant::normalised)
                .collect();
        }
        for host in &mut self.hosts {
            if let Some(grants) = host.grants.take() {
                host.grants = Some(grants.into_iter().map(Grant::normalised).collect());
            }
        }
    }

    pub fn folder(&self, id: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    pub fn host(&self, id: &str) -> Option<&Host> {
        self.hosts.iter().find(|h| h.id == id)
    }

    pub fn credential(&self, id: &str) -> Option<&Credential> {
        self.credentials.iter().find(|c| c.id == id)
    }

    pub fn script(&self, id: &str) -> Option<&Script> {
        self.scripts.iter().find(|s| s.id == id)
    }

    /// Full consistency check, run before every write.
    pub fn validate(&self) -> Result<(), String> {
        if self.folders.len() > MAX_FOLDERS {
            return Err(format!("at most {MAX_FOLDERS} folders"));
        }
        if self.hosts.len() > MAX_HOSTS {
            return Err(format!("at most {MAX_HOSTS} hosts"));
        }
        if self.credentials.len() > MAX_CREDENTIALS {
            return Err(format!("at most {MAX_CREDENTIALS} credentials"));
        }

        let mut ids = HashSet::new();
        let mut folder_names = HashSet::new();
        for folder in &self.folders {
            check_id(&folder.id)?;
            check_name("folder", &folder.name)?;
            if !ids.insert(folder.id.as_str()) {
                return Err(format!("duplicate id {:?}", folder.id));
            }
            if !folder_names.insert(folder.name.to_lowercase()) {
                return Err(format!("folder {:?} exists twice", folder.name));
            }
            check_grants("folder", &folder.grants)?;
        }

        for cred in &self.credentials {
            check_id(&cred.id)?;
            check_name("credential", &cred.name)?;
            if !ids.insert(cred.id.as_str()) {
                return Err(format!("duplicate id {:?}", cred.id));
            }
            if cred.owner.as_deref() == Some("") {
                return Err("credential: empty owner".into());
            }
            if cred.kind == CredentialKind::Password && cred.public_key.is_some() {
                return Err("credential: password with public key".into());
            }
        }

        if self.scripts.len() > MAX_SCRIPTS {
            return Err(format!("at most {MAX_SCRIPTS} scripts"));
        }
        let mut script_names: HashSet<String> = HashSet::new();
        for script in &self.scripts {
            check_id(&script.id)?;
            check_name("script", &script.name)?;
            if !ids.insert(script.id.as_str()) {
                return Err(format!("duplicate id {:?}", script.id));
            }
            if !script_names.insert(script.name.to_lowercase()) {
                return Err(format!("script {:?} exists twice", script.name));
            }
            if script.content.len() > MAX_SCRIPT_CONTENT {
                return Err(format!("script {:?}: content too large", script.name));
            }
            if script.description.len() > MAX_DESCRIPTION {
                return Err(format!("script {:?}: description too long", script.name));
            }
            if script.timeout_secs == 0 || script.timeout_secs > 3600 {
                return Err(format!("script {:?}: timeout must be 1..3600", script.name));
            }
            if script.parameters.len() > MAX_SCRIPT_PARAMS {
                return Err(format!("script {:?}: too many parameters", script.name));
            }
            let mut param_keys = HashSet::new();
            for param in &script.parameters {
                if param.key.is_empty()
                    || param.key.len() > MAX_PARAM_KEY
                    || !param.key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    return Err(format!("script {:?}: invalid parameter key {:?}", script.name, param.key));
                }
                if !param_keys.insert(param.key.as_str()) {
                    return Err(format!("script {:?}: duplicate parameter {:?}", script.name, param.key));
                }
                check_name("parameter", &param.label)?;
            }
            if let Some(schedule) = &script.schedule {
                if schedule.expression.is_empty() || schedule.expression.len() > MAX_CRON_EXPRESSION {
                    return Err(format!("script {:?}: invalid cron expression", script.name));
                }
                validate_cron(&schedule.expression)
                    .map_err(|e| format!("script {:?}: {e}", script.name))?;
                for host_id in &schedule.target_hosts {
                    if self.host(host_id).is_none() {
                        return Err(format!(
                            "script {:?}: schedule references unknown host {:?}",
                            script.name, host_id
                        ));
                    }
                }
            }
        }

        for host in &self.hosts {
            check_id(&host.id)?;
            check_name("host", &host.name)?;
            if !ids.insert(host.id.as_str()) {
                return Err(format!("duplicate id {:?}", host.id));
            }
            if !valid_address(&host.address) {
                return Err(format!("host {:?}: invalid address", host.name));
            }
            if host.port == 0 {
                return Err(format!("host {:?}: invalid port", host.name));
            }
            if !valid_username(&host.username) {
                return Err(format!("host {:?}: invalid user name", host.name));
            }
            if host
                .host_key
                .as_ref()
                .is_some_and(|k| k.is_empty() || k.len() > MAX_HOST_KEY)
            {
                return Err(format!("host {:?}: invalid host key", host.name));
            }
            match (&host.folder, &host.owner) {
                (Some(folder), None) => {
                    if self.folder(folder).is_none() {
                        return Err(format!("host {:?}: unknown folder", host.name));
                    }
                }
                (None, Some(owner)) if !owner.is_empty() => {
                    if host.grants.is_some() {
                        return Err(format!(
                            "host {:?}: private hosts have no grants",
                            host.name
                        ));
                    }
                }
                _ => return Err(format!("host {:?}: needs a folder or an owner", host.name)),
            }
            if let Some(grants) = &host.grants {
                check_grants("host", grants)?;
            }
            if let Some(cred) = &host.credential {
                let Some(cred) = self.credential(cred) else {
                    return Err(format!("host {:?}: unknown credential", host.name));
                };
                // Private host: only own credentials. Shared host: only shared ones.
                if cred.owner != host.owner {
                    return Err(format!(
                        "host {:?}: credential belongs to someone else",
                        host.name
                    ));
                }
            }
        }
        Ok(())
    }

    /// Fix what a merge of single entries can leave behind, the same on every
    /// node: entries sorted by id, same-name folders merged into the lowest id
    /// (grants joined), a host in a missing folder dropped, a missing or foreign
    /// credential unset, broken credentials dropped, grants one per user.
    /// Returns whether anything changed.
    pub fn repair(&mut self) -> bool {
        let before = self.clone();
        self.normalise();
        self.folders.sort_by(|a, b| a.id.cmp(&b.id));
        self.hosts.sort_by(|a, b| a.id.cmp(&b.id));
        self.credentials.sort_by(|a, b| a.id.cmp(&b.id));
        self.scripts.sort_by(|a, b| a.id.cmp(&b.id));
        self.folders.dedup_by(|b, a| a.id == b.id);
        self.hosts.dedup_by(|b, a| a.id == b.id);
        self.credentials.dedup_by(|b, a| a.id == b.id);
        self.scripts.dedup_by(|b, a| a.id == b.id);

        // Same name: keep the lowest id, move hosts and grants over.
        let mut moved: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let mut kept: Vec<Folder> = Vec::new();
        for folder in std::mem::take(&mut self.folders) {
            match kept.iter_mut().find(|k| k.name.to_lowercase() == folder.name.to_lowercase()) {
                Some(k) => {
                    k.grants.extend(folder.grants);
                    moved.insert(folder.id, k.id.clone());
                }
                None => kept.push(folder),
            }
        }
        self.folders = kept;
        for folder in &mut self.folders {
            folder.grants = merge_grants(std::mem::take(&mut folder.grants));
        }

        self.credentials.retain(|c| c.owner.as_deref() != Some(""));
        for cred in &mut self.credentials {
            if cred.kind == CredentialKind::Password {
                cred.public_key = None;
            }
        }

        let folders: HashSet<String> = self.folders.iter().map(|f| f.id.clone()).collect();
        let creds: Vec<(String, Option<String>)> = self
            .credentials
            .iter()
            .map(|c| (c.id.clone(), c.owner.clone()))
            .collect();
        for host in &mut self.hosts {
            if let Some(to) = host.folder.as_ref().and_then(|f| moved.get(f)) {
                host.folder = Some(to.clone());
            }
        }
        self.hosts.retain(|h| match (&h.folder, &h.owner) {
            (Some(folder), None) => folders.contains(folder),
            (None, Some(owner)) => !owner.is_empty(),
            _ => false,
        });
        for host in &mut self.hosts {
            let fits = host.credential.as_ref().is_some_and(|id| {
                creds
                    .iter()
                    .any(|(cid, owner)| cid == id && *owner == host.owner)
            });
            if !fits {
                host.credential = None;
            }
            if host.owner.is_some() {
                host.grants = None;
            }
            if let Some(grants) = host.grants.take() {
                host.grants = Some(merge_grants(grants));
            }
        }
        // Schedule-Targets: entferne Hosts die es nicht mehr gibt.
        let host_ids: HashSet<&str> = self.hosts.iter().map(|h| h.id.as_str()).collect();
        for script in &mut self.scripts {
            if let Some(schedule) = &mut script.schedule {
                schedule.target_hosts.retain(|id| host_ids.contains(id.as_str()));
            }
            if script.timeout_secs == 0 {
                script.timeout_secs = default_script_timeout();
            }
        }

        *self != before
    }

    /// Drop everything a deleted user owned and all grants naming them.
    pub fn remove_user(&mut self, user: &str) {
        let gone: HashSet<String> = self
            .credentials
            .iter()
            .filter(|c| c.owner.as_deref() == Some(user))
            .map(|c| c.id.clone())
            .collect();
        self.credentials.retain(|c| !gone.contains(&c.id));
        self.hosts.retain(|h| h.owner.as_deref() != Some(user));
        for folder in &mut self.folders {
            folder.grants.retain(|g| g.user != user);
        }
        for host in &mut self.hosts {
            if let Some(grants) = &mut host.grants {
                grants.retain(|g| g.user != user);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn sample() -> Data {
        Data {
            folders: vec![Folder {
                id: "f1".into(),
                name: "Server".into(),
                grants: vec![Grant {
                    user: "marco".into(),
                    connect: true,
                    ..Default::default()
                }],
            }],
            hosts: vec![
                Host {
                    id: "h1".into(),
                    name: "pve1".into(),
                    address: "192.168.20.10".into(),
                    port: 22,
                    username: "root".into(),
                    folder: Some("f1".into()),
                    credential: Some("c1".into()),
                    ..Default::default()
                },
                Host {
                    id: "h2".into(),
                    name: "mein-pi".into(),
                    address: "pi.lan".into(),
                    port: 2222,
                    username: "pi".into(),
                    owner: Some("sabine".into()),
                    credential: Some("c2".into()),
                    ..Default::default()
                },
            ],
            credentials: vec![
                Credential {
                    id: "c1".into(),
                    name: "homelab".into(),
                    ..Default::default()
                },
                Credential {
                    id: "c2".into(),
                    name: "pi-pass".into(),
                    kind: CredentialKind::Password,
                    owner: Some("sabine".into()),
                    public_key: None,
                },
            ],
            scripts: Vec::new(),
        }
    }

    #[test]
    fn sample_is_valid() {
        sample().validate().unwrap();
    }

    #[test]
    fn repair_fixes_dangling_references() {
        let mut ok = sample();
        assert!(!ok.repair());

        let mut data = sample();
        data.folders.clear();
        data.credentials.retain(|c| c.id != "c2");
        assert!(data.repair());
        data.validate().unwrap();
        assert_eq!(data.hosts.len(), 1);
        assert_eq!(data.hosts[0].id, "h2");
        assert_eq!(data.hosts[0].credential, None);

        // Same folder name from two nodes: hosts move, grants join, any order.
        let mut a = sample();
        a.folders.push(Folder {
            id: "f0".into(),
            name: "server".into(),
            grants: vec![Grant { user: "marco".into(), manage: true, ..Default::default() }],
        });
        let mut b = a.clone();
        b.folders.reverse();
        assert!(a.repair());
        b.repair();
        assert_eq!(a, b);
        a.validate().unwrap();
        assert_eq!(a.folders.len(), 1);
        assert_eq!(a.folders[0].id, "f0");
        assert!(a.folders[0].grants[0].manage);
        assert_eq!(a.host("h1").unwrap().folder.as_deref(), Some("f0"));
    }

    #[test]
    fn free_ip_and_port() {
        let mut data = sample();
        data.hosts[0].address = "10.0.0.99".into();
        data.hosts[0].port = 65022;
        data.validate().unwrap();
        data.hosts[0].address = "[fd00::1]".into();
        data.validate().unwrap();
    }

    #[test]
    fn rejects_bad_fields() {
        let cases: Vec<fn(&mut Data)> = vec![
            |d: &mut Data| d.hosts[0].address = "evil host".into(),
            |d: &mut Data| d.hosts[0].address = "-x.lan".into(),
            |d: &mut Data| d.hosts[0].port = 0,
            |d: &mut Data| d.hosts[0].username = "root;rm".into(),
            |d: &mut Data| d.hosts[0].name = " pve1".into(),
            |d: &mut Data| d.hosts[0].folder = Some("nope".into()),
            |d: &mut Data| d.hosts[0].folder = None,
            |d: &mut Data| d.hosts[1].folder = Some("f1".into()),
            |d: &mut Data| d.hosts[0].credential = Some("c2".into()),
            |d: &mut Data| d.hosts[1].credential = Some("c1".into()),
            |d: &mut Data| d.hosts[1].grants = Some(vec![]),
            |d: &mut Data| d.hosts[1].id = "h1".into(),
            |d: &mut Data| {
                d.folders.push(Folder {
                    id: "f2".into(),
                    name: "server".into(),
                    grants: vec![],
                })
            },
            |d: &mut Data| {
                d.folders[0].grants.push(Grant {
                    user: "marco".into(),
                    ..Default::default()
                })
            },
        ];
        for (i, case) in cases.iter().enumerate() {
            let mut data = sample();
            case(&mut data);
            assert!(data.validate().is_err(), "case {i} passed");
        }
    }

    #[test]
    fn grant_normalises() {
        let g = Grant {
            user: "a".into(),
            manage: true,
            ..Default::default()
        }
        .normalised();
        assert!(g.connect && g.use_credential);
        let g = Grant {
            user: "a".into(),
            use_credential: true,
            ..Default::default()
        }
        .normalised();
        assert!(g.connect && !g.manage);
    }

    #[test]
    fn remove_user_drops_private_and_grants() {
        let mut data = sample();
        data.remove_user("sabine");
        assert!(data.host("h2").is_none());
        assert!(data.credential("c2").is_none());
        data.remove_user("marco");
        assert!(data.folders[0].grants.is_empty());
        data.validate().unwrap();
    }
}
