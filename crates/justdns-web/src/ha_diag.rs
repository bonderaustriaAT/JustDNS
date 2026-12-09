// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! HA-Abgleich: Verlauf in 15-min-Slots, Ereignisse, Live-Werte je Peer,
//! Ausfallprobe. Datei `<data>/ha-history.json`, ohne Geheimnisse.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::ha::HelloUpdater;

pub const SLOT_MS: u64 = 15 * 60 * 1000;
const KEEP_MS: u64 = 7 * 24 * 60 * 60 * 1000;
const MAX_EVENTS: usize = 300;
/// Ab hier gilt die Uhr als abweichend.
const SAVE_EVERY_MS: u64 = 60_000;

pub const SKEW_WARN_MS: i64 = 5_000;
const FILE: &str = "ha-history.json";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    pub start_ms: u64,
    pub ok: u32,
    pub fail: u32,
    /// Längster Abgleich im Slot.
    pub max_ms: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub at_ms: u64,
    pub node_id: String,
    /// syncFailed, syncRestored, versionChanged, clockSkew, nodeAdded,
    /// nodeRemoved, drillStarted, drillEnded
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_ms: Option<i64>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    #[serde(default)]
    slots: BTreeMap<String, Vec<Slot>>,
    #[serde(default)]
    events: VecDeque<Event>,
    #[serde(default)]
    versions: BTreeMap<String, String>,
    #[serde(default)]
    failing_since: BTreeMap<String, u64>,
}

/// Prüfsumme eines Konfigurationsbereichs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checksum {
    pub hash: String,
    pub count: usize,
}

/// Live-Werte eines Peers aus dem letzten Abgleich.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerLive {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock_skew_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updater: Option<HelloUpdater>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub checksums: BTreeMap<String, Checksum>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failing_since_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draining_until_ms: Option<u64>,
    /// Nur für `/api/cluster/health`.
    #[serde(skip)]
    pub health: Option<crate::node_health::NodeHealth>,
}

/// Ergebnis eines erfolgreichen Abgleichs.
#[derive(Default)]
pub struct Observation {
    pub version: String,
    pub clock_skew_ms: Option<i64>,
    /// Messunsicherheit der Uhr-Abweichung (halbe Laufzeit).
    pub skew_slack_ms: u64,
    pub started_ms: Option<u64>,
    pub updater: Option<HelloUpdater>,
    pub checksums: BTreeMap<String, Checksum>,
    pub draining_until_ms: Option<u64>,
    pub health: Option<Box<crate::node_health::NodeHealth>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drill {
    pub node_id: String,
    pub started_ms: u64,
    pub until_ms: u64,
    /// Vorzeitig beendet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped_ms: Option<u64>,
    #[serde(skip)]
    pub end_logged: bool,
}

impl Drill {
    pub fn end_ms(&self) -> u64 {
        self.stopped_ms.unwrap_or(self.until_ms).min(self.until_ms)
    }

