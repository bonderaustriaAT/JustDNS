// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Cron scheduler: runs scripts with active schedules on their target hosts.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;

use chrono::Utc;
use cron::Schedule;
use tokio::sync::watch;
use tracing::{info, warn};

use crate::model::Data;
use crate::run_history::{RunHistory, RunTrigger};
use crate::script_runner::{self, ScriptAuth, ScriptTarget};
use crate::session::Target;

/// Callback to record an audit entry from outside the crate.
pub type AuditFn = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

/// Callback to resolve a credential to its auth material.
pub type CredentialFn =
    Arc<dyn Fn(&str) -> Option<ScriptAuth> + Send + Sync>;

/// Converts a 5-field cron expression to the 7-field format the `cron` crate expects.
fn to_seven_field(expr: &str) -> String {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    match parts.len() {
        5 => format!("0 {} *", expr),
        6 => format!("0 {}", expr),
        7 => expr.to_owned(),
        _ => expr.to_owned(),
    }
}

pub fn parse_cron(expr: &str) -> Option<Schedule> {
    Schedule::from_str(&to_seven_field(expr)).ok()
}

pub struct SchedulerHandle {
    _stop: watch::Sender<bool>,
}

impl SchedulerHandle {
    pub fn stop(self) {
        let _ = self._stop.send(true);
    }
}

/// Start the scheduler loop. Returns a handle to stop it.
pub fn start(
    data_fn: Arc<dyn Fn() -> Arc<Data> + Send + Sync>,
    history: Arc<RunHistory>,
    credential_fn: CredentialFn,
    audit_fn: AuditFn,
    allow: fn(std::net::IpAddr) -> bool,
) -> SchedulerHandle {
    let (stop_tx, stop_rx) = watch::channel(false);

    tokio::spawn(scheduler_loop(
        data_fn,
        history,
        credential_fn,
        audit_fn,
        allow,
        stop_rx,
    ));

    SchedulerHandle { _stop: stop_tx }
}

async fn scheduler_loop(
    data_fn: Arc<dyn Fn() -> Arc<Data> + Send + Sync>,
    history: Arc<RunHistory>,
    credential_fn: CredentialFn,
    audit_fn: AuditFn,
    allow: fn(std::net::IpAddr) -> bool,
    mut stop: watch::Receiver<bool>,
) {
    let mut last_run: HashMap<String, chrono::DateTime<Utc>> = HashMap::new();

    loop {
        tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_secs(30)) => {}
            _ = stop.changed() => {
                if *stop.borrow() { return; }
            }
        }

        let data = data_fn();
        let now = Utc::now();

        for script in &data.scripts {
            let Some(schedule) = &script.schedule else { continue };
            if !schedule.enabled || schedule.target_hosts.is_empty() {
                continue;
            }
            let Some(cron) = parse_cron(&schedule.expression) else {
                warn!(script = %script.name, expr = %schedule.expression, "ungueltige Cron-Expression");
                continue;
            };

            let last = last_run.get(&script.id).copied().unwrap_or(now);
            let Some(next_fire) = cron.after(&last).next() else { continue };
            if next_fire > now {
                continue;
            }

            last_run.insert(script.id.clone(), now);

            let mut targets = Vec::new();
            for host_id in &schedule.target_hosts {
                let Some(host) = data.host(host_id) else { continue };
                let Some(cred_id) = &host.credential else {
                    warn!(script = %script.name, host = %host.name, "kein Credential, uebersprungen");
                    continue;
                };
                let Some(auth) = credential_fn(cred_id) else {
                    warn!(script = %script.name, host = %host.name, "Credential nicht ladbar");
                    continue;
                };
                targets.push(ScriptTarget {
                    host_id: host.id.clone(),
                    hostname: host.name.clone(),
                    target: Target {
                        address: host.address.clone(),
                        port: host.port,
                        username: host.username.clone(),
                    },
                    auth,
                    host_key: host.host_key.clone(),
                    allow,
                });
            }

            if targets.is_empty() {
                continue;
            }

            let script_clone = script.clone();
            let history = Arc::clone(&history);
            let audit_fn = Arc::clone(&audit_fn);

            tokio::spawn(async move {
                let empty = HashMap::new();
                let results =
                    script_runner::run_script(&script_clone, targets, &empty).await;

                let run = RunHistory::new_run(
                    &script_clone.id,
                    &script_clone.name,
                    RunTrigger::Scheduled,
                    &results,
                );

                let ok = results.iter().filter(|r| r.exit_code == Some(0)).count();
                let fail = results.len() - ok;

                info!(
                    script = %script_clone.name,
                    ok,
                    fail,
                    "Cron-Lauf abgeschlossen"
                );

                let detail = format!("{ok} OK, {fail} Fehler");
                if fail > 0 {
                    audit_fn("connect.script.cron.fail", &script_clone.name, &detail);
                } else {
                    audit_fn("connect.script.cron", &script_clone.name, &detail);
                }

                if let Err(e) = history.record(run) {
                    warn!(error = %e, "Run-History Schreibfehler");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_to_seven_field() {
        assert_eq!(to_seven_field("30 9 * * *"), "0 30 9 * * * *");
        assert_eq!(to_seven_field("0 0 1 * *"), "0 0 0 1 * * *");
    }

    #[test]
    fn parses_ui_cron() {
        assert!(parse_cron("30 9 * * *").is_some());
        assert!(parse_cron("0 * * * *").is_some());
        assert!(parse_cron("0 0 1 * *").is_some());
        assert!(parse_cron("0 9 * * 1,3,5").is_some());
        assert!(parse_cron("nope").is_none());
    }
}
