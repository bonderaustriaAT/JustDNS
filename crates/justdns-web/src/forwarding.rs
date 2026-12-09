// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! REST endpoints of the Conditional Forwarding module.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use axum_extra::extract::cookie::CookieJar;
use justdns_audit::AuditEntry;
use justdns_config::{ForwardKind, ForwardProtocol, ForwardRule, ForwardTarget};
use justdns_dns::forward::{self, MAX_RULES};
use serde::{Deserialize, Serialize};

use super::{AppState, Identity, cookie_token, record};

/// Test runs allowed per session and window.
const TESTS_PER_WINDOW: usize = 10;
const TEST_WINDOW: Duration = Duration::from_secs(60);
/// Sessions tracked by the test limiter (bounded memory).
const MAX_TRACKED_SESSIONS: usize = 1024;

/// Per-session budget for the test endpoint.
#[derive(Clone, Default)]
pub(crate) struct TestLimiter {
    hits: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
}

impl TestLimiter {
    /// Whether `session` may run one more test now; records the run.
    fn allow(&self, session: &str) -> bool {
        let now = Instant::now();
        let mut hits = self
            .hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if hits.len() >= MAX_TRACKED_SESSIONS && !hits.contains_key(session) {
            hits.retain(|_, runs| {
                runs.back()
                    .is_some_and(|t| now.duration_since(*t) < TEST_WINDOW)
            });
            if hits.len() >= MAX_TRACKED_SESSIONS {
                return false;
            }
        }
        let runs = hits.entry(session.to_owned()).or_default();
        while runs
            .front()
            .is_some_and(|t| now.duration_since(*t) >= TEST_WINDOW)
        {
            runs.pop_front();
        }
        if runs.len() >= TESTS_PER_WINDOW {
            return false;
        }
        runs.push_back(now);
        true
    }
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": message.into() }))).into_response()
}

fn unprocessable(message: impl Into<String>) -> Response {
    error(StatusCode::UNPROCESSABLE_ENTITY, message)
}

#[derive(Serialize)]
pub(crate) struct ForwardingView {
    enabled: bool,
    rules: Vec<ForwardRule>,
}

/// `GET /api/forwarding`
pub(crate) async fn get_forwarding(State(state): State<AppState>) -> Json<ForwardingView> {
    let settings = state.config.get();
    Json(ForwardingView {
        enabled: settings.modules.conditional_forwarding.enabled,
        rules: settings.forwarding.rules,
    })
}

/// Parse and fully validate a rule body, including that its devices and
/// groups exist.
fn validated(state: &AppState, body: serde_json::Value) -> Result<ForwardRule, String> {
    let rule: ForwardRule =
        serde_json::from_value(body).map_err(|e| format!("invalid rule: {e}"))?;
    let rule = forward::normalize_rule(&rule)?;
    if !rule.devices.is_empty() {
        let known = state.clients.view();
        if let Some(missing) = rule
            .devices
            .iter()
            .find(|id| !known.iter().any(|device| &device.target == *id))
        {
            return Err(format!("unknown device: {missing}"));
        }
    }
    if !rule.groups.is_empty() {
        let known = state.clients.groups();
        if let Some(missing) = rule
            .groups
            .iter()
            .find(|id| !known.iter().any(|group| &group.id == *id))
        {
            return Err(format!("unknown group: {missing}"));
        }
    }
    Ok(rule)
}

fn new_rule_id(existing: &[ForwardRule]) -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let rng = SystemRandom::new();
    loop {
        let mut bytes = [0u8; 6];
        if rng.fill(&mut bytes).is_err() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            bytes.copy_from_slice(&nanos.to_le_bytes()[..6]);
        }
        let id = format!(
            "fwd-{}",
            bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
        );
        if !existing.iter().any(|rule| rule.id == id) {
            return id;
        }
    }
}

fn label(rule: &ForwardRule) -> String {
    if !rule.name.is_empty() {
        rule.name.clone()
    } else if rule.kind == ForwardKind::Network {
        rule.network.clone()
    } else {
        rule.zone.clone()
    }
}

