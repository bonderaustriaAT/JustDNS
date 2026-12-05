// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Diagnose-Regeln. Neue Regel: Funktion `fn(&Bundle) -> Vec<Finding>` schreiben und in `RULES` eintragen.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::bundle::{Bundle, Event, Level, Outcome};
use crate::util::{
    compact, fmt_bytes, fmt_duration_secs, fmt_ms_short, get, get_arr, get_bool, get_i64, get_str,
    get_u64, port_of, ts_to_ms,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Kritisch,
    Warnung,
    Hinweis,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Kritisch => "Kritisch",
            Severity::Warnung => "Warnung",
            Severity::Hinweis => "Hinweis",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    /// Regel-Kennung, für Tests.
    pub rule: &'static str,
    pub severity: Severity,
    pub title: String,
    pub explanation: String,
    pub todo: String,
    pub evidence: Vec<String>,
}

impl Finding {
    fn new(rule: &'static str, severity: Severity, title: impl Into<String>) -> Self {
        Finding {
            rule,
            severity,
            title: title.into(),
            explanation: String::new(),
            todo: String::new(),
            evidence: Vec::new(),
        }
    }

    fn explain(mut self, s: impl Into<String>) -> Self {
        self.explanation = s.into();
        self
    }

    fn todo(mut self, s: impl Into<String>) -> Self {
        self.todo = s.into();
        self
    }

    fn evidence(mut self, lines: Vec<String>) -> Self {
        self.evidence = lines;
        self
    }

    pub fn to_text(&self) -> String {
        let mut s = format!("[{}] {}\n", self.severity.label(), self.title);
        if !self.explanation.is_empty() {
            s.push_str(&format!("Erklärung: {}\n", self.explanation));
        }
        if !self.todo.is_empty() {
            s.push_str(&format!("Was tun: {}\n", self.todo));
        }
        if !self.evidence.is_empty() {
            s.push_str("Belege:\n");
            for e in &self.evidence {
                s.push_str(&format!("  {e}\n"));
            }
        }
        s
    }
}

type Rule = fn(&Bundle) -> Vec<Finding>;

/// Alle Regeln, Reihenfolge egal (Ergebnis wird nach Schwere sortiert).
pub const RULES: &[Rule] = &[
    rule_port_bind,
    rule_justhome,
    rule_ha_join,
    rule_ha_sync,
    rule_ha_removed,
    rule_upstream,
    rule_unclean_stop,
    rule_panic_crash,
    rule_exit_error,
    rule_feeds,
    rule_tls,
    rule_backup,
    rule_updater_sidecar,
    rule_updater_start,
    rule_updater_heartbeat,
    rule_updater_check,
    rule_liveness,
    rule_journal_dropped,
    rule_log_summary,
    rule_geoip,
    rule_startup_diff,
];

pub fn run_all(b: &Bundle) -> Vec<Finding> {
    let mut out: Vec<Finding> = RULES.iter().flat_map(|r| r(b)).collect();
    out.sort_by_key(|f| f.severity);
    out
}

/// Max. Belegzeilen pro Fund.
const MAX_EVIDENCE: usize = 12;

fn ev_lines<'a>(events: impl IntoIterator<Item = &'a Event>) -> Vec<String> {
    let mut v: Vec<String> = events.into_iter().map(Event::line).collect();
    if v.len() > MAX_EVIDENCE {
        let skipped = v.len() - MAX_EVIDENCE;
        v.drain(..skipped);
        v.insert(0, format!("... {skipped} ältere Einträge ausgelassen"));
    }
    v
}

fn total(events: &[&Event]) -> u64 {
    events.iter().map(|e| e.count).sum()
}

fn is_problem(e: &Event) -> bool {
    matches!(e.outcome, Outcome::Fail | Outcome::Warn)
}

fn lc(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// Normalisierte Action: alte Namen auf neue abbilden.
fn norm_action(a: &str) -> &str {
    match a {
        "listen-up" | "listen-down" => "listen",
        other => other,
    }
}

/// Ereignisse nach (Action, Key) gruppieren, das neueste Ereignis einer Serie ist der Zustand.
/// Ergebnis: Serien (älteste zuerst), deren neuestes Ereignis ein Problem ist.
fn open_series<'a>(
    events: impl IntoIterator<Item = &'a Event>,
    fallback_key: impl Fn(&Event) -> String,
) -> Vec<Vec<&'a Event>> {
    let mut series: BTreeMap<(String, String), Vec<&'a Event>> = BTreeMap::new();
    for e in events {
        let k = e.key.clone().unwrap_or_else(|| fallback_key(e));
        series
            .entry((norm_action(&e.action).to_string(), k))
            .or_default()
            .push(e);
    }
    series
        .into_values()
        .filter_map(|mut s| {
            s.sort_by_key(|e| e.at_ms);
            let last = *s.last()?;
            // alte Bundles: listen-down ohne Outcome fail
            let bad = is_problem(last) || last.action == "listen-down";
            bad.then_some(s)
        })
        .collect()
}

/// Nur die Problem-Ereignisse einer Serie.
fn problems<'a>(series: &[&'a Event]) -> Vec<&'a Event> {
    series
        .iter()
        .copied()
        .filter(|e| is_problem(e) || e.action == "listen-down")
        .collect()
}

// ---------------------------------------------------------------- Ports

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum BindErr {
    InUse,
    Denied,
    NotAvail,
}

/// Zahl hinter "os error ".
fn os_error_code(text: &str) -> Option<u32> {
    let i = text.find("os error ")?;
    let digits: String = text[i + 9..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

fn bind_err(text: &str) -> Option<BindErr> {
    match os_error_code(text) {
        Some(98 | 10048) => return Some(BindErr::InUse),
        Some(13 | 10013) => return Some(BindErr::Denied),
        Some(99 | 10049) => return Some(BindErr::NotAvail),
        _ => {}
    }
    let t = lc(text);
    if t.contains("address in use")
        || t.contains("address already in use")
        || t.contains("addrinuse")
    {
        Some(BindErr::InUse)
    } else if t.contains("permission denied") || t.contains("access is denied") {
        Some(BindErr::Denied)
    } else if t.contains("cannot assign requested address") || t.contains("addrnotavailable") {
        Some(BindErr::NotAvail)
    } else {
        None
    }
}

/// Erste Adresse "ip:port" im Text.
fn find_addr(text: &str) -> Option<String> {
    if let Some(i) = text.find("(address ") {
        let rest = &text[i + 9..];
        let end = rest.find(')').unwrap_or(rest.len());
        return Some(rest[..end].trim().to_string());
    }
    text.split(|c: char| c.is_whitespace() || c == ',' || c == '(' || c == ')')
        .map(|t| t.trim_end_matches(':'))
        .find(|t| {
            let Some((host, port)) = t.rsplit_once(':') else {
                return false;
            };
            !host.is_empty()
                && port.parse::<u16>().is_ok()
                && (host.contains('.') || host.starts_with('['))
                && host
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || ".:[]".contains(c))
        })
        .map(str::to_string)
}

fn port_hint(port: Option<u16>) -> &'static str {
    match port {
        Some(80) | Some(443) => {
            "Port 80/443 belegt sehr oft die Weboberfläche des NAS (Synology DSM, QNAP, Unraid), ein Reverse Proxy oder ein anderer Webserver auf demselben Host."
        }
        Some(53) => {
            "Port 53 belegt oft systemd-resolved, dnsmasq, ein zweiter DNS-Server (Pi-hole, AdGuard) oder libvirt."
        }
        Some(853) => "Port 853 (DoT) nutzt eventuell ein anderer DNS-Dienst auf dem Host.",
        _ => "Ein anderer Dienst auf dem Host nutzt diesen Port bereits.",
    }
}

