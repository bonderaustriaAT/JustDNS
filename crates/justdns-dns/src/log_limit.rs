// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Per-call-site limit for log lines that can fire on every packet or
//! connection (scanners, junk traffic, retrying clients).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Lines per minute and call site before suppressing.
pub const PER_MINUTE: u32 = 10;
const WINDOW_MS: u64 = 60_000;

pub struct LogLimit {
    pub what: &'static str,
    window_start: AtomicU64,
    used: AtomicU32,
    suppressed: AtomicU32,
}

impl LogLimit {
    pub const fn new(what: &'static str) -> Self {
        Self {
            what,
            window_start: AtomicU64::new(0),
            used: AtomicU32::new(0),
            suppressed: AtomicU32::new(0),
        }
    }

    /// `Some(n)` when the line may be logged, `n` = lines suppressed in the
    /// previous window (log a summary when > 0). `None` = skip.
    pub fn admit(&self) -> Option<u32> {
        self.admit_at(now_ms())
    }

    fn admit_at(&self, now: u64) -> Option<u32> {
        let start = self.window_start.load(Ordering::Relaxed);
        let mut carried = 0;
        if (now < start || now - start >= WINDOW_MS)
            && self
                .window_start
                .compare_exchange(start, now, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
        {
            self.used.store(0, Ordering::Relaxed);
            carried = self.suppressed.swap(0, Ordering::Relaxed);
        }
        if self.used.fetch_add(1, Ordering::Relaxed) < PER_MINUTE {
            Some(carried)
        } else {
            self.suppressed.fetch_add(1, Ordering::Relaxed);
            if carried > 0 {
                // Window just rolled under contention: keep the count.
                self.suppressed.fetch_add(carried, Ordering::Relaxed);
            }
            None
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `warn!` limited per call site; reports suppressed lines once per window.
#[macro_export]
macro_rules! limited_warn {
    ($what:literal, $($arg:tt)+) => {{
        static LIMIT: $crate::log_limit::LogLimit = $crate::log_limit::LogLimit::new($what);
        if let Some(suppressed) = LIMIT.admit() {
            if suppressed > 0 {
                tracing::warn!(
                    suppressed,
                    what = LIMIT.what,
                    "similar log lines suppressed in the last minute"
                );
            }
            tracing::warn!($($arg)+, $what);
        }
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_per_window_and_reports_suppressed() {
        let limit = LogLimit::new("x");
        let base = 1_000_000;
        for _ in 0..PER_MINUTE {
            assert_eq!(limit.admit_at(base), Some(0));
        }
        assert_eq!(limit.admit_at(base + 10), None);
        assert_eq!(limit.admit_at(base + 20), None);
        assert_eq!(limit.admit_at(base + WINDOW_MS), Some(2));
        assert_eq!(limit.admit_at(base + WINDOW_MS + 1), Some(0));
    }

    #[test]
    fn clock_step_back_starts_a_new_window() {
        let limit = LogLimit::new("x");
        for _ in 0..=PER_MINUTE {
            limit.admit_at(5_000_000);
        }
        assert_eq!(limit.admit_at(1_000_000), Some(1));
    }
}
