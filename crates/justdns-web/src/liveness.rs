// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Liveness of the background loops: a panic in one iteration is caught, logged
//! and retried with backoff instead of silently ending the loop, and each loop
//! records its last tick so `/api/health` can report a stuck one.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use tracing::error;

/// First retry delay after a panicked iteration.
const BACKOFF_START: Duration = Duration::from_secs(1);
/// Retry delay cap.
pub const BACKOFF_MAX: Duration = Duration::from_secs(300);

struct LoopState {
    last_tick: Instant,
    /// Critical loops: stale past this gap fails `/api/health`.
    critical_gap: Option<Duration>,
    panics: u64,
}

#[derive(Default)]
struct Inner {
    loops: BTreeMap<&'static str, LoopState>,
    /// Last error per component (rebuild, TLS reload), `None` once it recovers.
    errors: BTreeMap<&'static str, String>,
    /// Critical components flagged down (fails `/api/health`).
    down: BTreeMap<&'static str, bool>,
    /// Letzte Keepalive-Runde: Upstream antwortet. Nur Hinweis, nie `failing`.
    upstream: Option<bool>,
}

/// Shared liveness registry. One per process, see [`global`].
#[derive(Default)]
pub struct Liveness {
    inner: Mutex<Inner>,
}

/// One snapshot for the health endpoint.
pub struct Report {
    /// Critical loops past their gap and critical components flagged down.
    pub failing: Vec<&'static str>,
    /// Components with a recorded error (informational).
    pub errors: Vec<(&'static str, String)>,
    /// Upstream-Erreichbarkeit, `None` = noch unbekannt.
    pub upstream: Option<bool>,
}

/// One background loop, for diagnostics.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoopInfo {
    pub name: &'static str,
    pub secs_since_tick: u64,
    pub critical_gap_secs: Option<u64>,
    pub overdue: bool,
    pub panics: u64,
}

/// Journal area of a liveness component.
fn area_of(name: &str) -> justdns_journal::Area {
    use justdns_journal::Area;
    if name.starts_with("blockpage") {
        Area::Blockpage
    } else if name == "tls" {
        Area::Tls
    } else if name.contains("rebuild") {
        Area::Policy
    } else if name.starts_with("dot") || name.starts_with("doh") || name.starts_with("dns") {
        Area::Dns
    } else {
        Area::System
    }
}

/// The process-wide registry.
pub fn global() -> &'static Liveness {
    static GLOBAL: OnceLock<Liveness> = OnceLock::new();
    GLOBAL.get_or_init(Liveness::default)
}

impl Liveness {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Register a loop (ticked now). `critical_gap` makes it count for health.
    pub fn register(&self, name: &'static str, critical_gap: Option<Duration>) {
        self.lock().loops.insert(
            name,
            LoopState {
                last_tick: Instant::now(),
                critical_gap,
                panics: 0,
            },
        );
    }

    /// Record a finished iteration.
    pub fn tick(&self, name: &'static str) {
        if let Some(state) = self.lock().loops.get_mut(name) {
            state.last_tick = Instant::now();
        }
    }

    fn record_panic(&self, name: &'static str) {
        if let Some(state) = self.lock().loops.get_mut(name) {
            state.panics += 1;
        }
    }

    /// Panics caught so far in loop `name`.
    pub fn panics(&self, name: &str) -> u64 {
        self.lock().loops.get(name).map_or(0, |state| state.panics)
    }

    /// Set or clear the last error of a component.
    pub fn set_error(&self, name: &'static str, error: Option<String>) {
        let detail = error
            .clone()
            .unwrap_or_else(|| format!("{name} running again"));
        justdns_journal::transition(area_of(name), name, error.is_none(), name, detail);
        let mut inner = self.lock();
        match error {
            Some(error) => {
                inner.errors.insert(name, error);
            }
            None => {
                inner.errors.remove(name);
            }
        }
    }

    /// Flag a critical component (e.g. the DNS listener) down or up.
    pub fn set_down(&self, name: &'static str, down: bool) {
        self.lock().down.insert(name, down);
    }

    /// Ergebnis der letzten Upstream-Runde (`None` = keine Upstreams).
    pub fn set_upstream(&self, answered: Option<bool>) {
        self.lock().upstream = answered;
    }