fn component_label(action: &str, area: &str) -> String {
    match action {
        "blockpage-http" => "Block-Seite HTTP".into(),
        "blockpage-https" => "Block-Seite HTTPS".into(),
        "dot" => "DoT".into(),
        "doh" => "DoH".into(),
        "listen-down" | "listen-up" => "DNS-Listener".into(),
        "policy-rebuild" => "Regeln/Block-Seite".into(),
        _ if area.is_empty() => action.to_string(),
        _ => format!("{area}/{action}"),
    }
}

pub fn rule_port_bind(b: &Bundle) -> Vec<Finding> {
    // (Fehlerart, Komponente, Adresse) -> Belege
    let mut groups: BTreeMap<(BindErr, String, String), Vec<String>> = BTreeMap::new();
    let mut dns_hit = BTreeMap::new();
    // nur Listener, deren neuester Zustand ein Fehler ist
    let series = open_series(b.all_events(), |e| {
        if e.area == "dns" {
            "dns".into()
        } else {
            e.action.clone()
        }
    });
    for e in series.iter().flat_map(|s| problems(s)) {
        let Some(kind) = bind_err(e.detail_str()) else {
            continue;
        };
        let addr = find_addr(e.detail_str()).unwrap_or_else(|| "?".into());
        let is_dns = e.area == "dns" || norm_action(&e.action) == "listen";
        let comp = if is_dns {
            "DNS-Listener".to_string()
        } else {
            match &e.key {
                Some(k) => component_label(k, ""),
                None => component_label(&e.action, &e.area),
            }
        };
        let key = (kind, comp, addr);
        if is_dns {
            dns_hit.insert(key.clone(), true);
        }
        groups.entry(key).or_default().push(e.line());
    }
    // Liveness-Fehler: Summary ist der aktuelle Stand, Startbericht nur ohne Summary
    let mut extra: Vec<(String, String, String)> = Vec::new();
    if let Some(s) = &b.summary {
        for er in get_arr(s, "liveness.errors") {
            extra.push((
                get_str(er, "component").unwrap_or_default(),
                get_str(er, "error").unwrap_or_default(),
                "summary.json".into(),
            ));
        }
    } else if let Some((stamp, r)) = b.startup_reports.first() {
        for er in get_arr(r, "liveness") {
            extra.push((
                get_str(er, "component").unwrap_or_default(),
                get_str(er, "error").unwrap_or_default(),
                format!("startup-{stamp}"),
            ));
        }
    }
    for (comp, err, src) in extra {
        let Some(kind) = bind_err(&err) else { continue };
        let addr = find_addr(&err).unwrap_or_else(|| "?".into());
        let key = (kind, component_label(&comp, ""), addr);
        groups
            .entry(key)
            .or_default()
            .push(format!("{src}: {comp}: {err}"));
    }

    let user_uid = b.system().and_then(|s| get_i64(s, "user.uid"));
    let ipv4 = b
        .system()
        .map(|s| compact(get(s, "network.ipv4").unwrap_or(&Value::Null)))
        .unwrap_or_else(|| "unbekannt".into());
    let mode = b
        .system()
        .and_then(|s| get_str(s, "network.modeGuess"))
        .unwrap_or_else(|| "unbekannt".into());

    groups
        .into_iter()
        .map(|((kind, comp, addr), mut ev)| {
            let port = port_of(&addr);
            let is_dns = dns_hit.contains_key(&(kind, comp.clone(), addr.clone())) || port == Some(53);
            let sev = if is_dns { Severity::Kritisch } else { Severity::Warnung };
            ev.dedup();
            if ev.len() > MAX_EVIDENCE {
                let n = ev.len() - MAX_EVIDENCE;
                ev.drain(..n);
            }
            let (title, expl, todo) = match kind {
                BindErr::InUse => (
                    format!("{comp}: Port {addr} ist bereits belegt"),
                    format!(
                        "JustDNS konnte sich nicht an {addr} binden, weil schon ein anderer Prozess diesen Port nutzt. {}",
                        port_hint(port)
                    ),
                    "Auf dem Host prüfen, wer den Port hält (z. B. `ss -ltnup | grep :PORT`). Den anderen Dienst auf einen anderen Port legen, JustDNS per macvlan eine eigene IP geben oder in JustDNS einen anderen Port bzw. eine bestimmte IP als Bind-Adresse einstellen.".to_string(),
                ),
                BindErr::Denied => (
                    format!("{comp}: keine Berechtigung für {addr}"),
                    format!(
                        "Ports unter 1024 dürfen nur mit root-Rechten oder der Capability CAP_NET_BIND_SERVICE geöffnet werden. Der Prozess läuft als UID {}.",
                        user_uid.map(|u| u.to_string()).unwrap_or_else(|| "unbekannt".into())
                    ),
                    "Container als root starten oder `cap_add: NET_BIND_SERVICE` setzen bzw. `net.ipv4.ip_unprivileged_port_start` senken. Alternativ einen Port über 1024 nutzen und per Port-Mapping weiterleiten.".to_string(),
                ),
                BindErr::NotAvail => (
                    format!("{comp}: Adresse {addr} gibt es auf diesem Host nicht"),
                    format!(
                        "Die konfigurierte Bind-Adresse ist keiner Netzwerkschnittstelle zugeordnet. Typisch: Host-IP eingetragen, obwohl der Container per macvlan eine eigene IP hat (oder umgekehrt). Netzwerkmodus laut Paket: {mode}. Vorhandene IPv4-Adressen: {ipv4}."
                    ),
                    "Bind-Adresse auf 0.0.0.0 oder eine der oben gelisteten Adressen ändern. Bei macvlan die Container-IP verwenden, nicht die Host-IP.".to_string(),
                ),
            };
            Finding::new("port-bind", sev, title)
                .explain(expl)
                .todo(todo)
                .evidence(ev)
        })
        .collect()
}

