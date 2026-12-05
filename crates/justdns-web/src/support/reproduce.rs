// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! "Reproduce an error": debug log level for a few minutes, then back.
//! Runs server side; a restart resets the level anyway (not persisted).

use std::sync::Mutex;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use justdns_journal::{self as journal, Area};
use serde::{Deserialize, Serialize};

use crate::{AppState, AuditEntry, Identity, record};

pub const MIN_MINUTES: u64 = 1;
pub const MAX_MINUTES: u64 = 30;
const LEVEL: &str = "debug";

#[derive(Clone)]
struct Session {
    id: u64,
    started_ms: u64,
    until_ms: u64,
    previous: String,
    by: String,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
/// Expiry task of the current session.
static TIMER: Mutex<Option<tokio::task::AbortHandle>> = Mutex::new(None);

fn session() -> std::sync::MutexGuard<'static, Option<Session>> {
    SESSION.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    started_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    until_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    remaining_s: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    started_by: Option<String>,
    level: String,
}

fn view(state: &AppState) -> View {
    let now = journal::now_ms();
    let current = state.log_level.current();
    match session().as_ref() {
        Some(s) => View {
            active: true,
            started_ms: Some(s.started_ms),
            until_ms: Some(s.until_ms),
            remaining_s: Some(s.until_ms.saturating_sub(now).div_ceil(1000)),
            started_by: Some(s.by.clone()),
            level: current,
        },
        None => View {
            active: false,
            started_ms: None,
            until_ms: None,
            remaining_s: None,
            started_by: None,
            level: current,
        },
    }
}

#[derive(Deserialize)]
pub(crate) struct StartBody {
    minutes: u64,
}

/// `GET /api/support/reproduce`
pub(crate) async fn get(State(state): State<AppState>) -> Json<View> {
    Json(view(&state))
}

/// `POST /api/support/reproduce {minutes}`: start or restart the window.
pub(crate) async fn start(
    State(state): State<AppState>,
    identity: Identity,
    Json(body): Json<StartBody>,
) -> Response {
    if !(MIN_MINUTES..=MAX_MINUTES).contains(&body.minutes) {
        return (
            StatusCode::BAD_REQUEST,
            format!("minutes must be {MIN_MINUTES} to {MAX_MINUTES}"),
        )
            .into_response();
    }
    let now = journal::now_ms();
    let until_ms = now + body.minutes * 60_000;
    let id = {
        let mut guard = session();
        let previous = match guard.as_ref() {
            Some(s) => s.previous.clone(),
            None => {
                let current = state.log_level.current();
                if crate::filter_spec(&current).is_err() {
                    return (
                        StatusCode::CONFLICT,
                        "the log level is fixed by RUST_LOG and cannot be changed",
                    )
                        .into_response();
                }
                current
            }
        };
        if let Err(error) = state.log_level.set(LEVEL) {
            return (StatusCode::CONFLICT, error).into_response();
        }
        let id = guard.as_ref().map_or(1, |s| s.id + 1);
        *guard = Some(Session {
            id,
            started_ms: now,
            until_ms,
            previous,
            by: identity.username.clone(),
        });
        id
    };
    journal::info(Area::System, "reproduce")
        .detail(format!(
            "debug log level for {} min (by {})",
            body.minutes, identity.username
        ))
        .force()
        .record();
    record(
        &state,
        AuditEntry::success(&identity.username, "support.reproduce")
            .detail(format!("{} min", body.minutes)),
    );
    tracing::info!(
        minutes = body.minutes,
        "reproduce window started, log level debug"
    );
    let for_task = state.clone();
    let task = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(
            until_ms.saturating_sub(journal::now_ms()),
        ))
        .await;
        finish(&for_task, Some(id), "expired");
    });
    if let Some(old) = TIMER
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .replace(task.abort_handle())
    {
        old.abort();
    }
    Json(view(&state)).into_response()
}

/// `DELETE /api/support/reproduce`: end early.
pub(crate) async fn stop(State(state): State<AppState>, identity: Identity) -> Json<View> {
    if finish(&state, None, "stopped") {
        record(
            &state,
            AuditEntry::success(&identity.username, "support.reproduce.stop"),
        );
    }
    Json(view(&state))
}

/// Ends the session (only `id` when given) and restores the previous level,
/// unless someone changed the level by hand meanwhile.
fn finish(state: &AppState, id: Option<u64>, why: &str) -> bool {
    // Level restored under the lock: a start in between sees the result.
    let (ended, current, restored) = {
        let mut guard = session();
        let ended = match guard.as_ref() {
            Some(s) if id.is_none_or(|id| id == s.id) => guard.take(),
            _ => None,
        };
        let Some(ended) = ended else {
            return false;
        };
        let current = state.log_level.current();
        let restored = current == LEVEL && state.log_level.set(&ended.previous).is_ok();
        (ended, current, restored)
    };
    let detail = if restored {
        format!("{why}, log level back to {}", ended.previous)
    } else {
        format!("{why}, log level left at {current} (changed by hand)")
    };
    journal::info(Area::System, "reproduce")
        .detail(detail)
        .force()
        .record();
    tracing::info!(why, "reproduce window ended");
    true
}