fn saved_or_500(result: Result<(), justdns_config::ConfigError>) -> Option<Response> {
    result
        .err()
        .map(|e| error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

/// `POST /api/forwarding/rules`
pub(crate) async fn create_rule(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let mut rule = match validated(&state, body) {
        Ok(rule) => rule,
        Err(message) => return unprocessable(message),
    };
    let mut full = false;
    let result = state.config.update(|settings| {
        let rules = &mut settings.forwarding.rules;
        if rules.len() >= MAX_RULES {
            full = true;
            return;
        }
        rule.id = new_rule_id(rules);
        rules.push(rule.clone());
    });
    if let Some(response) = saved_or_500(result) {
        return response;
    }
    if full {
        return unprocessable(format!("at most {MAX_RULES} rules"));
    }
    record(
        &state,
        AuditEntry::success(&identity.username, "forwarding.create")
            .target(&rule.id)
            .detail(label(&rule)),
    );
    (StatusCode::CREATED, Json(rule)).into_response()
}

/// `PUT /api/forwarding/rules/{id}`
pub(crate) async fn update_rule(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let mut rule = match validated(&state, body) {
        Ok(rule) => rule,
        Err(message) => return unprocessable(message),
    };
    rule.id = id.clone();
    let mut found = false;
    let result = state.config.update(|settings| {
        if let Some(slot) = settings.forwarding.rules.iter_mut().find(|r| r.id == id) {
            *slot = rule.clone();
            found = true;
        }
    });
    if let Some(response) = saved_or_500(result) {
        return response;
    }
    if !found {
        return error(StatusCode::NOT_FOUND, "no such rule");
    }
    record(
        &state,
        AuditEntry::success(&identity.username, "forwarding.update")
            .target(&rule.id)
            .detail(label(&rule)),
    );
    Json(rule).into_response()
}

/// `DELETE /api/forwarding/rules/{id}`
pub(crate) async fn delete_rule(
    State(state): State<AppState>,
    identity: Identity,
    Path(id): Path<String>,
) -> Response {
    let mut removed = None;
    let result = state.config.update(|settings| {
        let rules = &mut settings.forwarding.rules;
        if let Some(index) = rules.iter().position(|r| r.id == id) {
            removed = Some(rules.remove(index));
        }
    });
    if let Some(response) = saved_or_500(result) {
        return response;
    }
    let Some(rule) = removed else {
        return error(StatusCode::NOT_FOUND, "no such rule");
    };
    record(
        &state,
        AuditEntry::success(&identity.username, "forwarding.delete")
            .target(&rule.id)
            .detail(label(&rule)),
    );
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Serialize)]
pub(crate) struct Text {
    de: &'static str,
    en: &'static str,
}

#[derive(Serialize)]
pub(crate) struct Template {
    key: &'static str,
    label: Text,
    description: Text,
    rules: Vec<serde_json::Value>,
}

fn plain(address: &str) -> ForwardTarget {
    ForwardTarget {
        protocol: ForwardProtocol::Plain,
        address: address.to_owned(),
        server_name: None,
        path: None,
    }
}

/// A template rule: a [`ForwardRule`] without `id`.
fn template_rule(
    name: &str,
    kind: ForwardKind,
    zone_or_net: &str,
    target: &str,
) -> serde_json::Value {
    let mut rule = ForwardRule {
        name: name.to_owned(),
        kind,
        targets: vec![plain(target)],
        ..ForwardRule::default()
    };
    match kind {
        ForwardKind::Domain => {
            rule.zone = zone_or_net.to_owned();
            rule.names_in_log = false;
        }
        ForwardKind::Network => rule.network = zone_or_net.to_owned(),
    }
    let mut value = serde_json::to_value(rule).unwrap_or_default();
    if let Some(map) = value.as_object_mut() {
        map.remove("id");
    }
    value
}

fn templates() -> Vec<Template> {
    use ForwardKind::{Domain, Network};
    vec![
        Template {
            key: "fritzbox",
            label: Text {
                de: "FRITZ!Box",
                en: "FRITZ!Box",
            },
            description: Text {
                de: "Namen unter fritz.box und Rückwärtsauflösung des Heimnetzes 192.168.178.0/24 an die FRITZ!Box.",
                en: "Names under fritz.box and reverse lookups for the home network 192.168.178.0/24 go to the FRITZ!Box.",
            },
            rules: vec![
                template_rule("FRITZ!Box", Domain, "fritz.box", "192.168.178.1"),
                template_rule(
                    "FRITZ!Box Netz",
                    Network,
                    "192.168.178.0/24",
                    "192.168.178.1",
                ),
            ],
        },
        Template {
            key: "opnsense",
            label: Text {
                de: "OPNsense / pfSense",
                en: "OPNsense / pfSense",
            },
            description: Text {
                de: "Lokale Namen unter home.arpa an die Firewall.",
                en: "Local names under home.arpa go to the firewall.",
            },
            rules: vec![template_rule(
                "OPNsense",
                Domain,
                "home.arpa",
                "192.168.1.1",
            )],
        },
        Template {
            key: "unifi",
            label: Text {
                de: "UniFi Gateway",
                en: "UniFi gateway",
            },
            description: Text {
                de: "Namen unter localdomain an das UniFi Gateway.",
                en: "Names under localdomain go to the UniFi gateway.",
            },
            rules: vec![template_rule("UniFi", Domain, "localdomain", "192.168.1.1")],
        },
        Template {
            key: "tailscale",
            label: Text {
                de: "Tailscale MagicDNS",
                en: "Tailscale MagicDNS",
            },
            description: Text {
                de: "Namen unter ts.net an MagicDNS (100.100.100.100). Filter bleiben aktiv.",
                en: "Names under ts.net go to MagicDNS (100.100.100.100). Filtering stays on.",
            },
            rules: vec![template_rule(
                "Tailscale",
                Domain,
                "ts.net",
                "100.100.100.100",
            )],
        },
        Template {
            key: "activedirectory",
            label: Text {
                de: "Active Directory",
                en: "Active Directory",
            },
            description: Text {
                de: "AD-Domäne und _msdcs an den Domänencontroller. Domäne und IP anpassen.",
                en: "AD domain and _msdcs go to the domain controller. Adjust domain and IP.",
            },
            rules: vec![
                template_rule("Active Directory", Domain, "corp.example.com", "10.0.0.10"),
                template_rule("AD _msdcs", Domain, "_msdcs.corp.example.com", "10.0.0.10"),
            ],
        },
        Template {
            key: "router",
            label: Text {
                de: "Router (allgemein)",
                en: "Router (generic)",
            },
            description: Text {
                de: "Namen unter lan an den Router.",
                en: "Names under lan go to the router.",
            },
            rules: vec![template_rule("Router", Domain, "lan", "192.168.1.1")],
        },
    ]
}

/// `GET /api/forwarding/templates`
pub(crate) async fn get_templates() -> Json<Vec<Template>> {
    Json(templates())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TestBody {
    rule: serde_json::Value,
    name: String,
    #[serde(default)]
    record_type: Option<String>,
}

/// `POST /api/forwarding/test`
pub(crate) async fn test_rule(
    State(state): State<AppState>,
    identity: super::Identity,
    jar: CookieJar,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let session = cookie_token(&jar).unwrap_or_default();
    if !state.forward_tests.allow(&session) {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many tests, try again in a minute",
        );
    }
    let body: TestBody = match serde_json::from_value(body) {
        Ok(body) => body,
        Err(e) => return unprocessable(format!("invalid test: {e}")),
    };
    let rule: ForwardRule = match serde_json::from_value(body.rule) {
        Ok(rule) => rule,
        Err(e) => return unprocessable(format!("invalid rule: {e}")),
    };
    // Below editor, only saved rules can be tested, and with their stored
    // targets: otherwise a read-only account could make this node send requests
    // to any address and port it names.
    let rule = if identity.role.at_least(justdns_auth::Role::Editor) {
        rule
    } else {
        match state
            .config
            .get()
            .forwarding
            .rules
            .into_iter()
            .find(|saved| !rule.id.is_empty() && saved.id == rule.id)
        {
            Some(saved) => saved,
            None => {
                return error(
                    StatusCode::FORBIDDEN,
                    "only saved rules can be tested without editor rights",
                );
            }
        }
    };
    let record_type = match forward::parse_test_type(body.record_type.as_deref()) {
        Ok(record_type) => record_type,
        Err(e) => return unprocessable(e),
    };
    let mut rule = rule;
    bootstrap_targets(&state.upstreams, &mut rule.targets).await;
    // SSRF guard: non-admins must not reach private/loopback targets.
    if !identity.role.at_least(justdns_auth::Role::Admin) {
        for target in &rule.targets {
            if let Ok(spec) = forward::parse_target_spec(target) {
                if justdns_lists::is_ssrf_target(spec.upstream.address) {
                    return error(
                        StatusCode::FORBIDDEN,
                        "target address is not allowed for non-admin users",
                    );
                }
            }
        }
    }
    let live = state.forwarder.table();
    match forward::test_rule(
        &rule,
        &body.name,
        record_type,
        &live,
        &forward::network_target,
    )
    .await
    {
        Ok(report) => Json(report).into_response(),
        Err(e) => unprocessable(e),
    }
}

/// DoT/DoH-Ziel ohne IP (leer oder nur `:port`): IP aus dem Servernamen
/// ueber den Live-Resolver einsetzen. Ohne Treffer bleibt das Ziel, die
/// Pruefung meldet dann den Fehler.
async fn bootstrap_targets(
    resolver: &justdns_dns::router::SharedRouter,
    targets: &mut [ForwardTarget],
) {
    for target in targets {
        if target.protocol == ForwardProtocol::Plain {
            continue;
        }
        let address = target.address.trim();
        let port = match address.strip_prefix(':') {
            Some(port) => match port.parse::<u16>() {
                Ok(port) => Some(port),
                Err(_) => continue,
            },
            None if address.is_empty() => None,
            None => continue,
        };
        let Some(host) = target.server_name.as_deref().map(str::trim) else {
            continue;
        };
        // Servername ist selbst eine IP: direkt nutzen.
        let ip = match host.parse::<std::net::IpAddr>() {
            Ok(ip) => ip,
            Err(_) => {
                let mut ips = justdns_dns::router::lookup_ips(resolver, host, false).await;
                if ips.is_empty() {
                    ips = justdns_dns::router::lookup_ips(resolver, host, true).await;
                }
                let Some(ip) = ips.into_iter().next() else {
                    continue;
                };
                ip
            }
        };
        target.address = match port {
            Some(port) => std::net::SocketAddr::new(ip, port).to_string(),
            None => ip.to_string(),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_allows_ten_per_session() {
        let limiter = TestLimiter::default();
        for _ in 0..TESTS_PER_WINDOW {
            assert!(limiter.allow("a"));
        }
        assert!(!limiter.allow("a"));
        assert!(limiter.allow("b"), "other sessions keep their own budget");
    }

    #[test]
    fn every_template_rule_validates() {
        let all = templates();
        let keys: Vec<_> = all.iter().map(|t| t.key).collect();
        assert_eq!(
            keys,
            [
                "fritzbox",
                "opnsense",
                "unifi",
                "tailscale",
                "activedirectory",
                "router"
            ]
        );
        for template in all {
            for value in template.rules {
                assert!(value.get("id").is_none());
                let rule: ForwardRule = serde_json::from_value(value).unwrap();
                forward::normalize_rule(&rule).unwrap();
                assert!(rule.filter);
                assert!(!rule.dnssec);
            }
        }
    }
}