// ---------------------------------------------------------------- JustHome

pub fn rule_justhome(b: &Bundle) -> Vec<Finding> {
    let mut out = Vec::new();
    let home = b.events("home");
    // Einträge gruppieren: key `check:<entryId>`, sonst erstes Wort (host:port)
    let mut entries: BTreeMap<String, Vec<&Event>> = BTreeMap::new();
    for e in home.iter().filter(|e| e.action == "check") {
        let k = e.key.clone().unwrap_or_else(|| {
            e.detail_str()
                .split_whitespace()
                .next()
                .unwrap_or("?")
                .to_string()
        });
        entries.entry(k).or_default().push(e);
    }
    let mut down: Vec<(String, &Event)> = Vec::new();
    let mut flapped: Vec<&Event> = Vec::new();
    for evs in entries.values() {
        let Some(last) = evs.last() else { continue };
        let again = lc(last.detail_str()).contains("reachable again");
        let name = evs
            .iter()
            .rev()
            .find_map(|e| e.detail_str().split_whitespace().next())
            .unwrap_or("?")
            .to_string();
        if is_problem(last) && !again {
            down.push((name, last));
        } else {
            flapped.extend(evs.iter().copied().filter(|e| is_problem(e)));
        }
    }
    if !down.is_empty() {
        let names: Vec<&str> = down.iter().map(|(n, _)| n.as_str()).collect();
        out.push(
            Finding::new(
                "home-check",
                Severity::Warnung,
                format!(
                    "JustHome: {} Einträge nicht erreichbar ({})",
                    down.len(),
                    names.join(", ")
                ),
            )
            .explain("Die Erreichbarkeitsprüfung läuft von dieser JustDNS-Node aus. Die genannten Portale waren zuletzt nicht erreichbar: entweder sind die Geräte aus, die Adresse oder der Port im Eintrag stimmt nicht, oder die Node kommt aus ihrem Netz (VLAN, Firewall, Docker-Bridge) nicht an die Geräte heran.")
            .todo("Adresse und Port der Einträge prüfen und vom Host der Node aus testen (z. B. `curl -k https://host:port`). Läuft JustDNS in einer Docker-Bridge, kann das LAN-Routing fehlen.")
            .evidence(down.iter().map(|(_, e)| e.line()).collect()),
        );
    } else if !flapped.is_empty() {
        out.push(
            Finding::new(
                "home-check",
                Severity::Hinweis,
                "JustHome: Portale zeitweise nicht erreichbar",
            )
            .explain("Einige Einträge waren im Zeitfenster kurz nicht erreichbar, sind es inzwischen aber wieder.")
            .todo("Nur handeln, wenn es häufig passiert.")
            .evidence(ev_lines(flapped)),
        );
    }
    let refresh_active = home
        .iter()
        .rev()
        .find(|e| e.action == "refresh" && e.outcome != Outcome::Fail)
        .is_some_and(|e| {
            let d = lc(e.detail_str());
            !d.contains("inactive")
                && !d.contains("module off")
                && (d.starts_with("justhome active") || d.contains("module on"))
        });
    let bp_down: Vec<&Event> = open_series(
        b.all_events().filter(|e| {
            let k = e.key.as_deref().unwrap_or(&e.action);
            k.starts_with("blockpage-http") || e.action == "listen-stop"
        }),
        |e| e.action.clone(),
    )
    .iter()
    .flat_map(|s| problems(s))
    .collect();
    let bp_failing = b
        .summary
        .as_ref()
        .map(|s| {
            get_arr(s, "liveness.failing")
                .iter()
                .filter_map(Value::as_str)
                .any(|c| c.starts_with("blockpage"))
        })
        .unwrap_or(false);
    if refresh_active && (!bp_down.is_empty() || bp_failing) {
        out.push(
            Finding::new(
                "home-no-blockpage",
                Severity::Warnung,
                "JustHome ist aktiv, aber die Block-Seite läuft nicht",
            )
            .explain("JustHome wird über die Listener der Block-Seite ausgeliefert. Laut Journal ist JustHome aktiv, die Block-Seiten-Listener sind aber nicht oben. Die Seite ist dadurch im LAN nicht erreichbar.")
            .todo("Zuerst das Port-Problem der Block-Seite lösen (siehe Fund zur Port-Bindung), danach JustHome neu laden.")
            .evidence(ev_lines(bp_down)),
        );
    }
    out
}

// ---------------------------------------------------------------- HA

fn peer_of(detail: &str) -> Option<String> {
    detail
        .split_whitespace()
        .find(|t| t.starts_with("http://") || t.starts_with("https://"))
        .map(|t| t.trim_end_matches([',', ':', ')', ';']).to_string())
}

pub fn rule_ha_join(b: &Bundle) -> Vec<Finding> {
    let fails: Vec<&Event> =
        open_series(b.events("ha").iter().filter(|e| e.action == "join"), |_| {
            "join".into()
        })
        .iter()
        .flat_map(|s| problems(s))
        .collect();
    if fails.is_empty() {
        return Vec::new();
    }
    let has_404 = fails.iter().any(|e| {
        let d = lc(e.detail_str());
        d.contains("404") || d.contains("not found")
    });
    let f = if has_404 {
        Finding::new("ha-join-404", Severity::Kritisch, "Cluster-Beitritt scheitert mit 404")
            .explain("Die Gegenstelle hat den Beitritt mit 404 beantwortet. Mögliche Ursachen: HA ist dort ausgeschaltet oder die Cluster-API geschlossen, es ist kein Cluster-Key gesetzt, diese Node wurde vorher entfernt oder hat den Cluster verlassen, oder es wird die falsche Adresse angesprochen (bei macvlan die Host-IP statt der Container-IP, dort antwortet ein anderer Dienst).")
            .todo("Auf der Gegenstelle HA einschalten und den Key prüfen. Die URL muss die IP des JustDNS-Containers sein (bei macvlan nicht die Host-IP). Wurde die Node entfernt, auf der Gegenstelle wieder freigeben bzw. neu beitreten.")
    } else {
        Finding::new(
            "ha-join",
            Severity::Warnung,
            "Cluster-Beitritt fehlgeschlagen",
        )
        .explain("Der Beitritt zum Cluster hat nicht geklappt. Details stehen in den Belegen.")
        .todo("Erreichbarkeit der Gegenstelle, Key und URL prüfen.")
    };
    vec![f.evidence(ev_lines(fails))]
}

