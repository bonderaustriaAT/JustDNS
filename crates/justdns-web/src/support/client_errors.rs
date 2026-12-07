// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Errors reported by the browser UI: journal area `ui` plus a small ring
//! (with stacks) for the support bundle.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use justdns_journal::{self as journal, Area};
use serde::{Deserialize, Serialize};

use crate::Identity;

/// Errors per request.
const MAX_PER_REQUEST: usize = 20;
/// Errors accepted per minute and user.
const MAX_PER_MINUTE: u32 = 30;
/// Users tracked per window.
const MAX_USERS: usize = 64;
/// Ring size for the bundle.
const RING: usize = 100;
const MAX_MESSAGE: usize = 500;
const MAX_STACK: usize = 2000;
const MAX_SHORT: usize = 200;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    #[serde(default)]
    errors: Vec<ClientError>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientError {
    /// `error` | `rejection` | `render` | `api`
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Browser time of the error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u64>,
    /// Server receive time.
    #[serde(default)]
    pub received_ms: u64,
    #[serde(default)]
    pub user: String,
}

static RECENT: Mutex<VecDeque<ClientError>> = Mutex::new(VecDeque::new());
/// Window start and used count per user.
static BUDGET: Mutex<Option<(u64, HashMap<String, u32>)>> = Mutex::new(None);

/// Steuer- und Richtungszeichen raus; `keep_lines` laesst `\n` (Stack).
fn clean(value: &str, keep_lines: bool) -> String {
    value
        .chars()
        .map(|c| match c {
            '\n' if keep_lines => '\n',
            '\u{200b}'..='\u{200f}'
            | '\u{061c}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

fn clip(value: &str, max: usize) -> String {
    clip_clean(&clean(value, false), max)
}

fn clip_clean(value: &str, max: usize) -> String {
    let value = value.trim();
    if value.len() <= max {
        return value.to_string();
    }
    let mut end = max;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &value[..end])
}

fn clip_opt(value: Option<String>, max: usize) -> Option<String> {
    value.map(|v| clip(&v, max)).filter(|v| !v.is_empty())
}

/// How many of `n` errors fit into this user's current minute.
fn admit(user: &str, now: u64, n: u32) -> u32 {
    let mut guard = BUDGET.lock().unwrap_or_else(|p| p.into_inner());
    let (start, used) = guard.get_or_insert_with(|| (now, HashMap::new()));
    if now.saturating_sub(*start) >= 60_000 || now < *start {
        *start = now;
        used.clear();
    }
    if !used.contains_key(user) && used.len() >= MAX_USERS {
        return 0;
    }
    let count = used.entry(user.to_string()).or_insert(0);
    let allowed = MAX_PER_MINUTE.saturating_sub(*count).min(n);
    *count += allowed;
    allowed
}

/// `POST /api/diag/client-errors {errors: [...]}`
pub(crate) async fn report(identity: Identity, Json(body): Json<Report>) -> Response {
    let now = journal::now_ms();
    let wanted = body.errors.len().min(MAX_PER_REQUEST) as u32;
    let allowed = admit(&identity.username, now, wanted) as usize;
    for raw in body.errors.into_iter().take(allowed) {
        let kind = match raw.kind.as_str() {
            "error" | "rejection" | "render" | "api" => raw.kind.clone(),
            _ => "error".to_string(),
        };
        let error = ClientError {
            kind,
            message: clip(&raw.message, MAX_MESSAGE),
            page: clip_opt(raw.page, MAX_SHORT),
            source: clip_opt(raw.source, MAX_SHORT),
            stack: raw
                .stack
                .map(|v| clip_clean(&clean(&v, true), MAX_STACK))
                .filter(|v| !v.is_empty()),
            status: raw.status,
            version: clip_opt(raw.version, 40),
            at_ms: raw.at_ms,
            received_ms: now,
            user: identity.username.clone(),
        };
        // Melder zuerst: Kuerzung trifft nur die Nachricht.
        let mut detail = format!("{}: {} error", error.user, error.kind);
        if let Some(page) = &error.page {
            detail.push_str(&format!(" on {page}"));
        }
        if let Some(status) = error.status {
            detail.push_str(&format!(" (HTTP {status})"));
        }
        detail.push_str(&format!(": {}", error.message));
        // Only render crashes count as a problem (one key, viewer text
        // must not fill the problem list); the rest is history.
        let entry = if error.kind == "render" {
            journal::warn(Area::Ui, "render")
        } else {
            journal::info(Area::Ui, error.kind.clone())
        };
        entry.detail(detail).record();
        let mut ring = RECENT.lock().unwrap_or_else(|p| p.into_inner());
        if ring.len() >= RING {
            ring.pop_front();
        }
        ring.push_back(error);
    }
    if allowed < wanted as usize {
        return (StatusCode::TOO_MANY_REQUESTS, "too many error reports").into_response();
    }
    StatusCode::NO_CONTENT.into_response()
}

/// Recent errors since `since_ms`, oldest first.
pub fn recent(since_ms: u64) -> Vec<ClientError> {
    RECENT
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .filter(|e| e.received_ms >= since_ms)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_respects_char_boundaries() {
        let s = "ä".repeat(10);
        let c = clip(&s, 5);
        assert!(c.ends_with("..."));
        assert!(c.len() <= 8);
    }

    #[test]
    fn clean_strips_control_chars() {
        assert_eq!(clip("a\nb\r\u{1b}[31mc\u{202e}d", 50), "a b  [31mc d");
        assert_eq!(clean("x\ny\tz", true), "x\ny z");
    }
}
