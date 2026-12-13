// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Audit for config writes whose handlers record nothing themselves
//! (lists, rewrites, aliases, devices, groups, schedules).

use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};

/// Body read limit for the target peek; larger bodies stay unread.
const PEEK_LIMIT: usize = 256 * 1024;

/// Audit action for a write, `None` = not covered here.
pub fn action(method: &Method, path: &str) -> Option<(String, Option<String>)> {
    let verb = match *method {
        Method::POST => "add",
        Method::PUT => "update",
        Method::DELETE => "remove",
        _ => return None,
    };
    let rest = path.strip_prefix("/api/")?;
    let parts: Vec<&str> = rest.split('/').collect();
    let named = |name: &str| Some((name.to_string(), None));
    match parts.as_slice() {
        ["lists", kind @ ("allow" | "block")] => {
            let verb = if verb == "update" { "note" } else { verb };
            named(&format!("lists.{kind}.{verb}"))
        }
        ["lists", kind @ ("allow" | "block"), "enabled"] => {
            named(&format!("lists.{kind}.enabled"))
        }
        ["lists", "subscriptions"] => named(&format!("lists.subscription.{verb}")),
        ["lists", "subscriptions", id] => {
            Some((format!("lists.subscription.{verb}"), Some(id.to_string())))
        }
        ["lists", "presets", key] => Some(("lists.preset.update".into(), Some(key.to_string()))),
        ["lists", "refresh"] => named("lists.refresh"),
        ["rewrites"] => named(&format!("rewrites.{verb}")),
        ["rewrites", "enabled"] => named("rewrites.enabled"),
        ["aliases"] => named(&format!("aliases.{verb}")),
        ["clients"] => named(&format!("clients.{verb}")),
        ["clients", "allow"] if verb == "remove" => named("clients.allow.remove"),
        ["clients", "allow"] => named("clients.allow"),
        ["groups"] => named(&format!("groups.{verb}")),
        ["schedules"] => named(&format!("schedules.{verb}")),
        _ => None,
    }
}

/// Reads the JSON body for a subject (domain, name, device); the request is
/// rebuilt with the same bytes. Never takes URLs (list URLs can carry keys).
pub async fn peek_target(request: Request) -> Result<(Request, Option<String>), Response> {
    let too_large = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
        .is_some_and(|len| len > PEEK_LIMIT);
    if too_large {
        return Err(StatusCode::PAYLOAD_TOO_LARGE.into_response());
    }
    let (parts, body) = request.into_parts();
    let Ok(bytes) = to_bytes(body, PEEK_LIMIT).await else {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            "request body too large or broken",
        )
            .into_response());
    };
    let target = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|value| subject(&value));
    Ok((Request::from_parts(parts, Body::from(bytes)), target))
}

fn subject(value: &serde_json::Value) -> Option<String> {
    for key in ["domain", "name", "target", "id", "client"] {
        match value.get(key) {
            Some(serde_json::Value::String(s)) if !s.is_empty() => return Some(s.clone()),
            Some(serde_json::Value::Number(n)) => return Some(n.to_string()),
            _ => {}
        }
    }
    value
        .get("names")
        .and_then(|names| names.get(0))
        .and_then(|name| name.as_str())
        .map(str::to_string)
}

/// Outcome note for a status; `None` = success.
pub fn failure_note(status: StatusCode) -> Option<String> {
    (!status.is_success()).then(|| format!("HTTP {}", status.as_u16()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_writes_to_actions() {
        let a = |m: Method, p: &str| action(&m, p);
        assert_eq!(
            a(Method::POST, "/api/lists/allow"),
            Some(("lists.allow.add".into(), None))
        );
        assert_eq!(
            a(Method::PUT, "/api/lists/block"),
            Some(("lists.block.note".into(), None))
        );
        assert_eq!(
            a(Method::PUT, "/api/lists/allow/enabled"),
            Some(("lists.allow.enabled".into(), None))
        );
        assert_eq!(
            a(Method::DELETE, "/api/lists/subscriptions/7"),
            Some(("lists.subscription.remove".into(), Some("7".into())))
        );
        assert_eq!(
            a(Method::PUT, "/api/schedules"),
            Some(("schedules.update".into(), None))
        );
        assert_eq!(a(Method::POST, "/api/lists/simulate"), None);
        assert_eq!(a(Method::GET, "/api/clients"), None);
        assert_eq!(a(Method::POST, "/api/settings"), None);
    }

    #[test]
    fn subject_prefers_names_and_skips_urls() {
        let v = serde_json::json!({"url": "https://x/list?key=secret", "name": "Ads"});
        assert_eq!(subject(&v), Some("Ads".into()));
        let v = serde_json::json!({"url": "https://x/list?key=secret"});
        assert_eq!(subject(&v), None);
        let v = serde_json::json!({"names": ["nas.lan"], "ips": ["10.0.0.2"]});
        assert_eq!(subject(&v), Some("nas.lan".into()));
    }
}