pub fn rule_ha_sync(b: &Bundle) -> Vec<Finding> {
    // nodeId -> URL aus state/ha.json
    let node_url: BTreeMap<String, String> = b
        .state
        .get("ha")
        .map(|ha| {
            get_arr(ha, "ha.peers")
                .iter()
                .filter_map(|p| Some((get_str(p, "peerNodeId")?, get_str(p, "url")?)))
                .collect()
        })
        .unwrap_or_default();
    let mut per_peer: BTreeMap<String, Vec<&Event>> = BTreeMap::new();
    let series = open_series(
        b.events("ha")
            .iter()
            .filter(|e| e.action == "sync" || e.action == "querylog-pull"),
        |e| peer_of(e.detail_str()).unwrap_or_default(),
    );
    for e in series.iter().flat_map(|s| problems(s)) {
        let from_key = e
            .key
            .as_deref()
            .and_then(|k| {
                k.strip_prefix("sync:")
                    .or_else(|| k.strip_prefix("querylog:"))
            })
            .map(|id| node_url.get(id).cloned().unwrap_or_else(|| id.to_string()));
        let peer = from_key
            .or_else(|| peer_of(e.detail_str()))
            .unwrap_or_else(|| "(unbekannte Gegenstelle)".into());
        per_peer.entry(peer).or_default().push(e);
    }
    let mut out: Vec<Finding> = Vec::new();
    // lastError aus state/ha.json
    let mut state_err: BTreeMap<String, String> = BTreeMap::new();
    if let Some(ha) = b.state.get("ha") {
        for p in get_arr(ha, "ha.peers") {
            let url = get_str(p, "url").unwrap_or_else(|| "?".into());
            if let Some(err) = get_str(p, "lastError").filter(|s| !s.is_empty()) {
                let last = get_i64(p, "lastSyncMs")
                    .map(|m| format!(", letzter erfolgreicher Sync {}", fmt_ms_short(m)))
                    .unwrap_or_else(|| ", noch nie erfolgreich synchronisiert".into());
                state_err.insert(url, format!("{err}{last}"));
            }
        }
    }
    let mut peers: Vec<String> = per_peer.keys().cloned().collect();
    for k in state_err.keys() {
        if !peers.contains(k) {
            peers.push(k.clone());
        }
    }
    for peer in peers {
        let evs = per_peer.get(&peer).cloned().unwrap_or_default();
        let mut lines = ev_lines(evs.iter().copied());
        if let Some(se) = state_err.get(&peer) {
            lines.insert(0, format!("state/ha.json: {se}"));
        }
        out.push(
            Finding::new(
                "ha-sync",
                Severity::Warnung,
                format!("Cluster-Sync mit {peer} schlägt fehl"),
            )
            .explain("Diese Node kann die Gegenstelle nicht synchronisieren. Einstellungen und Listen laufen dadurch auseinander.")
            .todo("Erreichbarkeit der Gegenstelle prüfen (Firewall, IP geändert, Container gestoppt), Versionen angleichen, Cluster-Key vergleichen.")
            .evidence(lines),
        );
    }
    out
}

pub fn rule_ha_removed(b: &Bundle) -> Vec<Finding> {
    let mut out = Vec::new();
    // ok-Ereignis mit gleicher Action+Key hebt die Entfernung auf
    let removed: Vec<&Event> = open_series(
        b.events("ha")
            .iter()
            .filter(|e| e.action == "removed-by-peer"),
        |_| "membership".into(),
    )
    .iter()
    .flat_map(|s| problems(s))
    .collect();
    let removed = if removed.is_empty() {
        // alte Bundles: removed-by-peer als info ohne Gegen-Ereignis
        let latest = b
            .events("ha")
            .iter()
            .rfind(|e| e.action == "removed-by-peer");
        match latest {
            Some(e) if e.outcome == Outcome::Info && e.key.is_none() => vec![e],
            _ => Vec::new(),
        }
    } else {
        removed
    };
    let active = !removed.is_empty();
    if active {
        out.push(
            Finding::new(
                "ha-removed",
                Severity::Warnung,
                "Node wurde von einem anderen Cluster-Mitglied entfernt",
            )
            .explain("Ein anderes Mitglied hat diese Node aus dem Cluster genommen. Sie synchronisiert danach nicht mehr.")
            .todo("Falls ungewollt: auf der Hauptnode prüfen, wer entfernt hat (Audit), dann die Node neu beitreten lassen.")
            .evidence(ev_lines(removed)),
        );
    }
    if let Some(ha) = b.state.get("ha") {
        let detached = get_bool(ha, "ha.detached")
            .or_else(|| get_bool(ha, "detached"))
            .unwrap_or(false);
        let enabled = get_bool(ha, "ha.enabled").unwrap_or(false);
        let left = b
            .events("ha")
            .iter()
            .rfind(|e| e.action == "leave")
            .is_some_and(|l| {
                !b.events("ha").iter().any(|e| {
                    e.at_ms > l.at_ms
                        && matches!(e.action.as_str(), "join" | "enable" | "reopen")
                        && e.outcome == Outcome::Ok
                })
            });
        if detached || (!enabled && (left || active)) {
            out.push(
                Finding::new("ha-detached", Severity::Hinweis, "Node ist vom Cluster abgekoppelt")
                    .explain("Diese Node ist aktuell nicht Teil eines Clusters (verlassen, entfernt oder HA aus).")
                    .todo("Wenn sie wieder mitmachen soll: HA einschalten und mit dem Key neu beitreten.")
                    .evidence(vec![format!(
                        "state/ha.json: enabled={enabled}, detached={detached}"
                    )]),
            );
        }
    }
    out
}

// ---------------------------------------------------------------- Upstream

pub fn rule_upstream(b: &Bundle) -> Vec<Finding> {
    let health: Vec<&Event> = b
        .events("upstream")
        .iter()
        .filter(|e| e.action == "health")
        .collect();
    let label = |e: &Event| {
        e.detail_str()
            .split_whitespace()
            .next()
            .unwrap_or("?")
            .to_string()
    };
    let open = open_series(health.iter().copied(), label);
    if open.is_empty() {
        return Vec::new();
    }
    let mut all_labels: Vec<String> = health
        .iter()
        .map(|e| e.key.clone().unwrap_or_else(|| label(e)))
        .collect();
    all_labels.sort();
    all_labels.dedup();
    let names: Vec<String> = open
        .iter()
        .filter_map(|s| s.last().map(|e| e.key.clone().unwrap_or_else(|| label(e))))
        .collect();
    let all_down = names.len() >= all_labels.len();
    let fails: Vec<&Event> = open.iter().flat_map(|s| problems(s)).collect();
    vec![
        Finding::new(
            "upstream-health",
            if all_down { Severity::Kritisch } else { Severity::Warnung },
            format!("Upstream nicht erreichbar: {}", names.join(", ")),
        )
        .explain(if all_down {
            "Kein Upstream ist laut letztem Healthcheck erreichbar. Ohne Upstream kann JustDNS nur Gecachtes und Blocks beantworten."
        } else {
            "Mindestens ein Upstream ist laut letztem Healthcheck nicht erreichbar. JustDNS weicht auf die anderen aus, Antworten können langsamer sein."
        })
        .todo("Internetverbindung und DNS-Ausgang (Port 53/853/443) vom Host prüfen, Upstream-Adressen kontrollieren, ggf. andere Upstreams eintragen.")
        .evidence(ev_lines(fails)),
    ]
}

