// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Neustart: einzelner Knoten und, von der Hauptnode aus, ausgewählte Knoten
//! im Cluster. Der Dienst beendet sich sauber, der Supervisor (Docker-Restart-
//! Policy, systemd) startet ihn wieder — deshalb meldet die API die Laufzeit
//! mit, damit die Oberfläche bei „direkt am Host" warnen kann.

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::{AppState, AuditEntry, Identity, cluster_role, now_ms, record};

/// Zeit zwischen Antwort und Beenden, damit die Antwort den Browser erreicht.
const GOODBYE_MS: u64 = 400;
/// So lange wartet die Hauptnode nacheinander auf die Rückkehr eines Knotens.
const RETURN_TIMEOUT_MS: u64 = 180_000;
/// Abstand zwischen zwei Erreichbarkeitsprüfungen.
const POLL_MS: u64 = 2_000;
/// Ein Neustart-Auftrag der Hauptnode gilt nur kurz.
const PEER_REQUEST_MAX_AGE_MS: u64 = 60_000;

/// Einstellungen, die erst nach einem Neustart greifen. Jeder Eintrag vergleicht
/// den gespeicherten Wert mit dem, der beim Start in Kraft trat; stimmen sie
/// nicht überein, steht der Neustart aus. Der Schlüssel ist der Name, unter dem
/// die Oberfläche ihren Text führt.
pub(crate) fn pending(state: &AppState) -> Vec<&'static str> {
    let mut keys = Vec::new();
    if state.config.get().listen_ipv6 != state.status.listen_ipv6() {
        keys.push("listenIpv6");
    }
    keys
}

/// Laufzeit des Knotens: `docker`, `podman`, `lxc` oder `host`.
fn runtime() -> &'static str {
    crate::node_health::runtime_kind()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RestartInfo {
    /// Einstellungen, die auf den Neustart warten.
    pending: Vec<&'static str>,
    /// Laufzeit, damit die Oberfläche ohne Supervisor warnen kann.
    runtime: &'static str,
    /// Wer den Prozess wieder startet: `systemd`, Container-Daemon oder `none`.
    supervisor: &'static str,
    /// Läuft gerade ein Neustart mehrerer Knoten.
    #[serde(skip_serializing_if = "Option::is_none")]
    job: Option<Job>,
}

/// Stand eines laufenden Neustarts über mehrere Knoten.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Job {
    running: bool,
    nodes: Vec<JobNode>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct JobNode {
    node_id: String,
    label: String,
    is_self: bool,
    phase: Phase,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    /// Wartet auf seine Runde.
    Pending,
    /// Neustart ausgelöst, Knoten meldet sich noch nicht.
    Restarting,
    /// Wieder erreichbar.
    Done,
    /// Nicht erreicht oder nicht zurückgekommen.
    Failed,
}

fn job_slot() -> &'static Mutex<Option<Job>> {
    static JOB: OnceLock<Mutex<Option<Job>>> = OnceLock::new();
    JOB.get_or_init(|| Mutex::new(None))
}

fn read_job() -> Option<Job> {
    job_slot().lock().ok().and_then(|slot| slot.clone())
}

fn write_job(job: Option<Job>) {
    if let Ok(mut slot) = job_slot().lock() {
        *slot = job;
    }
}

fn set_phase(node_id: &str, phase: Phase, error: Option<String>) {
    if let Ok(mut slot) = job_slot().lock()
        && let Some(job) = slot.as_mut()
        && let Some(node) = job.nodes.iter_mut().find(|n| n.node_id == node_id)
    {
        node.phase = phase;
        node.error = error;
    }
}