    /// All loops with seconds since their last tick.
    pub fn loops(&self) -> Vec<LoopInfo> {
        let inner = self.lock();
        let now = Instant::now();
        inner
            .loops
            .iter()
            .map(|(name, state)| {
                let since = now.duration_since(state.last_tick).as_secs();
                LoopInfo {
                    name,
                    secs_since_tick: since,
                    critical_gap_secs: state.critical_gap.map(|g| g.as_secs()),
                    overdue: state.critical_gap.is_some_and(|g| since > g.as_secs()),
                    panics: state.panics,
                }
            })
            .collect()
    }

    /// The current health snapshot.
    pub fn report(&self) -> Report {
        let inner = self.lock();
        let now = Instant::now();
        let mut failing: Vec<&'static str> = inner
            .loops
            .iter()
            .filter(|(_, state)| {
                state
                    .critical_gap
                    .is_some_and(|gap| now.duration_since(state.last_tick) > gap)
            })
            .map(|(name, _)| *name)
            .collect();
        failing.extend(
            inner
                .down
                .iter()
                .filter(|(_, down)| **down)
                .map(|(n, _)| *n),
        );
        let errors = inner
            .errors
            .iter()
            .map(|(name, error)| (*name, error.clone()))
            .collect();
        Report {
            failing,
            errors,
            upstream: inner.upstream,
        }
    }
}

/// Run `body`, catching a panic. A panic is logged and counted against loop
/// `name`; `None` is returned so the caller can back off and continue.
pub fn run_guarded<T>(name: &'static str, body: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => Some(value),
        Err(payload) => {
            global().record_panic(name);
            error!(task = name, panic = %panic_message(&*payload), "background task panicked; continuing");
            None
        }
    }
}

/// Next backoff delay after a failure.
pub fn next_backoff(current: Duration) -> Duration {
    (current * 2).clamp(BACKOFF_START, BACKOFF_MAX)
}

/// Spawn a named, supervised thread. `make` runs once on the thread (warm-up,
/// setup) and returns the step; each step is one iteration including its own
/// sleep. A panicking step is logged and retried with backoff.
pub fn spawn_supervised<M, F>(name: &'static str, critical_gap: Option<Duration>, make: M)
where
    M: FnOnce() -> F + Send + 'static,
    F: FnMut(),
{
    global().register(name, critical_gap);
    let spawned = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            let mut step = make();
            let mut backoff = BACKOFF_START;
            loop {
                if run_guarded(name, &mut step).is_some() {
                    global().tick(name);
                    backoff = BACKOFF_START;
                } else {
                    std::thread::sleep(backoff);
                    backoff = next_backoff(backoff);
                }
            }
        });
    if let Err(error) = spawned {
        error!(task = name, %error, "could not start background thread");
    }
}

/// Route panics (any thread) into the tracing log so they reach the log ring and
/// the rotating file, not just stderr.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let name = thread.name().unwrap_or("unnamed");
        let message = panic_message(info.payload());
        error!(thread = name, %location, panic = %message, "panic");
        crate::support::write_crash(name, &location, &message);
    }));
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarded_panic_is_caught_and_counted() {
        global().register("test-guarded", None);
        assert_eq!(run_guarded("test-guarded", || 7), Some(7));
        assert_eq!(
            run_guarded("test-guarded", || -> u8 { panic!("boom") }),
            None
        );
        assert_eq!(global().panics("test-guarded"), 1);
    }

    #[test]
    fn stale_critical_loop_and_down_flag_fail_the_report() {
        let liveness = Liveness::default();
        liveness.register("fresh", Some(Duration::from_secs(60)));
        liveness.register("stale", Some(Duration::ZERO));
        liveness.register("info", None);
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(liveness.report().failing, vec!["stale"]);
        liveness.set_down("dns", true);
        assert!(liveness.report().failing.contains(&"dns"));
        liveness.set_down("dns", false);
        liveness.set_error("rebuild", Some("x".into()));
        let report = liveness.report();
        assert_eq!(report.failing, vec!["stale"]);
        assert_eq!(report.errors.len(), 1);
    }

    #[test]
    fn upstream_state_is_a_hint_only() {
        let liveness = Liveness::default();
        assert_eq!(liveness.report().upstream, None);
        liveness.set_upstream(Some(false));
        let report = liveness.report();
        assert_eq!(report.upstream, Some(false));
        assert!(report.failing.is_empty());
        liveness.set_upstream(Some(true));
        assert_eq!(liveness.report().upstream, Some(true));
    }

    #[test]
    fn backoff_doubles_up_to_the_cap() {
        assert_eq!(next_backoff(Duration::from_secs(1)), Duration::from_secs(2));
        assert_eq!(next_backoff(BACKOFF_MAX), BACKOFF_MAX);
    }
}