// ---------------------------------------------------------------- Abstürze

pub fn rule_unclean_stop(b: &Bundle) -> Vec<Finding> {
    let stops: Vec<&Event> = b
        .events("system")
        .iter()
        .filter(|e| e.action == "unclean-stop")
        .collect();
    let mem = b.system().and_then(|s| get(s, "memory"));
    let oom_kills = mem.and_then(|m| get_u64(m, "cgroupOomKills")).unwrap_or(0);
    if stops.is_empty() && oom_kills == 0 {
        return Vec::new();
    }
    let mut lines = ev_lines(stops.iter().copied());
    let mut expl = String::from(
        "JustDNS wurde beendet, ohne sauber herunterzufahren (kein Stop-Eintrag). Typische Ursachen: OOM-Kill durch das Speicherlimit, Stromausfall/Host-Neustart oder `docker kill`.",
    );
    let mut sev = Severity::Warnung;
    if let Some(m) = mem {
        let limit = get_u64(m, "cgroupLimit");
        let peak = get_u64(m, "cgroupPeak");
        let rss = get_u64(m, "processRssBytes");
        if limit.is_some() || peak.is_some() || rss.is_some() {
            lines.push(format!(
                "Speicher: Limit {}, Spitze {}, aktuell RSS {}, OOM-Kills {}",
                limit.map(fmt_bytes).unwrap_or_else(|| "keins".into()),
                peak.map(fmt_bytes).unwrap_or_else(|| "?".into()),
                rss.map(fmt_bytes).unwrap_or_else(|| "?".into()),
                oom_kills
            ));
        }
        if oom_kills > 0 {
            sev = Severity::Kritisch;
            expl.push_str(&format!(
                " Die cgroup meldet {oom_kills} OOM-Kill(s): der Kernel hat den Prozess wegen Speichermangel beendet."
            ));
        } else if let (Some(l), Some(p)) = (limit, peak)
            && l > 0
            && p as f64 >= l as f64 * 0.9
        {
            expl.push_str(" Die Speicherspitze lag bei mindestens 90 % des Limits, ein OOM-Kill ist wahrscheinlich.");
        }
    }
    vec![
        Finding::new(
            "unclean-stop",
            sev,
            format!("Unsauberer Stopp erkannt ({}x)", total(&stops).max(1)),
        )
        .explain(expl)
        .todo("`dmesg`/`journalctl -k` auf dem Host nach \"Out of memory\" durchsuchen und `docker inspect` (OOMKilled) prüfen. Bei OOM: Ursache im Systemlog vor dem Stopp suchen und melden, statt nur das Limit zu erhöhen.")
        .evidence(lines),
    ]
}

pub fn rule_panic_crash(b: &Bundle) -> Vec<Finding> {
    let panics: Vec<&Event> = b
        .events("system")
        .iter()
        .filter(|e| e.action == "panic")
        .collect();
    if panics.is_empty() && b.crash_reports.is_empty() {
        return Vec::new();
    }
    let mut lines = ev_lines(panics.iter().copied());
    for (name, text) in &b.crash_reports {
        let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        lines.push(format!("{name}: {first}"));
    }
    vec![
        Finding::new(
            "panic",
            Severity::Kritisch,
            format!(
                "Programmabsturz (Panic): {} Ereignis(se), {} Absturzbericht(e)",
                total(&panics),
                b.crash_reports.len()
            ),
        )
        .explain("JustDNS ist auf einen internen Fehler gelaufen. Das ist ein Programmfehler, keine Fehlkonfiguration.")
        .todo("Absturzbericht (Reiter Absturzberichte) zusammen mit diesem Bericht an die Entwickler schicken.")
        .evidence(lines),
    ]
}

pub fn rule_exit_error(b: &Bundle) -> Vec<Finding> {
    let ev: Vec<&Event> = b
        .events("system")
        .iter()
        .filter(|e| e.action == "exit-error")
        .collect();
    if ev.is_empty() {
        return Vec::new();
    }
    vec![
        Finding::new("exit-error", Severity::Warnung, "JustDNS hat sich mit Fehler beendet")
            .explain("Der Prozess ist mit einem Fehlercode beendet worden, meist schon beim Start (Konfiguration, Datenverzeichnis, Ports).")
            .todo("Fehlertext in den Belegen lesen; häufig Port-Konflikt, volles oder schreibgeschütztes Datenverzeichnis.")
            .evidence(ev_lines(ev)),
    ]
}

// ---------------------------------------------------------------- Listen

/// Feed-ID: key, sonst Text vor dem ersten ':'.
fn feed_name(e: &Event) -> String {
    if let Some(k) = &e.key {
        return k.clone();
    }
    e.detail_str()
        .split([':', ' '])
        .find(|s| !s.is_empty())
        .unwrap_or("?")
        .to_string()
}

