// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `GET /api/integration`: one call with what a home automation poller needs.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use justdns_auth::Role;
use serde::Serialize;

use super::{AppState, Identity, clock, cluster_role, lock_cluster, now_ms};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Summary {
    version: String,
    node_id: String,
    node_name: String,
    is_primary: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    primary_url: Option<String>,
    /// Blocking paused until (ms), absent while protection is active.
    #[serde(skip_serializing_if = "Option::is_none")]
    paused_until_ms: Option<u64>,
    day: Day,
    /// Current problems from the support journal.
    problems: usize,
    /// Admin only.
    #[serde(skip_serializing_if = "Option::is_none")]
    update: Option<Update>,
    /// Admin only, empty without a cluster.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    nodes: Vec<Node>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Day {
    total: u64,
    blocked: u64,
    cached: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    median_ms: Option<f64>,
    active_clients: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_blocked: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Update {
    current: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    latest: Option<String>,
    available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_url: Option<String>,
    /// Cluster update running (started on the main node).
    cluster_running: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    #[serde(skip_serializing_if = "Option::is_none")]
    node_id: Option<String>,
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_sync_ms: Option<u64>,
    /// Synced at least once and not failing longer than the outage limit.
    in_sync: bool,
}

/// `GET /api/integration` (viewer).
pub(crate) async fn summary(
    State(state): State<AppState>,
    identity: Identity,
) -> Result<Json<Summary>, StatusCode> {
    let day = clock::cluster_day(&state).await?;
    let now = now_ms();
    let role = cluster_role(&state);
    let admin = identity.role.at_least(Role::Admin);
    let update = admin.then(|| {
        let check = state.update.snapshot();
        Update {
            current: check.current,
            latest: check.latest,
            available: check.update_available,
            release_url: check.release_url,
            cluster_running: lock_cluster(&state).is_active(),
        }
    });
    let ha = state.ha.status();
    let nodes = if admin && ha.enabled {
        // Same grace as the sync outage alert: one failed cycle is no outage.
        let limit = u64::from(state.config.get().notifications.sync_outage_minutes.max(1)) * 60_000;
        let diag = state.ha.diag();
        ha.peers
            .into_iter()
            .map(|peer| Node {
                in_sync: peer.last_sync_ms.is_some()
                    && peer
                        .peer_node_id
                        .as_deref()
                        .and_then(|id| diag.failing_since(id))
                        .is_none_or(|since| now.saturating_sub(since) < limit),
                node_id: peer.peer_node_id,
                url: peer.url,
                version: peer.peer_version,
                last_sync_ms: peer.last_sync_ms,
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(Json(Summary {
        version: state.status.version().to_owned(),
        node_id: ha.node_id,
        node_name: state.config.get().instance_name,
        is_primary: role.is_primary,
        primary_url: role.primary_url,
        paused_until_ms: state.config.blocking_pause_until_ms(),
        day: Day {
            total: day.total,
            blocked: day.blocked,
            cached: day.cached,
            median_ms: day.median_ms,
            active_clients: day.active_clients,
            top_blocked: day.top_blocked,
        },
        problems: justdns_journal::global()
            .problems(now.saturating_sub(DAY_MS))
            .len(),
        update,
        nodes,
    }))
}
