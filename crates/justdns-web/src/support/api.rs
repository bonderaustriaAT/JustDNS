// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `/api/support/*`: bundle download, current problems, journal.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use justdns_journal::{self as journal, Area};
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, Ordering};

use super::bundle::{self, ALLOWED_HOURS, Options};
use crate::{AppState, AuditEntry, Identity, record};

#[derive(Deserialize)]
pub(crate) struct BundleQuery {
    hours: Option<u64>,
    anonymize: Option<bool>,
}

/// `GET /api/support/bundle?hours=1|6|12|24&anonymize=true`: ZIP download,
/// in a cluster with every node.
pub(crate) async fn download(
    State(state): State<AppState>,
    identity: Identity,
    Query(query): Query<BundleQuery>,
) -> Response {
    let hours = query.hours.unwrap_or(1);
    if !ALLOWED_HOURS.contains(&hours) {
        return (StatusCode::BAD_REQUEST, "hours must be 1, 6, 12 or 24").into_response();
    }
    let options = Options {
        hours,
        anonymize: query.anonymize.unwrap_or(true),
    };
    // One build at a time (memory).
    static BUILDING: AtomicBool = AtomicBool::new(false);
    if BUILDING.swap(true, Ordering::AcqRel) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "a support bundle is being created, try again in a moment",
        )
            .into_response();
    }
    struct Release;
    impl Drop for Release {
        fn drop(&mut self) {
            BUILDING.store(false, Ordering::Release);
        }
    }
    let release = Release;
    let started = std::time::Instant::now();
    let for_task = state.clone();
    let built = tokio::task::spawn_blocking(move || {
        let _release = release;
        bundle::build(&for_task, options)
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    match built {
        Ok(bundle) => {
            journal::ok(Area::System, "support-bundle")
                .detail(format!(
                    "{hours} h, {} bytes, anonymized {}",
                    bundle.bytes.len(),
                    options.anonymize
                ))
                .took(started)
                .record();
            record(
                &state,
                AuditEntry::success(&identity.username, "support.bundle")
                    .detail(format!("{hours} h")),
            );
            (
                [
                    (header::CONTENT_TYPE, "application/zip".to_owned()),
                    (
                        header::CONTENT_DISPOSITION,
                        format!("attachment; filename=\"{}\"", bundle.file_name),
                    ),
                    (header::CACHE_CONTROL, "no-store".to_owned()),
                ],
                bundle.bytes,
            )
                .into_response()
        }
        Err(error) => {
            journal::fail(Area::System, "support-bundle")
                .detail(error.clone())
                .record();
            record(
                &state,
                AuditEntry::failure(&identity.username, "support.bundle").detail(error.clone()),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, error).into_response()
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct PeerQuery {
    hours: Option<u64>,
}

/// Peer side: `GET /api/ha/peer-support?hours=`, sealed.
pub(crate) async fn peer_support(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Query(query): Query<PeerQuery>,
) -> Response {
    if let Err(deny) = crate::ha_peer_authorize(&state, &headers, "GET", "/api/ha/peer-support") {
        return deny.into_response();
    }
    let hours = query.hours.unwrap_or(1);
    if !ALLOWED_HOURS.contains(&hours) {
        return (StatusCode::BAD_REQUEST, "hours must be 1, 6, 12 or 24").into_response();
    }
    // One part at a time (memory); an abandoned build still blocks.
    static BUILDING: AtomicBool = AtomicBool::new(false);
    if BUILDING.swap(true, Ordering::AcqRel) {
        return (StatusCode::TOO_MANY_REQUESTS, "support part is being built").into_response();
    }
    struct Release;
    impl Drop for Release {
        fn drop(&mut self) {
            BUILDING.store(false, Ordering::Release);
        }
    }
    let release = Release;
    let for_task = state.clone();
    match tokio::task::spawn_blocking(move || {
        let _release = release;
        bundle::peer_part(&for_task, hours)
    })
    .await
    {
        Ok(part) => crate::ha_sealed(&state, &part),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
    }
}

/// `GET /api/support/status`: problems and per-area counts of the last 24 h.
pub(crate) async fn status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let since = journal::now_ms().saturating_sub(24 * 3600 * 1000);
    let mut value = bundle::summary_without_system(&state, since);
    if let Some(map) = value.as_object_mut() {
        map.insert("fileLog".into(), super::log_dir().is_some().into());
    }
    super::redact::Redactor::secrets_only().json(&mut value);
    Json(value)
}

#[derive(Deserialize)]
pub(crate) struct JournalQuery {
    area: Option<String>,
    hours: Option<u64>,
    limit: Option<usize>,
}

/// `GET /api/support/journal?area=&hours=&limit=`: newest first.
pub(crate) async fn journal_events(Query(query): Query<JournalQuery>) -> Response {
    let area = match query.area.as_deref().filter(|a| !a.is_empty()) {
        Some(raw) => match Area::parse(raw) {
            Some(area) => Some(area),
            None => return (StatusCode::BAD_REQUEST, "unknown area").into_response(),
        },
        None => None,
    };
    let hours = query.hours.unwrap_or(24).clamp(1, 24);
    let since = journal::now_ms().saturating_sub(hours * 3600 * 1000);
    let limit = query.limit.unwrap_or(500).clamp(1, 5000);
    let mut events =
        serde_json::to_value(journal::global().snapshot(area, since, limit)).unwrap_or_default();
    super::redact::Redactor::secrets_only().json(&mut events);
    Json(events).into_response()
}

#[derive(Deserialize)]
pub(crate) struct AckBody {
    area: String,
    action: String,
    key: Option<String>,
}

/// `POST /api/support/problems/ack`: Admin quittiert ein Problem (node-lokal).
pub(crate) async fn acknowledge(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<AckBody>,
) -> Response {
    let Some(area) = Area::parse(&body.area) else {
        return (StatusCode::BAD_REQUEST, "unknown area").into_response();
    };
    let want_key = body.key.as_deref().filter(|k| !k.is_empty());
    // Status liefert redigierte Werte: gegen die redigierte Form vergleichen.
    let redactor = super::redact::Redactor::secrets_only();
    let found = journal::global().problems(0).into_iter().find(|e| {
        e.area == area
            && redactor.text(&e.action) == body.action
            && e.key.as_deref().map(|k| redactor.text(k)).as_deref() == want_key
    });
    let Some(problem) = found else {
        return (StatusCode::NOT_FOUND, "problem not open").into_response();
    };
    let key = problem.key.as_deref();
    if !journal::global().acknowledge(area, &problem.action, key, &identity.username) {
        return (StatusCode::NOT_FOUND, "problem not open").into_response();
    }
    let target = match want_key {
        Some(key) => format!("{}/{}/{key}", area.as_str(), body.action),
        None => format!("{}/{}", area.as_str(), body.action),
    };
    record(
        &state,
        AuditEntry::success(&identity.username, "support.ack").target(target),
    );
    StatusCode::NO_CONTENT.into_response()
}