pub fn rule_feeds(b: &Bundle) -> Vec<Finding> {
    let mut out = Vec::new();
    let ev = b.events("lists");
    let is_shrink = |e: &Event| {
        e.action == "feed-shrank" || (e.action == "feed" && lc(e.detail_str()).contains("shrank"))
    };
    // neuester Stand je Feed
    let open = open_series(
        ev.iter()
            .filter(|e| e.action == "feed" || e.action == "refresh"),
        |e| {
            if e.action == "feed" {
                feed_name(e)
            } else {
                "refresh".into()
            }
        },
    );
    let fails: Vec<&Event> = open
        .iter()
        .filter(|s| {
            s.last().is_some_and(|l| {
                l.outcome == Outcome::Fail || (l.outcome == Outcome::Warn && !is_shrink(l))
            })
        })
        .flat_map(|s| problems(s))
        .filter(|e| !is_shrink(e))
        .collect();
    let last_err = b
        .summary
        .as_ref()
        .and_then(|s| get_str(s, "feeds.lastError"))
        .filter(|s| !s.is_empty());
    if !fails.is_empty() || last_err.is_some() {
        let mut names: Vec<String> = fails
            .iter()
            .filter(|e| e.action == "feed")
            .map(|e| feed_name(e))
            .collect();
        names.sort();
        names.dedup();
        let mut lines = ev_lines(fails.iter().copied());
        if let Some(le) = &last_err {
            lines.insert(0, format!("summary.json feeds.lastError: {le}"));
        }
        out.push(
            Finding::new(
                "feed-fail",
                Severity::Warnung,
                if names.is_empty() {
                    "Blocklisten konnten nicht geladen werden".to_string()
                } else {
                    format!("Blocklisten nicht ladbar: {}", names.join(", "))
                },
            )
            .explain("Mindestens eine Liste konnte nicht heruntergeladen oder gelesen werden. JustDNS nutzt dann den letzten gültigen Stand weiter.")
            .todo("URL der Liste im Browser testen, DNS/Internet vom Host prüfen. Dauerhaft kaputte Listen entfernen.")
            .evidence(lines),
        );
    }
    let shrank: Vec<&Event> = ev.iter().filter(|e| is_shrink(e)).collect();
    if !shrank.is_empty() {
        let mut n: Vec<String> = shrank.iter().map(|e| feed_name(e)).collect();
        n.sort();
        n.dedup();
        out.push(
            Finding::new(
                "feed-shrank",
                Severity::Hinweis,
                format!("Blockliste stark geschrumpft: {}", n.join(", ")),
            )
            .explain("Eine Liste hat deutlich weniger Einträge als vorher. Das kann ein Fehler beim Anbieter sein (leere oder abgeschnittene Datei).")
            .todo("Liste beim Anbieter prüfen. Bleibt sie klein, ggf. andere Quelle wählen.")
            .evidence(ev_lines(shrank)),
        );
    }
    out
}

// ---------------------------------------------------------------- TLS, Backup

pub fn rule_tls(b: &Bundle) -> Vec<Finding> {
    let ev: Vec<&Event> = open_series(
        b.all_events().filter(|e| {
            e.action == "cert-store"
                || e.action == "tls-init"
                || e.action == "https-cert"
                || (e.action == "tls" && e.area != "tls")
        }),
        |e| e.area.clone(),
    )
    .iter()
    .flat_map(|s| problems(s))
    .collect();
    if ev.is_empty() {
        return Vec::new();
    }
    vec![
        Finding::new("tls", Severity::Warnung, "Zertifikat oder TLS-Initialisierung fehlgeschlagen")
            .explain("Ein Zertifikat konnte nicht gespeichert oder geladen werden. DoT, DoH und die HTTPS-Block-Seite laufen dann ohne gültiges Zertifikat oder gar nicht.")
            .todo("Zertifikat und Schlüssel (PEM, passendes Paar) prüfen, Schreibrechte im Datenverzeichnis kontrollieren, ggf. Zertifikat neu hochladen.")
            .evidence(ev_lines(ev)),
    ]
}

pub fn rule_backup(b: &Bundle) -> Vec<Finding> {
    let ev: Vec<&Event> = b
        .events("backup")
        .iter()
        .filter(|e| (e.action == "run" || e.action == "prune") && is_problem(e))
        .collect();
    if ev.is_empty() {
        return Vec::new();
    }
    vec![
        Finding::new("backup", Severity::Warnung, format!("Backup fehlgeschlagen ({}x)", total(&ev)))
            .explain("Ein Backup-Lauf ist gescheitert. Häufig: Ziel (SMB/NFS) nicht gemountet, keine Schreibrechte oder Ziel voll.")
            .todo("Backup-Ziel prüfen (Mount, Rechte, freier Platz). Bei NFS mit Zugriffsfehlern SMB als Ziel probieren.")
            .evidence(ev_lines(ev)),
    ]
}

// ---------------------------------------------------------------- Updater

fn updater_status(b: &Bundle) -> Option<&Value> {
    b.state
        .get("updater")
        .and_then(|u| u.get("files").and_then(|f| f.get("status.json")))
}

pub fn rule_updater_sidecar(b: &Bundle) -> Vec<Finding> {
    let mut out = Vec::new();
    if let Some(st) = updater_status(b) {
        let phase = get_str(st, "phase").unwrap_or_default();
        if phase == "failed" || phase == "rolled_back" {
            let mut lines = vec![format!(
                "status.json: phase={phase}, Ziel {}, Meldung: {}",
                get_str(st, "targetVersion").unwrap_or_else(|| "?".into()),
                get_str(st, "message").unwrap_or_default()
            )];
            if let Some(t) = get_i64(st, "updatedAtMs") {
                lines.push(format!("Stand: {}", fmt_ms_short(t)));
            }
            if let (Some(a), Some(c)) = (get_str(st, "ipBefore"), get_str(st, "ipAfter")) {
                lines.push(format!("IP vorher {a}, nachher {c}"));
            }
            out.push(
                Finding::new(
                    "updater-phase",
                    if phase == "failed" { Severity::Kritisch } else { Severity::Warnung },
                    if phase == "failed" {
                        "Update ist fehlgeschlagen"
                    } else {
                        "Update wurde zurückgerollt"
                    },
                )
                .explain("Der Updater-Sidecar konnte die neue Version nicht sauber starten. Bei rolled_back läuft wieder die alte Version.")
                .todo("Updater-Log (Reiter Updater-Log) lesen. Häufig: Image nicht ladbar, neue Version startet nicht (Port), Netzwerk/IP nach dem Neustart anders.")
                .evidence(lines),
            );
        }
    }
    let side: Vec<&Event> = b
        .events("updater")
        .iter()
        .filter(|e| e.action == "sidecar" && e.outcome == Outcome::Fail)
        .collect();
    if !side.is_empty() {
        out.push(
            Finding::new(
                "updater-sidecar",
                Severity::Warnung,
                "Updater-Sidecar meldet Fehler",
            )
            .explain("Der Sidecar, der Updates ausführt, hat Fehler gemeldet.")
            .todo("Updater-Container und dessen Log prüfen.")
            .evidence(ev_lines(side)),
        );
    }
    out
}

pub fn rule_updater_start(b: &Bundle) -> Vec<Finding> {
    let ev: Vec<&Event> = b
        .events("updater")
        .iter()
        .filter(|e| e.action == "start" && is_problem(e))
        .collect();
    if ev.is_empty() {
        return Vec::new();
    }
    vec![
        Finding::new("updater-start", Severity::Warnung, "Update-Start abgelehnt")
            .explain("Ein Update wurde angefordert, aber nicht gestartet. Häufig fehlt der Updater-Sidecar, er antwortet nicht oder es läuft schon ein Update.")
            .todo("Prüfen, ob der Updater-Container läuft und das Docker-Socket eingebunden ist.")
            .evidence(ev_lines(ev)),
    ]
}

