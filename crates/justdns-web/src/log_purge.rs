// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Protokoll loeschen, clusterweit. Die Hauptnode nimmt den Auftrag an, loescht
//! bei sich und schickt denselben Schnitt an jeden Peer; ein Node, der dabei
//! nicht erreichbar war, bekommt ihn beim naechsten Abgleich nachgereicht.

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::{AppState, AuditEntry, Identity, cluster_role, now_ms, record};

type ApiError = (StatusCode, String);

const MS_PER_DAY: i64 = 24 * 60 * 60 * 1000;
/// Obergrenze fuer `keepDays`, damit kein Schnitt in die Vergangenheit kippt.
const MAX_KEEP_DAYS: u32 = 3650;

/// Was die UI schickt: wie viele Tage stehen bleiben. 0 = alles loeschen.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PurgeRequest {
    #[serde(default)]
    keep_days: u32,
}

/// Was ein Peer bekommt: der fertig gerechnete Schnitt. Die Hauptnode rechnet
/// ihn einmal, sonst laeuft jeder Node mit seiner eigenen Uhr auseinander.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct PeerPurge {
    cutoff_ms: i64,
    /// Ganzes Protokoll: auch die Gesamtzahlen gehen auf null.
    whole_log: bool,
}

/// Ergebnis je Node fuer die UI.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NodeResult {
    node_id: String,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PurgeResponse {
    cutoff_ms: i64,
    whole_log: bool,
    nodes: Vec<NodeResult>,
}

/// `POST /api/queries/purge` — nur auf der Hauptnode.
pub(crate) async fn purge(
    State(state): State<AppState>,
    identity: Identity,
    Json(request): Json<PurgeRequest>,
) -> Result<Json<PurgeResponse>, ApiError> {
    if !identity.role.at_least(justdns_auth::Role::Admin) {
        return Err((
            StatusCode::FORBIDDEN,
            "only an administrator may clear the query log".to_owned(),
        ));
    }
    if !cluster_role(&state).is_primary {
        return Err((
            StatusCode::FORBIDDEN,
            "the query log is cleared on the primary node".to_owned(),
        ));
    }
    if request.keep_days > MAX_KEEP_DAYS {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("keepDays must be 0 to {MAX_KEEP_DAYS}"),
        ));
    }
    let whole_log = request.keep_days == 0;
    let cutoff_ms = now_ms() as i64 - i64::from(request.keep_days) * MS_PER_DAY;
    let payload = PeerPurge {
        cutoff_ms,
        whole_log,
    };

    state.store.clear_log(cutoff_ms, whole_log);
    let own = state.ha.node_id();
    let mut nodes = vec![NodeResult {
        node_id: own.clone(),
        ok: true,
        error: None,
    }];

    for peer in state.ha.peers() {
        let Some(node_id) = peer.peer_node_id.clone() else {
            continue;
        };
        let sent = send_to_peer(&state, &peer.url, &payload).await;
        match sent {
            Ok(()) => {
                state.ha.clear_pending_purge(&node_id, cutoff_ms);
                nodes.push(NodeResult {
                    node_id,
                    ok: true,
                    error: None,
                });
            }
            Err(error) => {
                // Nachreichen beim naechsten Abgleich, damit der Cluster gleichzieht.
                state.ha.set_pending_purge(&node_id, cutoff_ms);
                nodes.push(NodeResult {
                    node_id,
                    ok: false,
                    error: Some(error),
                });
            }
        }
    }

    let failed = nodes.iter().filter(|node| !node.ok).count();
    record(
        &state,
        AuditEntry::success(&identity.username, "querylog.purge")
            .target(if whole_log { "all" } else { "older" })
            .detail(format!(
                "keepDays={} cutoffMs={cutoff_ms} nodesPending={failed}",
                request.keep_days
            )),
    );

    Ok(Json(PurgeResponse {
        cutoff_ms,
        whole_log,
        nodes,
    }))
}

/// Einen Schnitt versiegelt an einen Peer schicken. Blockiert.
fn post_purge(state: &AppState, url: &str, payload: &PeerPurge) -> Result<(), String> {
    let body = serde_json::to_value(payload).map_err(|error| error.to_string())?;
    state.ha.post_sealed_json(url, "api/ha/queries/purge", &body)
}

/// Wie [`post_purge`], aber vom Web-Handler aus, ohne den Runtime-Thread zu halten.
async fn send_to_peer(state: &AppState, url: &str, payload: &PeerPurge) -> Result<(), String> {
    let body = serde_json::to_value(payload).map_err(|error| error.to_string())?;
    let url = url.to_owned();
    let for_task = state.clone();
    tokio::task::spawn_blocking(move || {
        for_task
            .ha
            .post_sealed_json(&url, "api/ha/queries/purge", &body)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Peer-Seite: `POST /api/ha/queries/purge`, versiegelt, nur von der Hauptnode.
pub(crate) async fn peer_purge(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let caller = match crate::ha_peer_authorize(&state, &headers, "POST", "/api/ha/queries/purge") {
        Ok(caller) => caller,
        Err(deny) => return deny.into_response(),
    };
    if let Err((code, msg)) = crate::require_caller_is_primary(&state, &caller) {
        return (code, msg).into_response();
    }
    let Some(plaintext) = state.ha.open_from_peer(&body) else {
        return (StatusCode::BAD_REQUEST, "payload did not authenticate").into_response();
    };
    let Ok(request) = serde_json::from_slice::<PeerPurge>(&plaintext) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    state
        .store
        .clear_log(request.cutoff_ms, request.whole_log);
    record(
        &state,
        AuditEntry::success(&caller.node_id, "querylog.purge")
            .target("peer")
            .detail(format!("cutoffMs={}", request.cutoff_ms)),
    );
    StatusCode::NO_CONTENT.into_response()
}

/// Einen offenen Schnitt nachreichen, aus dem Abgleichstakt heraus. Gelingt es,
/// ist der Node wieder gleichauf; sonst bleibt der Schnitt fuer den naechsten Takt.
pub(crate) fn catch_up_peer(state: &AppState, node_id: &str, peer_url: &str) {
    let Some(cutoff_ms) = state.ha.pending_purge(node_id) else {
        return;
    };
    let payload = PeerPurge {
        cutoff_ms,
        // Nachgereicht wird immer als Schnitt: die Gesamtzahlen des Nodes hat
        // der laufende Betrieb seither ohnehin weitergezaehlt.
        whole_log: false,
    };
    match post_purge(state, peer_url, &payload) {
        Ok(()) => {
            state.ha.clear_pending_purge(node_id, cutoff_ms);
            tracing::debug!(peer = %node_id, cutoff_ms, "query-log purge caught up");
        }
        Err(error) => {
            tracing::debug!(peer = %node_id, %error, "query-log purge still pending");
        }
    }
}