/// Was die Oberfläche braucht: offene Einstellungen, Laufzeit, laufender Auftrag.
pub(crate) async fn info(State(state): State<AppState>) -> Json<RestartInfo> {
    Json(RestartInfo {
        pending: pending(&state),
        runtime: runtime(),
        supervisor: crate::node_health::supervisor_kind(),
        job: read_job(),
    })
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RestartRequest {
    /// Knoten-Kennungen. Leer bedeutet: nur dieser Knoten.
    #[serde(default)]
    nodes: Vec<String>,
    /// Nacheinander statt alle gleichzeitig. Standard: nacheinander.
    #[serde(default = "yes")]
    sequential: bool,
}

fn yes() -> bool {
    true
}

/// Startet den Knoten neu, oder — auf der Hauptnode — die gewählten Knoten.
/// Antwortet sofort; der eigene Neustart folgt kurz danach, damit die Antwort
/// noch rausgeht. Ein Folger darf sich selbst neu starten, aber keinen anderen.
pub(crate) async fn start(
    State(state): State<AppState>,
    identity: Identity,
    body: Option<Json<RestartRequest>>,
) -> Response {
    let request = body.map(|Json(body)| body).unwrap_or_default();
    let own = state.ha.node_id();
    let others: Vec<String> = request
        .nodes
        .iter()
        .filter(|id| **id != own)
        .cloned()
        .collect();
    let include_self = request.nodes.is_empty() || request.nodes.contains(&own);

    if others.is_empty() {
        if !include_self {
            return (StatusCode::BAD_REQUEST, "no node selected").into_response();
        }
        restart_self(&state, &identity.username);
        return StatusCode::ACCEPTED.into_response();
    }

    if !cluster_role(&state).is_primary {
        return (
            StatusCode::FORBIDDEN,
            "only the primary node can restart other nodes",
        )
            .into_response();
    }
    if read_job().is_some_and(|job| job.running) {
        return (StatusCode::CONFLICT, "a restart is already running").into_response();
    }

    // Reihenfolge: erst die Folger, die Hauptnode zuletzt — sie führt den Lauf,
    // und die anderen gleichen während ihres Neustarts weiter mit ihr ab.
    let peers = state.ha.peers();
    let mut work: Vec<(String, String)> = Vec::new();
    for id in &others {
        let Some(peer) = peers
            .iter()
            .find(|peer| peer.peer_node_id.as_deref() == Some(id.as_str()))
        else {
            return (StatusCode::BAD_REQUEST, format!("unknown node {id}")).into_response();
        };
        work.push((id.clone(), peer.url.clone()));
    }

    let mut nodes: Vec<JobNode> = work
        .iter()
        .map(|(id, url)| JobNode {
            node_id: id.clone(),
            label: url.clone(),
            is_self: false,
            phase: Phase::Pending,
            error: None,
        })
        .collect();
    if include_self {
        nodes.push(JobNode {
            node_id: own.clone(),
            label: state.ha.self_url().unwrap_or_else(|| own.clone()),
            is_self: true,
            phase: Phase::Pending,
            error: None,
        });
    }
    write_job(Some(Job {
        running: true,
        nodes,
    }));

    record(
        &state,
        AuditEntry::success(&identity.username, "node.restart.cluster")
            .detail(format!("nodes={}", request.nodes.join(","))),
    );

    let ha = state.ha.clone();
    let state_for_self = state.clone();
    let user = identity.username.clone();
    let sequential = request.sequential;
    std::thread::spawn(move || {
        for (node_id, url) in work {
            set_phase(&node_id, Phase::Restarting, None);
            let body = serde_json::json!({ "tsMs": now_ms() });
            if let Err(error) = ha.post_sealed_json(&url, "api/ha/restart", &body) {
                set_phase(&node_id, Phase::Failed, Some(error));
                continue;
            }
            if !sequential {
                continue;
            }
            // Warten, bis sich der Knoten wieder meldet — erst dann der nächste,
            // damit immer mindestens ein Knoten antwortet.
            let deadline = now_ms() + RETURN_TIMEOUT_MS;
            let mut back = false;
            std::thread::sleep(Duration::from_millis(POLL_MS));
            while now_ms() < deadline {
                if ha.peer_hello(&url).is_some() {
                    back = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(POLL_MS));
            }
            set_phase(
                &node_id,
                if back { Phase::Done } else { Phase::Failed },
                (!back).then(|| "did not come back in time".to_owned()),
            );
        }
        if let Ok(mut slot) = job_slot().lock()
            && let Some(job) = slot.as_mut()
        {
            job.running = false;
        }
        if include_self {
            set_phase(&own, Phase::Restarting, None);
            restart_self(&state_for_self, &user);
        }
    });

    StatusCode::ACCEPTED.into_response()
}

/// Peer-Seite: `POST /api/ha/restart`, versiegelt, nur von der Hauptnode.
pub(crate) async fn peer_restart(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let caller = match crate::ha_peer_authorize(&state, &headers, "POST", "/api/ha/restart") {
        Ok(caller) => caller,
        Err(deny) => return deny.into_response(),
    };
    if let Err((code, msg)) = crate::require_caller_is_primary(&state, &caller) {
        return (code, msg).into_response();
    }
    let Some(plaintext) = state.ha.open_from_peer(&body) else {
        return (StatusCode::BAD_REQUEST, "payload did not authenticate").into_response();
    };
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PeerRequest {
        ts_ms: u64,
    }
    let Ok(request) = serde_json::from_slice::<PeerRequest>(&plaintext) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if now_ms().abs_diff(request.ts_ms) > PEER_REQUEST_MAX_AGE_MS {
        return (StatusCode::BAD_REQUEST, "stale restart request").into_response();
    }
    restart_self(&state, &format!("peer:{}", caller.node_id));
    StatusCode::ACCEPTED.into_response()
}

/// Beendet diesen Knoten gleich, nachdem die Antwort raus ist.
fn restart_self(state: &AppState, actor: &str) {
    record(
        state,
        AuditEntry::success(actor, "node.restart").target(state.ha.node_id()),
    );
    info!(%actor, "restart requested");
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_millis(GOODBYE_MS)).await;
        crate::support::request_restart();
    });
}