pub fn rule_updater_heartbeat(b: &Bundle) -> Vec<Finding> {
    let files = b.state.get("updater").and_then(|u| u.get("files"));
    let files_present = files
        .and_then(Value::as_object)
        .is_some_and(|o| !o.is_empty());
    // kein Sidecar eingerichtet: kein Hinweis
    if !files_present && b.updater_log.is_empty() {
        return Vec::new();
    }
    let ts = files
        .and_then(|f| f.get("updater.json"))
        .and_then(|h| h.get("ts"))
        .and_then(ts_to_ms);
    match (ts, b.generated_ms()) {
        (None, _) => vec![
            Finding::new("updater-heartbeat", Severity::Warnung, "Updater-Sidecar ohne Heartbeat")
                .explain("Ein Updater-Sidecar war eingerichtet, es gibt aber keinen Heartbeat. Er läuft vermutlich nicht.")
                .todo("Updater-Container prüfen und neu starten.")
                .evidence(vec!["state/updater.json: files.updater.json.ts fehlt".into()]),
        ],
        (Some(t), Some(gen_ms)) if gen_ms - t > 120_000 => vec![
            Finding::new("updater-heartbeat", Severity::Warnung, "Updater-Heartbeat ist veraltet")
                .explain(format!(
                    "Der letzte Heartbeat des Updaters ist {} älter als das Paket. Der Sidecar läuft vermutlich nicht mehr.",
                    fmt_duration_secs(((gen_ms - t) / 1000) as u64)
                ))
                .todo("Updater-Container prüfen und neu starten.")
                .evidence(vec![format!(
                    "Heartbeat {}, Paket erstellt {}",
                    fmt_ms_short(t),
                    fmt_ms_short(gen_ms)
                )]),
        ],
        _ => Vec::new(),
    }
}

pub fn rule_updater_check(b: &Bundle) -> Vec<Finding> {
    let ev: Vec<&Event> = b
        .events("updater")
        .iter()
        .filter(|e| e.action == "check" && e.outcome == Outcome::Fail)
        .collect();
    if ev.is_empty() {
        return Vec::new();
    }
    vec![
        Finding::new("updater-check", Severity::Hinweis, "Update-Prüfung schlägt fehl")
            .explain("JustDNS kann nicht prüfen, ob es eine neue Version gibt. Meist fehlt der Internetzugang des Containers oder GitHub ist nicht erreichbar.")
            .todo("Internetzugang des Containers prüfen.")
            .evidence(ev_lines(ev)),
    ]
}

// ---------------------------------------------------------------- Liveness

pub fn rule_liveness(b: &Bundle) -> Vec<Finding> {
    let Some(s) = &b.summary else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut lines = Vec::new();
    let mut panics = 0u64;
    for l in get_arr(s, "liveness.loops") {
        let name = get_str(l, "name").unwrap_or_else(|| "?".into());
        let overdue = get_bool(l, "overdue").unwrap_or(false);
        let p = get_u64(l, "panics").unwrap_or(0);
        if overdue || p > 0 {
            panics += p;
            lines.push(format!(
                "{name}: letzter Takt vor {} s (kritisch ab {} s), überfällig={}, Panics={p}",
                get_u64(l, "secsSinceTick")
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "?".into()),
                get_u64(l, "criticalGapSecs")
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "?".into()),
                if overdue { "ja" } else { "nein" }
            ));
        }
    }
    if !lines.is_empty() {
        out.push(
            Finding::new(
                "liveness-loops",
                if panics > 0 { Severity::Kritisch } else { Severity::Warnung },
                "Hintergrund-Aufgaben hängen oder sind abgestürzt",
            )
            .explain("Interne Schleifen (z. B. Listen-Refresh, Cluster-Sync) haben sich zu lange nicht gemeldet oder sind mit Panic neu gestartet worden.")
            .todo("Systemlog um die betroffene Zeit prüfen; bei Panics an die Entwickler melden.")
            .evidence(lines),
        );
    }
    let failing: Vec<String> = get_arr(s, "liveness.failing")
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    if !failing.is_empty() {
        let mut ev = Vec::new();
        for er in get_arr(s, "liveness.errors") {
            ev.push(format!(
                "{}: {}",
                get_str(er, "component").unwrap_or_default(),
                get_str(er, "error").unwrap_or_default()
            ));
        }
        if ev.is_empty() {
            ev = failing.clone();
        }
        out.push(
            Finding::new(
                "liveness-failing",
                Severity::Warnung,
                format!("Komponenten laufen nicht: {}", failing.join(", ")),
            )
            .explain("Diese Komponenten meldeten sich beim Erstellen des Pakets als nicht funktionsfähig.")
            .todo("Die zugehörigen Funde (z. B. Port-Bindung) zuerst lösen.")
            .evidence(ev),
        );
    }
    out
}

pub fn rule_journal_dropped(b: &Bundle) -> Vec<Finding> {
    let ev: Vec<&Event> = b
        .events("system")
        .iter()
        .filter(|e| e.action == "journal.dropped")
        .collect();
    if ev.is_empty() {
        return Vec::new();
    }
    vec![
        Finding::new("journal-dropped", Severity::Hinweis, "Journal hat Einträge verworfen")
            .explain("Es kamen so viele Ereignisse, dass ein Teil nicht gespeichert wurde. Die Bereiche zeigen daher nicht alles.")
            .todo("Meist Folge eines anderen Fehlers, der sehr oft auftritt.")
            .evidence(ev_lines(ev)),
    ]
}

// ---------------------------------------------------------------- Systemlog

/// Ziffern zu '#', damit gleiche Meldungen zusammenfallen.
fn normalize(msg: &str) -> String {
    let first = msg.lines().next().unwrap_or("");
    let mut out = String::with_capacity(first.len());
    let mut prev_digit = false;
    for c in first.chars() {
        if c.is_ascii_digit() {
            if !prev_digit {
                out.push('#');
            }
            prev_digit = true;
        } else {
            out.push(c);
            prev_digit = false;
        }
    }
    out.chars().take(160).collect()
}

