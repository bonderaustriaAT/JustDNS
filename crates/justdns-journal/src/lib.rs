// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Per-area event journal: state changes, failures and runs of every feature.
//!
//! Ring per area in memory, hourly JSON Lines files on disk, flood guard.

pub mod prune;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Events kept per area in memory.
pub const RING_PER_AREA: usize = 500;
/// Distinct events per area and minute before dropping.
pub const MAX_PER_MINUTE: u32 = 30;
/// Identical events within this window are collapsed into one.
pub const COLLAPSE_MS: u64 = 60_000;
/// Longest stored detail text.
pub const MAX_DETAIL: usize = 512;
/// File name prefix of the journal files.
pub const FILE_PREFIX: &str = "journal-";
/// File name suffix of the journal files.
pub const FILE_SUFFIX: &str = ".jsonl";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Area {
    Dns,
    Tls,
    Upstream,
    #[serde(alias = "blockpage")]
    Portal,
    Home,
    Lists,
    Policy,
    Updater,
    Ha,
    Backup,
    Notify,
    Auth,
    Settings,
    Devices,
    Schedules,
    Reports,
    Querylog,
    Analysis,
    Metrics,
    System,
    Ui,
}

impl Area {
    pub const ALL: [Area; 21] = [
        Area::Dns,
        Area::Tls,
        Area::Upstream,
        Area::Portal,
        Area::Home,
        Area::Lists,
        Area::Policy,
        Area::Updater,
        Area::Ha,
        Area::Backup,
        Area::Notify,
        Area::Auth,
        Area::Settings,
        Area::Devices,
        Area::Schedules,
        Area::Reports,
        Area::Querylog,
        Area::Analysis,
        Area::Metrics,
        Area::System,
        Area::Ui,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Area::Dns => "dns",
            Area::Tls => "tls",
            Area::Upstream => "upstream",
            Area::Portal => "portal",
            Area::Home => "home",
            Area::Lists => "lists",
            Area::Policy => "policy",
            Area::Updater => "updater",
            Area::Ha => "ha",
            Area::Backup => "backup",
            Area::Notify => "notify",
            Area::Auth => "auth",
            Area::Settings => "settings",
            Area::Devices => "devices",
            Area::Schedules => "schedules",
            Area::Reports => "reports",
            Area::Querylog => "querylog",
            Area::Analysis => "analysis",
            Area::Metrics => "metrics",
            Area::System => "system",
            Area::Ui => "ui",
        }
    }

    pub fn parse(value: &str) -> Option<Area> {
        Area::ALL.into_iter().find(|a| a.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Ok,
    Info,
    Warn,
    Fail,
}

impl Outcome {
    pub fn is_problem(self) -> bool {
        matches!(self, Outcome::Warn | Outcome::Fail)
    }
}

fn one() -> u32 {
    1
}

fn is_one(v: &u32) -> bool {
    *v == 1
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub at_ms: u64,
    pub area: Area,
    pub action: String,
    pub outcome: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Subject (peer, upstream, portal entry) when one action covers several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Collapsed repeats, 1 = single event.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub count: u32,
    /// Time of the last collapsed repeat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ms: Option<u64>,
}

impl Event {
    fn same_kind(&self, other: &Event) -> bool {
        self.action == other.action
            && self.outcome == other.outcome
            && self.detail == other.detail
            && self.key == other.key
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn clip(mut text: String) -> String {
    if text.len() > MAX_DETAIL {
        let mut cut = MAX_DETAIL;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push('…');
    }
    text
}

/// Builder returned by [`ok`], [`info`], [`warn`], [`fail`].
#[must_use = "call .record()"]
pub struct Entry {
    event: Event,
    force: bool,
}

impl Entry {
    /// State change: never dropped by the flood cap.
    pub fn force(mut self) -> Self {
        self.force = true;
        self
    }

    pub fn ms(mut self, duration_ms: u64) -> Self {
        self.event.duration_ms = Some(duration_ms);
        self
    }

    pub fn took(self, started: std::time::Instant) -> Self {
        self.ms(started.elapsed().as_millis() as u64)
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.event.key = Some(key.into());
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        let text: String = detail.into();
        if !text.is_empty() {
            self.event.detail = Some(clip(text));
        }
        self
    }

    pub fn record(self) {
        global().record_inner(self.event, self.force);
    }

    pub fn record_in(self, journal: &Journal) {
        journal.record_inner(self.event, self.force);
    }
}

pub fn entry(area: Area, action: impl Into<String>, outcome: Outcome) -> Entry {
    Entry {
        event: Event {
            at_ms: now_ms(),
            area,
            action: action.into(),
            outcome,
            duration_ms: None,
            detail: None,
            key: None,
            count: 1,
            last_ms: None,
        },
        force: false,
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn ok(area: Area, action: impl Into<String>) -> Entry {
    entry(area, action, Outcome::Ok)
}

pub fn info(area: Area, action: impl Into<String>) -> Entry {
    entry(area, action, Outcome::Info)
}

pub fn warn(area: Area, action: impl Into<String>) -> Entry {
    entry(area, action, Outcome::Warn)
}

pub fn fail(area: Area, action: impl Into<String>) -> Entry {
    entry(area, action, Outcome::Fail)
}

/// Records only when the state of `key` changes. First seen good state is
/// silent, first seen bad state is recorded.
pub fn transition(area: Area, key: &str, good: bool, action: &str, detail: impl Into<String>) {
    global().transition(area, key, good, action, detail);
}

/// See [`Journal::resolve_keys`].
pub fn resolve_keys(area: Area, matches: impl Fn(&str) -> bool, detail: &str) {
    global().resolve_keys(area, matches, detail);
}

#[derive(Default)]
struct AreaState {
    ring: VecDeque<Event>,
    window_start: u64,
    in_window: u32,
    dropped: u32,
    /// Newest ring entry has unwritten repeats.
    collapsed_dirty: bool,
}

enum Msg {
    Event(Event),
    Flush(Sender<()>),
}

pub struct Journal {
    areas: Mutex<BTreeMap<Area, AreaState>>,
    states: Mutex<HashMap<(Area, String), bool>>,
    sink: OnceLock<Sender<Msg>>,
    dir: OnceLock<PathBuf>,
}

impl Default for Journal {
    fn default() -> Self {
        Self::new()
    }
}

static GLOBAL: OnceLock<Journal> = OnceLock::new();

pub fn global() -> &'static Journal {
    GLOBAL.get_or_init(Journal::new)
}

/// Starts the file sink of the global journal and loads the last `retention`.
pub fn init(dir: &Path, retention: Duration) {
    global().start(dir, retention);
}

impl Journal {
    pub fn new() -> Self {
        Self {
            areas: Mutex::new(BTreeMap::new()),
            states: Mutex::new(HashMap::new()),
            sink: OnceLock::new(),
            dir: OnceLock::new(),
        }
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.get().map(PathBuf::as_path)
    }

    /// Loads recent files into the rings, then writes new events to `dir`.
    pub fn start(&'static self, dir: &Path, retention: Duration) {
        let (tx, rx) = mpsc::channel::<Msg>();
        if self.sink.set(tx).is_err() {
            return;
        }
        let _ = fs::create_dir_all(dir);
        let since = now_ms().saturating_sub(retention.as_millis() as u64);
        self.load(dir, since);
        let _ = self.dir.set(dir.to_path_buf());
        let dir = dir.to_path_buf();
        let spawned = std::thread::Builder::new()
            .name("journal-writer".into())
            .spawn(move || writer_loop(self, &dir, rx));
        if let Err(err) = spawned {
            tracing::warn!(error = %err, "journal writer not started");
        }
    }

    fn load(&self, dir: &Path, since: u64) {
        let Ok(read) = fs::read_dir(dir) else { return };
        let mut files: Vec<PathBuf> = read
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(FILE_PREFIX) && n.ends_with(FILE_SUFFIX))
            })
            .collect();
        files.sort();
        let mut areas = lock(&self.areas);
        for path in files {
            let Ok(file) = File::open(&path) else {
                continue;
            };
            for line in BufReader::new(file).lines().map_while(Result::ok) {
                let Ok(event) = serde_json::from_str::<Event>(&line) else {
                    continue;
                };
                if event.at_ms < since {
                    continue;
                }
                let state = areas.entry(event.area).or_default();
                // Collapsed summary line replaces its first occurrence.
                if event.count > 1
                    && let Some(old) = state
                        .ring
                        .iter_mut()
                        .rev()
                        .take(64)
                        .find(|e| e.at_ms == event.at_ms && e.same_kind(&event))
                {
                    *old = event;
                    continue;
                }
                push_ring(&mut state.ring, event);
            }
        }
        // Transition state from the newest event per key, so a recovery after
        // a restart clears an old failure.
        let mut states = lock(&self.states);
        for (area, state) in areas.iter() {
            for event in state.ring.iter() {
                if let Some(key) = &event.key {
                    states.insert((*area, key.clone()), !event.outcome.is_problem());
                }
            }
        }
    }

    pub fn record(&self, event: Event) {
        self.record_inner(event, false);
    }

    fn record_inner(&self, event: Event, force: bool) {
        let now = event.at_ms;
        let mut out: Vec<Event> = Vec::new();
        let mut mirror = None;
        {
            let mut areas = lock(&self.areas);
            let state = areas.entry(event.area).or_default();
            roll_window(state, event.area, now, &mut out);
            let collapse = state.ring.back_mut().filter(|back| {
                back.same_kind(&event) && back.at_ms <= now && now - back.at_ms < COLLAPSE_MS
            });
            if let Some(back) = collapse {
                back.count = back.count.saturating_add(1);
                back.last_ms = Some(now);
                if event.duration_ms.is_some() {
                    back.duration_ms = event.duration_ms;
                }
                state.collapsed_dirty = true;
            } else {
                take_collapsed(state, &mut out);
                if state.in_window >= MAX_PER_MINUTE && !force {
                    state.dropped = state.dropped.saturating_add(1);
                } else {
                    state.in_window = state.in_window.saturating_add(1);
                    push_ring(&mut state.ring, event.clone());
                    mirror = Some(event.clone());
                    out.push(event);
                }
            }
            // Under the lock: disk order = ring order.
            for event in out {
                self.send(event);
            }
        }
        if let Some(event) = mirror {
            mirror_trace(&event);
        }
    }

    pub fn transition(
        &self,
        area: Area,
        key: &str,
        good: bool,
        action: &str,
        detail: impl Into<String>,
    ) {
        let changed = {
            let mut states = lock(&self.states);
            let previous = states.insert((area, key.to_string()), good);
            match previous {
                None => !good,
                Some(prev) => prev != good,
            }
        };
        if changed {
            let outcome = if good { Outcome::Ok } else { Outcome::Fail };
            entry(area, action, outcome)
                .key(key)
                .detail(detail)
                .force()
                .record_in(self);
        }
    }

    /// Closes open problems whose key matches (entry or peer removed): records
    /// an ok with the same action and key, so they leave `problems()`.
    pub fn resolve_keys(&self, area: Area, matches: impl Fn(&str) -> bool, detail: &str) {
        let open: Vec<(String, String)> = self
            .problems(0)
            .into_iter()
            .filter(|e| e.area == area)
            .filter_map(|e| e.key.filter(|k| matches(k)).map(|k| (e.action, k)))
            .collect();
        for (action, key) in open {
            lock(&self.states).insert((area, key.clone()), true);
            entry(area, action, Outcome::Ok)
                .key(key)
                .detail(detail)
                .force()
                .record_in(self);
        }
    }

    /// Admin quittiert ein Problem: ok mit gleicher Aktion und Key.
    pub fn acknowledge(&self, area: Area, action: &str, key: Option<&str>, by: &str) -> bool {
        let open = self
            .problems(0)
            .into_iter()
            .any(|e| e.area == area && e.action == action && e.key.as_deref() == key);
        if !open {
            return false;
        }
        let mut builder = entry(area, action, Outcome::Ok)
            .detail(format!("acknowledged by {by}"))
            .force();
        if let Some(key) = key {
            lock(&self.states).insert((area, key.to_string()), true);
            builder = builder.key(key);
        }
        builder.record_in(self);
        true
    }

    /// Writes collapsed repeats and drop summaries that are due.
    pub fn flush_pending(&self, now: u64) {
        let mut out = Vec::new();
        let mut areas = lock(&self.areas);
        for (area, state) in areas.iter_mut() {
            roll_window(state, *area, now, &mut out);
            let due = state
                .ring
                .back()
                .is_some_and(|back| back.at_ms > now || now - back.at_ms >= COLLAPSE_MS);
            if due {
                take_collapsed(state, &mut out);
            }
        }
        for event in out {
            self.send(event);
        }
    }

    /// Writes everything pending and waits for the disk (shutdown).
    pub fn flush(&self) {
        self.flush_pending(u64::MAX);
        if let Some(tx) = self.sink.get() {
            let (done_tx, done_rx) = mpsc::channel();
            if tx.send(Msg::Flush(done_tx)).is_ok() {
                let _ = done_rx.recv_timeout(Duration::from_secs(2));
            }
        }
    }

    fn send(&self, event: Event) {
        if let Some(tx) = self.sink.get() {
            let _ = tx.send(Msg::Event(event));
        }
    }

    /// Newest first, optional area, at or after `since_ms`.
    pub fn snapshot(&self, area: Option<Area>, since_ms: u64, limit: usize) -> Vec<Event> {
        let mut all: Vec<Event> = {
            let areas = lock(&self.areas);
            areas
                .iter()
                .filter(|(a, _)| area.is_none_or(|want| **a == want))
                .flat_map(|(_, s)| s.ring.iter().rev())
                .filter(|e| e.last_ms.unwrap_or(e.at_ms) >= since_ms)
                .cloned()
                .collect()
        };
        all.sort_by_key(|e| std::cmp::Reverse(e.last_ms.unwrap_or(e.at_ms)));
        all.truncate(limit);
        all
    }

    /// Per area, action and key the newest event, when it is a problem.
    pub fn problems(&self, since_ms: u64) -> Vec<Event> {
        let mut out = Vec::new();
        {
            let areas = lock(&self.areas);
            for state in areas.values() {
                let mut seen: std::collections::HashSet<(&str, Option<&str>)> =
                    std::collections::HashSet::new();
                for event in state.ring.iter().rev() {
                    if event.action == "journal.dropped" {
                        continue;
                    }
                    if !seen.insert((event.action.as_str(), event.key.as_deref())) {
                        continue;
                    }
                    if event.outcome.is_problem()
                        && event.last_ms.unwrap_or(event.at_ms) >= since_ms
                    {
                        out.push(event.clone());
                    }
                }
            }
        }
        out.sort_by_key(|e| std::cmp::Reverse(e.last_ms.unwrap_or(e.at_ms)));
        out
    }

    /// Event and problem count per area since `since_ms`.
    pub fn summary(&self, since_ms: u64) -> Vec<AreaSummary> {
        let areas = lock(&self.areas);
        areas
            .iter()
            .map(|(area, state)| {
                let mut summary = AreaSummary {
                    area: *area,
                    events: 0,
                    problems: 0,
                    last_problem: None,
                };
                for event in state
                    .ring
                    .iter()
                    .filter(|e| e.last_ms.unwrap_or(e.at_ms) >= since_ms)
                {
                    summary.events = summary.events.saturating_add(event.count);
                    if event.outcome.is_problem() {
                        summary.problems = summary.problems.saturating_add(event.count);
                        summary.last_problem = Some(event.clone());
                    }
                }
                summary
            })
            .filter(|s| s.events > 0)
            .collect()
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AreaSummary {
    pub area: Area,
    pub events: u32,
    pub problems: u32,
    pub last_problem: Option<Event>,
}

fn push_ring(ring: &mut VecDeque<Event>, event: Event) {
    if ring.len() >= RING_PER_AREA {
        ring.pop_front();
    }
    ring.push_back(event);
}

fn take_collapsed(state: &mut AreaState, out: &mut Vec<Event>) {
    if state.collapsed_dirty {
        state.collapsed_dirty = false;
        if let Some(back) = state.ring.back() {
            out.push(back.clone());
        }
    }
}

fn roll_window(state: &mut AreaState, area: Area, now: u64, out: &mut Vec<Event>) {
    // Clock stepped back: roll too.
    if now >= state.window_start && now - state.window_start < 60_000 {
        return;
    }
    // Pending repeat count first, it belongs to the ring tail.
    take_collapsed(state, out);
    if state.dropped > 0 {
        let at = if now == u64::MAX { now_ms() } else { now };
        let summary = Event {
            at_ms: at,
            area,
            action: "journal.dropped".into(),
            outcome: Outcome::Warn,
            duration_ms: None,
            detail: Some(format!(
                "{} events dropped (more than {MAX_PER_MINUTE} per minute)",
                state.dropped
            )),
            key: None,
            count: 1,
            last_ms: None,
        };
        push_ring(&mut state.ring, summary.clone());
        out.push(summary);
    }
    state.window_start = if now == u64::MAX { now_ms() } else { now };
    state.in_window = 0;
    state.dropped = 0;
}

fn mirror_trace(event: &Event) {
    let area = event.area.as_str();
    let detail = event.detail.as_deref().unwrap_or("");
    let ms = event.duration_ms.unwrap_or(0);
    match event.outcome {
        Outcome::Ok | Outcome::Info => {
            tracing::info!(area, action = %event.action, ms, detail, "journal")
        }
        Outcome::Warn | Outcome::Fail => {
            tracing::warn!(area, action = %event.action, outcome = ?event.outcome, ms, detail, "journal")
        }
    }
}

/// Hour key used in file names, UTC.
pub fn hour_key(at_ms: u64) -> String {
    let secs = (at_ms / 1000) as i64;
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|t| t.format("%Y%m%d%H").to_string())
        .unwrap_or_else(|| "0000000000".into())
}

fn writer_loop(journal: &'static Journal, dir: &Path, rx: mpsc::Receiver<Msg>) {
    let mut current: Option<(String, BufWriter<File>)> = None;
    let mut warned = false;
    let mut last_pending = std::time::Instant::now();
    loop {
        let first = match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(msg) => Some(msg),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if last_pending.elapsed() >= Duration::from_secs(5) {
            last_pending = std::time::Instant::now();
            journal.flush_pending(now_ms());
        }
        let mut batch: Vec<Msg> = first.into_iter().collect();
        batch.extend(rx.try_iter());
        let mut acks = Vec::new();
        for msg in batch {
            match msg {
                Msg::Flush(ack) => acks.push(ack),
                Msg::Event(event) => {
                    let key = hour_key(now_ms());
                    if current.as_ref().is_none_or(|(k, _)| *k != key) {
                        if let Some((_, mut w)) = current.take() {
                            let _ = w.flush();
                        }
                        let path = dir.join(format!("{FILE_PREFIX}{key}{FILE_SUFFIX}"));
                        match OpenOptions::new().create(true).append(true).open(&path) {
                            Ok(file) => current = Some((key, BufWriter::new(file))),
                            Err(err) => {
                                if !warned {
                                    warned = true;
                                    tracing::warn!(error = %err, path = %path.display(), "journal file not writable");
                                }
                                continue;
                            }
                        }
                    }
                    if let (Some((_, w)), Ok(line)) =
                        (current.as_mut(), serde_json::to_string(&event))
                    {
                        let _ = writeln!(w, "{line}");
                    }
                }
            }
        }
        if let Some((_, w)) = current.as_mut() {
            let _ = w.flush();
        }
        for ack in acks {
            if let Some((_, w)) = current.as_mut() {
                let _ = w.get_ref().sync_data();
            }
            let _ = ack.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(j: &Journal, at: u64, action: &str, outcome: Outcome, detail: &str) {
        let mut e = entry(Area::Ha, action, outcome).detail(detail);
        e.event.at_ms = at;
        e.record_in(j);
    }

    #[test]
    fn collapses_identical_events() {
        let j = Journal::new();
        for i in 0..5 {
            ev(&j, 1_000_000 + i * 1000, "sync", Outcome::Fail, "peer a");
        }
        let all = j.snapshot(None, 0, 100);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].count, 5);
        assert_eq!(all[0].last_ms, Some(1_004_000));
    }

    #[test]
    fn new_window_starts_new_entry() {
        let j = Journal::new();
        ev(&j, 1_000_000, "sync", Outcome::Fail, "peer a");
        ev(&j, 1_000_000 + COLLAPSE_MS, "sync", Outcome::Fail, "peer a");
        assert_eq!(j.snapshot(None, 0, 100).len(), 2);
    }

    #[test]
    fn floods_are_capped_and_summarised() {
        let j = Journal::new();
        for i in 0..50u64 {
            ev(&j, 1_000_000 + i, &format!("a{i}"), Outcome::Info, "");
        }
        assert_eq!(j.snapshot(None, 0, 1000).len(), MAX_PER_MINUTE as usize);
        ev(&j, 1_000_000 + 61_000, "later", Outcome::Info, "");
        let all = j.snapshot(None, 0, 1000);
        let dropped = all
            .iter()
            .find(|e| e.action == "journal.dropped")
            .expect("summary");
        assert!(dropped.detail.as_deref().unwrap().starts_with("20 events"));
    }

    #[test]
    fn problems_show_only_current_failures() {
        let j = Journal::new();
        ev(&j, 1_000, "bind", Outcome::Fail, "port 80 in use");
        ev(&j, 2_000, "bind", Outcome::Ok, "");
        ev(&j, 3_000, "fetch", Outcome::Fail, "timeout");
        let problems = j.problems(0);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].action, "fetch");
    }

    #[test]
    fn problems_are_kept_per_key() {
        let j = Journal::new();
        j.transition(Area::Ha, "peer-a", false, "sync", "a down");
        j.transition(Area::Ha, "peer-b", false, "sync", "b down");
        j.transition(Area::Ha, "peer-b", true, "sync", "b up");
        let problems = j.problems(0);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].key.as_deref(), Some("peer-a"));
    }

    #[test]
    fn transition_records_changes_only() {
        let j = Journal::new();
        j.transition(Area::Upstream, "1.1.1.1", true, "health", "");
        j.transition(Area::Upstream, "1.1.1.1", true, "health", "");
        assert!(j.snapshot(None, 0, 10).is_empty());
        j.transition(Area::Upstream, "1.1.1.1", false, "health", "down");
        j.transition(Area::Upstream, "1.1.1.1", false, "health", "down");
        j.transition(Area::Upstream, "1.1.1.1", true, "health", "up");
        let all = j.snapshot(None, 0, 10);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].outcome, Outcome::Ok);
    }

    #[test]
    fn resolve_keys_closes_removed_subjects() {
        let j = Journal::new();
        j.transition(Area::Home, "check:a", false, "check", "a down");
        j.transition(Area::Home, "check:b", false, "check", "b down");
        j.resolve_keys(Area::Home, |k| k == "check:a", "entry removed");
        let problems = j.problems(0);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].key.as_deref(), Some("check:b"));
        // Re-added and failing again is recorded.
        j.transition(Area::Home, "check:a", false, "check", "a down");
        assert_eq!(j.problems(0).len(), 2);
    }

    #[test]
    fn acknowledge_clears_problem() {
        let j = Journal::new();
        ev(&j, 1_000, "render", Outcome::Warn, "boom");
        j.transition(Area::Home, "check:a", false, "check", "a down");
        assert!(!j.acknowledge(Area::Ha, "other", None, "admin"));
        assert!(j.acknowledge(Area::Ha, "render", None, "admin"));
        assert!(j.acknowledge(Area::Home, "check", Some("check:a"), "admin"));
        assert!(j.problems(0).is_empty());
        // Wieder fehlerhaft: erscheint erneut.
        j.transition(Area::Home, "check:a", false, "check", "a down");
        assert_eq!(j.problems(0).len(), 1);
    }

    #[test]
    fn forced_events_pass_the_flood_cap() {
        let j = Journal::new();
        for i in 0..40u64 {
            ev(&j, 1_000_000 + i, &format!("a{i}"), Outcome::Info, "");
        }
        let mut e = entry(Area::Ha, "sync", Outcome::Ok).key("peer").force();
        e.event.at_ms = 1_000_100;
        e.record_in(&j);
        assert!(j.snapshot(None, 0, 1000).iter().any(|e| e.action == "sync"));
    }

    #[test]
    fn roll_writes_collapse_count_before_drop_summary() {
        let j = Journal::new();
        for i in 0..35u64 {
            ev(&j, 1_000_000 + i, &format!("a{i}"), Outcome::Info, "");
        }
        // Repeats of the newest stored event collapse.
        ev(&j, 1_000_100, "a29", Outcome::Info, "");
        let mut out = Vec::new();
        {
            let mut areas = lock(&j.areas);
            let state = areas.get_mut(&Area::Ha).unwrap();
            roll_window(state, Area::Ha, 1_000_000 + 61_000, &mut out);
        }
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].action, "a29");
        assert_eq!(out[0].count, 2);
        assert_eq!(out[1].action, "journal.dropped");
    }

    #[test]
    fn backward_clock_jump_rolls_window() {
        let j = Journal::new();
        for i in 0..30u64 {
            ev(&j, 5_000_000 + i, &format!("a{i}"), Outcome::Info, "");
        }
        ev(&j, 1_000_000, "after-jump", Outcome::Info, "");
        assert!(
            j.snapshot(None, 0, 1000)
                .iter()
                .any(|e| e.action == "after-jump")
        );
    }

    #[test]
    fn dropped_summary_is_no_problem() {
        let j = Journal::new();
        for i in 0..40u64 {
            ev(&j, 1_000_000 + i, &format!("a{i}"), Outcome::Info, "");
        }
        ev(&j, 1_000_000 + 61_000, "later", Outcome::Info, "");
        assert!(j.problems(0).is_empty());
    }

    #[test]
    fn reload_seeds_transition_state() {
        let dir = tempfile::tempdir().unwrap();
        let now = now_ms();
        let failed = Event {
            at_ms: now - 5_000,
            area: Area::Ha,
            action: "sync".into(),
            outcome: Outcome::Fail,
            duration_ms: None,
            detail: Some("down".into()),
            key: Some("sync:b".into()),
            count: 1,
            last_ms: None,
        };
        fs::write(
            dir.path()
                .join(format!("{FILE_PREFIX}{}{FILE_SUFFIX}", hour_key(now))),
            serde_json::to_string(&failed).unwrap(),
        )
        .unwrap();
        let j = Journal::new();
        j.load(dir.path(), now - 86_400_000);
        assert_eq!(j.problems(0).len(), 1);
        j.transition(Area::Ha, "sync:b", true, "sync", "up");
        assert!(j.problems(0).is_empty());
    }

    #[test]
    fn detail_is_clipped_on_char_boundary() {
        let text = "ä".repeat(MAX_DETAIL);
        let clipped = clip(text);
        assert!(clipped.len() <= MAX_DETAIL + '…'.len_utf8());
    }

    #[test]
    fn reload_restores_rings_and_merges_collapsed() {
        let dir = tempfile::tempdir().unwrap();
        let now = now_ms();
        let first = Event {
            at_ms: now - 5_000,
            area: Area::Home,
            action: "check".into(),
            outcome: Outcome::Fail,
            duration_ms: None,
            detail: Some("nas".into()),
            key: None,
            count: 1,
            last_ms: None,
        };
        let mut merged = first.clone();
        merged.count = 4;
        merged.last_ms = Some(now - 1_000);
        let old = Event {
            at_ms: now - 90_000_000,
            ..first.clone()
        };
        let lines = [&old, &first, &merged]
            .iter()
            .map(|e| serde_json::to_string(e).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(
            dir.path()
                .join(format!("{FILE_PREFIX}{}{FILE_SUFFIX}", hour_key(now))),
            lines,
        )
        .unwrap();
        let j = Journal::new();
        j.load(dir.path(), now - 86_400_000);
        let all = j.snapshot(None, 0, 10);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].count, 4);
    }

    #[test]
    fn area_round_trip() {
        for area in Area::ALL {
            assert_eq!(Area::parse(area.as_str()), Some(area));
            let json = serde_json::to_string(&area).unwrap();
            assert_eq!(json, format!("\"{}\"", area.as_str()));
        }
    }
}