    pub fn active(&self, now: u64) -> bool {
        self.stopped_ms.is_none() && now < self.until_ms
    }
}

pub struct HaDiag {
    path: Option<PathBuf>,
    stored: Mutex<Stored>,
    live: Mutex<BTreeMap<String, PeerLive>>,
    drill: Mutex<Option<Drill>>,
    /// Eigene Probe (von einem Peer ausgelöst), Ende noch nicht geloggt.
    drained_until: Mutex<Option<u64>>,
    last_save_ms: Mutex<u64>,
}

impl HaDiag {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE);
        let mut stored: Stored = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::warn!(%error, "ha-history.json unreadable, starting empty");
                Stored::default()
            }),
            Err(_) => Stored::default(),
        };
        // Ausfallmarken gelten nur ab Start
        stored.failing_since.clear();
        Self {
            path: Some(path),
            stored: Mutex::new(stored),
            live: Mutex::new(BTreeMap::new()),
            drill: Mutex::new(None),
            drained_until: Mutex::new(None),
            last_save_ms: Mutex::new(0),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            path: None,
            stored: Mutex::new(Stored::default()),
            live: Mutex::new(BTreeMap::new()),
            drill: Mutex::new(None),
            drained_until: Mutex::new(None),
            last_save_ms: Mutex::new(0),
        }
    }

    /// Ergebnis eines Abgleichs mit `peer` verbuchen.
    pub fn record(
        &self,
        peer: &str,
        outcome: Result<Observation, &str>,
        duration_ms: u64,
        now: u64,
    ) {
        let mut stored = self.stored.lock().expect("ha diag not poisoned");
        let mut dirty = false;
        let start = now - now % SLOT_MS;
        let slots = stored.slots.entry(peer.to_owned()).or_default();
        // Uhr zurückgestellt: kein Slot vor dem letzten
        if slots.last().is_none_or(|slot| slot.start_ms < start) {
            slots.push(Slot {
                start_ms: start,
                ..Slot::default()
            });
            dirty = true;
        }
        let mut scratch = Slot::default();
        let slot = match slots.last_mut() {
            Some(slot) if slot.start_ms == start => slot,
            _ => &mut scratch,
        };
        let mut live = self.live.lock().expect("ha diag not poisoned");
        let entry = live.entry(peer.to_owned()).or_default();
        entry.duration_ms = Some(duration_ms);
        match outcome {
            Ok(obs) => {
                slot.ok += 1;
                slot.max_ms = slot
                    .max_ms
                    .max(u32::try_from(duration_ms).unwrap_or(u32::MAX));
                if let Some(since) = stored.failing_since.remove(peer) {
                    push_event(
                        &mut stored.events,
                        now,
                        peer,
                        "syncRestored",
                        String::new(),
                        Some(now.saturating_sub(since) as i64),
                    );
                    dirty = true;
                }
                if !obs.version.is_empty() {
                    let previous = stored.versions.insert(peer.to_owned(), obs.version.clone());
                    let first = previous.is_none();
                    if let Some(previous) = previous.filter(|prev| *prev != obs.version) {
                        push_event(
                            &mut stored.events,
                            now,
                            peer,
                            "versionChanged",
                            format!("{previous} > {}", obs.version),
                            None,
                        );
                        dirty = true;
                    } else if first {
                        dirty = true;
                    }
                }
                let was_skewed = entry
                    .clock_skew_ms
                    .is_some_and(|skew| skew.abs() >= SKEW_WARN_MS);
                if let Some(skew) = obs.clock_skew_ms {
                    let sure = skew.abs().saturating_sub(obs.skew_slack_ms as i64);
                    if sure >= SKEW_WARN_MS && !was_skewed {
                        push_event(
                            &mut stored.events,
                            now,
                            peer,
                            "clockSkew",
                            String::new(),
                            Some(skew),
                        );
                        dirty = true;
                    }
                }
                entry.clock_skew_ms = obs.clock_skew_ms;
                entry.started_ms = obs.started_ms;
                entry.updater = obs.updater;
                entry.checksums = obs.checksums;
                entry.draining_until_ms = obs.draining_until_ms;
                entry.health = obs.health.map(|h| *h);
                entry.failing_since_ms = None;
            }
            Err(error) => {
                slot.fail += 1;
                if !stored.failing_since.contains_key(peer) {
                    stored.failing_since.insert(peer.to_owned(), now);
                    push_event(
                        &mut stored.events,
                        now,
                        peer,
                        "syncFailed",
                        error.chars().take(200).collect(),
                        None,
                    );
                    dirty = true;
                }
                entry.failing_since_ms = stored.failing_since.get(peer).copied();
            }
        }
        drop(live);
        let mut last_save = self.last_save_ms.lock().expect("ha diag not poisoned");
        if dirty || now.saturating_sub(*last_save) >= SAVE_EVERY_MS {
            *last_save = now;
            prune(&mut stored, now);
            self.save(&stored);
        }
    }

    pub fn event(&self, node_id: &str, kind: &str, detail: String, value_ms: Option<i64>) {
        self.event_at(now_ms(), node_id, kind, detail, value_ms);
    }

    pub fn event_at(
        &self,
        at_ms: u64,
        node_id: &str,
        kind: &str,
        detail: String,
        value_ms: Option<i64>,
    ) {
        let mut stored = self.stored.lock().expect("ha diag not poisoned");
        push_event(&mut stored.events, at_ms, node_id, kind, detail, value_ms);
        prune(&mut stored, now_ms());
        self.save(&stored);
    }

    /// Peer entfernt: Live-Werte und Ausfallmarke weg, Verlauf läuft aus.
    pub fn forget(&self, node_id: &str) {
        self.live
            .lock()
            .expect("ha diag not poisoned")
            .remove(node_id);
        let mut stored = self.stored.lock().expect("ha diag not poisoned");
        let failing = stored.failing_since.remove(node_id).is_some();
        if stored.versions.remove(node_id).is_some() || failing {
            self.save(&stored);
        }
    }

    pub fn live(&self) -> BTreeMap<String, PeerLive> {
        let mut live = self.live.lock().expect("ha diag not poisoned").clone();
        let stored = self.stored.lock().expect("ha diag not poisoned");
        for (peer, since) in &stored.failing_since {
            live.entry(peer.clone()).or_default().failing_since_ms = Some(*since);
        }
        live
    }

    /// Slots ab `from_ms`.
    pub fn slots_since(&self, from_ms: u64) -> BTreeMap<String, Vec<Slot>> {
        let stored = self.stored.lock().expect("ha diag not poisoned");
        stored
            .slots
            .iter()
            .map(|(peer, slots)| {
                let recent = slots
                    .iter()
                    .filter(|slot| slot.start_ms + SLOT_MS > from_ms)
                    .cloned()
                    .collect();
                (peer.clone(), recent)
            })
            .collect()
    }

    /// Neueste zuerst.
    pub fn events(&self, limit: usize) -> Vec<Event> {
        let stored = self.stored.lock().expect("ha diag not poisoned");
        stored.events.iter().rev().take(limit).cloned().collect()
    }

    pub fn failing_since(&self, peer: &str) -> Option<u64> {
        self.stored
            .lock()
            .expect("ha diag not poisoned")
            .failing_since
            .get(peer)
            .copied()
    }

    pub fn drill(&self) -> Option<Drill> {
        self.drill.lock().expect("ha diag not poisoned").clone()
    }

    pub fn set_drill(&self, drill: Option<Drill>) {
        *self.drill.lock().expect("ha diag not poisoned") = drill;
    }

    /// Probe atomar lesen und ändern.
    pub fn update_drill<R>(&self, change: impl FnOnce(&mut Option<Drill>) -> R) -> R {
        change(&mut self.drill.lock().expect("ha diag not poisoned"))
    }

    /// Eigene Probe gestartet (von einem Peer).
    pub fn mark_drained(&self, until_ms: Option<u64>) {
        *self.drained_until.lock().expect("ha diag not poisoned") = until_ms;
    }

    /// Eigene Probe vorbei: Ende einmal loggen.
    pub fn settle_drained(&self, node_id: &str, draining: bool, now: u64) {
        let ended = {
            let mut drained = self.drained_until.lock().expect("ha diag not poisoned");
            match *drained {
                Some(until) if !draining => {
                    *drained = None;
                    Some(until.min(now))
                }
                _ => None,
            }
        };
        if let Some(at) = ended {
            self.event_at(at, node_id, "drillEnded", String::new(), None);
        }
    }

    fn save(&self, stored: &Stored) {
        let Some(path) = &self.path else {
            return;
        };
        let Ok(bytes) = serde_json::to_vec(stored) else {
            return;
        };
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

fn push_event(
    events: &mut VecDeque<Event>,
    at_ms: u64,
    node_id: &str,
    kind: &str,
    detail: String,
    value_ms: Option<i64>,
) {
    events.push_back(Event {
        at_ms,
        node_id: node_id.to_owned(),
        kind: kind.to_owned(),
        detail,
        value_ms,
    });
    while events.len() > MAX_EVENTS {
        events.pop_front();
    }
}

fn prune(stored: &mut Stored, now: u64) {
    let floor = now.saturating_sub(KEEP_MS);
    for slots in stored.slots.values_mut() {
        slots.retain(|slot| slot.start_ms >= floor);
    }
    stored.slots.retain(|_, slots| !slots.is_empty());
    while stored
        .events
        .front()
        .is_some_and(|event| event.at_ms < floor)
    {
        stored.events.pop_front();
    }
}

/// Bereich eines Sync-Collection-Namens.
pub fn area_of(collection: &str) -> Option<&'static str> {
    Some(match collection {
        "settings" | "portal" | "blockPage" | "cluster" | "homeLocalTls" | "webHttps" => "settings",
        "subscription" => "lists",
        "allow" | "block" | "rewrite" => "rules",
        "justport" | "justportLocalTls" => "justport",
        "zone" => "justzone",
        "device" | "alias" | "group" => "devices",
        "schedule" => "schedules",
        "user" => "users",
        "cert" | "localCa" => "certs",
        "connectFolder" | "connectHost" | "connectCredential" => "justconnect",
        "acmeSettings" | "acmeProvider" | "acmeOrder" => "justacme",
        _ => return None,
    })
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_800_000_000_000;

    fn ok(version: &str) -> Result<Observation, &'static str> {
        Ok(Observation {
            version: version.to_owned(),
            ..Observation::default()
        })
    }

    #[test]
    fn slots_count_per_quarter_hour() {
        let diag = HaDiag::in_memory();
        let base = T - T % SLOT_MS;
        diag.record("p", ok("v1"), 40, base + 1);
        diag.record("p", ok("v1"), 90, base + 2);
        diag.record("p", Err("down"), 5, base + SLOT_MS + 1);
        let slots = diag.slots_since(0);
        let slots = &slots["p"];
        assert_eq!(slots.len(), 2);
        assert_eq!((slots[0].ok, slots[0].fail, slots[0].max_ms), (2, 0, 90));
        assert_eq!((slots[1].ok, slots[1].fail), (0, 1));
    }

    #[test]
    fn outage_and_restore_log_one_event_each() {
        let diag = HaDiag::in_memory();
        diag.record("p", ok("v1"), 1, T);
        diag.record("p", Err("refused"), 1, T + 1_000);
        diag.record("p", Err("refused"), 1, T + 2_000);
        assert_eq!(diag.failing_since("p"), Some(T + 1_000));
        diag.record("p", ok("v1"), 1, T + 61_000);
        let kinds: Vec<String> = diag.events(10).into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds, ["syncRestored", "syncFailed"]);
        assert_eq!(diag.events(1)[0].value_ms, Some(60_000));
        assert_eq!(diag.failing_since("p"), None);
    }

    #[test]
    fn version_change_and_skew_are_events() {
        let diag = HaDiag::in_memory();
        diag.record("p", ok("v1"), 1, T);
        diag.record("p", ok("v2"), 1, T + 1);
        let skewed = Observation {
            version: "v2".into(),
            clock_skew_ms: Some(-9_000),
            ..Observation::default()
        };
        diag.record("p", Ok(skewed), 1, T + 2);
        let skewed = Observation {
            version: "v2".into(),
            clock_skew_ms: Some(-9_500),
            ..Observation::default()
        };
        diag.record("p", Ok(skewed), 1, T + 3);
        let events = diag.events(10);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, "clockSkew");
        assert_eq!(events[1].detail, "v1 > v2");
        assert_eq!(diag.live()["p"].clock_skew_ms, Some(-9_500));
    }

    #[test]
    fn history_persists_and_old_slots_expire() {
        let dir = std::env::temp_dir().join(format!("jd-hadiag-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let diag = HaDiag::load(&dir);
        diag.record("p", Err("x"), 1, T);
        drop(diag);
        let again = HaDiag::load(&dir);
        assert_eq!(again.failing_since("p"), None);
        assert!(again.events(10).iter().any(|e| e.kind == "syncFailed"));
        again.record("p", ok("v1"), 1, T + KEEP_MS + SLOT_MS);
        assert_eq!(again.slots_since(0)["p"].len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drill_window() {
        let drill = Drill {
            node_id: "n".into(),
            started_ms: 10,
            until_ms: 70,
            stopped_ms: None,
            end_logged: false,
        };
        assert!(drill.active(20));
        assert!(!drill.active(70));
        let stopped = Drill {
            stopped_ms: Some(30),
            ..drill
        };
        assert!(!stopped.active(20));
        assert_eq!(stopped.end_ms(), 30);
    }

    #[test]
    fn clock_step_back_keeps_slots_in_order() {
        let diag = HaDiag::in_memory();
        let base = T - T % SLOT_MS;
        diag.record("p", ok("v1"), 1, base + SLOT_MS);
        diag.record("p", ok("v1"), 1, base + 1);
        diag.record("p", ok("v1"), 1, base + SLOT_MS + 2);
        let slots = &diag.slots_since(0)["p"];
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].start_ms, base + SLOT_MS);
        assert_eq!(slots[0].ok, 2);
    }

    #[test]
    fn slow_fetch_skew_is_not_an_event() {
        let diag = HaDiag::in_memory();
        let skewed = |slack| {
            Ok(Observation {
                version: "v1".to_owned(),
                clock_skew_ms: Some(6_000),
                skew_slack_ms: slack,
                ..Observation::default()
            })
        };
        diag.record("p", skewed(5_000), 10_000, T);
        assert!(diag.events(10).iter().all(|e| e.kind != "clockSkew"));
        diag.record("q", skewed(100), 200, T);
        assert!(diag.events(10).iter().any(|e| e.kind == "clockSkew"));
    }

    #[test]
    fn drained_end_is_logged_once_at_deadline() {
        let diag = HaDiag::in_memory();
        diag.mark_drained(Some(T + 60_000));
        diag.settle_drained("me", true, T + 30_000);
        assert!(diag.events(10).is_empty());
        diag.settle_drained("me", false, T + 600_000);
        diag.settle_drained("me", false, T + 700_000);
        let ended: Vec<_> = diag
            .events(10)
            .into_iter()
            .filter(|e| e.kind == "drillEnded")
            .collect();
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].at_ms, T + 60_000);
    }
}