pub fn rule_log_summary(b: &Bundle) -> Vec<Finding> {
    let mut per_target: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    let mut msgs: BTreeMap<(Level, String, String), u64> = BTreeMap::new();
    for l in &b.log {
        let Some(lvl) = l.level else { continue };
        if lvl < Level::Warn {
            continue;
        }
        let e = per_target.entry(l.target.as_str()).or_default();
        if lvl == Level::Error {
            e.0 += 1;
        } else {
            e.1 += 1;
        }
        *msgs
            .entry((lvl, l.target.clone(), normalize(&l.message)))
            .or_default() += 1;
    }
    if per_target.is_empty() {
        return Vec::new();
    }
    let errors: u64 = per_target.values().map(|v| v.0).sum();
    let warns: u64 = per_target.values().map(|v| v.1).sum();
    let mut targets: Vec<_> = per_target.into_iter().collect();
    targets.sort_by_key(|t| std::cmp::Reverse(t.1));
    let mut lines: Vec<String> = targets
        .iter()
        .take(8)
        .map(|(t, (e, w))| format!("{t}: {e} ERROR, {w} WARN"))
        .collect();
    let mut top: Vec<_> = msgs.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.0.cmp(&a.0.0)));
    lines.push("Häufigste Meldungen:".into());
    for ((lvl, t, m), n) in top.into_iter().take(6) {
        lines.push(format!("{n}x {} {t}: {m}", lvl.as_str()));
    }
    vec![
        Finding::new(
            "log-summary",
            if errors > 0 {
                Severity::Warnung
            } else {
                Severity::Hinweis
            },
            format!("Systemlog: {errors} Fehler, {warns} Warnungen"),
        )
        .explain("Zusammenfassung der ERROR- und WARN-Zeilen im Systemlog nach Modul (Target).")
        .todo("Die häufigsten Meldungen im Reiter Systemlog mit Filter ansehen.")
        .evidence(lines),
    ]
}

pub fn rule_geoip(b: &Bundle) -> Vec<Finding> {
    let hits: Vec<&crate::bundle::LogLine> = b
        .log
        .iter()
        .filter(|l| {
            l.level.is_some_and(|lv| lv >= Level::Warn)
                && l.target.starts_with("justdns_geoip")
                && lc(&l.message).contains("unavailable")
        })
        .collect();
    if hits.is_empty() {
        return Vec::new();
    }
    let mut ev: Vec<String> = Vec::new();
    for l in &hits {
        let first = l.message.lines().next().unwrap_or("").to_string();
        if !ev.contains(&first) {
            ev.push(first);
        }
        if ev.len() >= 4 {
            break;
        }
    }
    ev.insert(0, format!("{} Logzeilen", hits.len()));
    vec![
        Finding::new("geoip", Severity::Hinweis, "GeoIP-Datenbank fehlt")
            .explain("GeoIP-Datenbank fehlt, Länderangaben sind leer; nur relevant wenn Länderfilter genutzt werden.")
            .todo("Nur nötig, wenn Länderfilter oder Länderstatistik gebraucht werden: Image mit GeoIP-Daten verwenden bzw. den Pfad prüfen.")
            .evidence(ev),
    ]
}
// ---------------------------------------------------------------- Startberichte

fn startup_fields(r: &Value) -> Vec<(&'static str, String)> {
    let s = |p: &str| get(r, p).map(compact).unwrap_or_else(|| "-".into());
    let mut v = vec![
        ("Version", s("version")),
        (
            "Benutzer",
            format!(
                "uid {} / gid {}",
                s("system.user.uid"),
                s("system.user.gid")
            ),
        ),
        ("Netzwerkmodus", s("system.network.modeGuess")),
        ("IPv4", s("system.network.ipv4")),
        ("IPv6", s("system.network.ipv6")),
        ("LAN-IPv4", s("system.network.detectedLanIpv4")),
        ("Gateway", s("system.network.defaultGateway")),
        ("Hostname", s("system.hostname")),
    ];
    for k in [
        "dns",
        "web",
        "dot",
        "doh",
        "blockpageHttp",
        "blockpageHttps",
    ] {
        v.push((
            match k {
                "dns" => "Listen DNS",
                "web" => "Listen Web",
                "dot" => "Listen DoT",
                "doh" => "Listen DoH",
                "blockpageHttp" => "Listen Block-Seite HTTP",
                _ => "Listen Block-Seite HTTPS",
            },
            s(&format!("startup.listen.{k}")),
        ));
    }
    for k in ["udp", "tcp", "dot", "doh"] {
        v.push((
            match k {
                "udp" => "Listener UDP",
                "tcp" => "Listener TCP",
                "dot" => "Listener DoT",
                _ => "Listener DoH",
            },
            s(&format!("startup.listeners.{k}")),
        ));
    }
    v
}

pub fn rule_startup_diff(b: &Bundle) -> Vec<Finding> {
    if b.startup_reports.len() < 2 {
        return Vec::new();
    }
    let (new_s, new) = &b.startup_reports[0];
    let (old_s, old) = &b.startup_reports[1];
    let a = startup_fields(old);
    let n = startup_fields(new);
    let lines: Vec<String> = a
        .iter()
        .zip(n.iter())
        .filter(|(x, y)| x.1 != y.1)
        .map(|(x, y)| format!("{}: {} -> {}", x.0, x.1, y.1))
        .collect();
    if lines.is_empty() {
        return Vec::new();
    }
    vec![
        Finding::new(
            "startup-diff",
            Severity::Hinweis,
            format!("Unterschiede zwischen den letzten zwei Starts ({old_s} -> {new_s})"),
        )
        .explain("Zwischen den beiden neuesten Startberichten hat sich Folgendes geändert. Änderungen an Netzwerkmodus, Adressen oder Benutzer erklären oft plötzliche Port- oder Cluster-Probleme.")
        .todo("Prüfen, ob die Änderungen gewollt waren (Update, Compose-Datei, Netzwerk).")
        .evidence(lines),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_detection() {
        assert_eq!(
            bind_err("dns udp on 0.0.0.0:53: Address in use (os error 98)"),
            Some(BindErr::InUse)
        );
        assert_eq!(
            bind_err("Permission denied (os error 13)"),
            Some(BindErr::Denied)
        );
        assert_eq!(
            bind_err("Cannot assign requested address"),
            Some(BindErr::NotAvail)
        );
        assert_eq!(bind_err("ok"), None);
    }

    #[test]
    fn addr_detection() {
        assert_eq!(
            find_addr("bind failed (address 0.0.0.0:80)").as_deref(),
            Some("0.0.0.0:80")
        );
        assert_eq!(
            find_addr("dns udp on 0.0.0.0:53: Address in use").as_deref(),
            Some("0.0.0.0:53")
        );
        assert_eq!(
            find_addr("listen [::]:443 failed").as_deref(),
            Some("[::]:443")
        );
        assert_eq!(find_addr("nothing here"), None);
    }

    #[test]
    fn normalize_digits() {
        assert_eq!(
            normalize("peer 10.0.0.5 failed 404"),
            "peer #.#.#.# failed #"
        );
    }
}
