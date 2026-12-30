// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Persistent script-run history: last N runs per script.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::script_runner::{HostResult, RunStatus};
use crate::store::{new_id, write_bytes_atomic, ConnectError};

const MAX_RUNS_PER_SCRIPT: usize = 25;
const MAX_OUTPUT_EXCERPT: usize = 2048;

/// One completed run of a script.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptRun {
    pub run_id: String,
    pub script_id: String,
    pub script_name: String,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    pub trigger: RunTrigger,
    pub results: Vec<RunHostResult>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunHostResult {
    pub host_id: String,
    pub hostname: String,
    pub address: String,
    pub status: RunStatus,
    pub exit_code: Option<u32>,
    pub stdout_excerpt: String,
    pub stderr_excerpt: String,
    pub duration_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunTrigger {
    Manual,
    Scheduled,
}

impl From<&HostResult> for RunHostResult {
    fn from(r: &HostResult) -> Self {
        Self {
            host_id: r.host_id.clone(),
            hostname: r.hostname.clone(),
            address: r.address.clone(),
            status: r.status,
            exit_code: r.exit_code,
            stdout_excerpt: truncate_output(&r.stdout),
            stderr_excerpt: truncate_output(&r.stderr),
            duration_ms: r.duration_ms,
        }
    }
}

fn truncate_output(s: &str) -> String {
    if s.len() <= MAX_OUTPUT_EXCERPT {
        s.to_owned()
    } else {
        format!("{}...", &s[..MAX_OUTPUT_EXCERPT])
    }
}

/// All runs, keyed by script id.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
struct RunStore(HashMap<String, Vec<ScriptRun>>);

pub struct RunHistory {
    path: PathBuf,
    data: Mutex<RunStore>,
}

impl RunHistory {
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let data = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<RunStore>(&bytes).unwrap_or_default(),
            Err(_) => RunStore::default(),
        };
        Self {
            path,
            data: Mutex::new(data),
        }
    }

    pub fn record(&self, run: ScriptRun) -> Result<(), ConnectError> {
        let mut data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        let runs = data.0.entry(run.script_id.clone()).or_default();
        runs.insert(0, run);
        runs.truncate(MAX_RUNS_PER_SCRIPT);
        self.flush(&data)
    }

    pub fn runs_for(&self, script_id: &str) -> Vec<ScriptRun> {
        let data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        data.0.get(script_id).cloned().unwrap_or_default()
    }

    pub fn run_by_id(&self, script_id: &str, run_id: &str) -> Option<ScriptRun> {
        let data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        data.0
            .get(script_id)?
            .iter()
            .find(|r| r.run_id == run_id)
            .cloned()
    }

    pub fn remove_script(&self, script_id: &str) -> Result<(), ConnectError> {
        let mut data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        data.0.remove(script_id);
        self.flush(&data)
    }

    fn flush(&self, data: &RunStore) -> Result<(), ConnectError> {
        let bytes = serde_json::to_vec_pretty(data).expect("serialises");
        write_bytes_atomic(&self.path, &bytes)
    }

    pub fn new_run(
        script_id: &str,
        script_name: &str,
        trigger: RunTrigger,
        results: &[HostResult],
    ) -> ScriptRun {
        let now = chrono::Utc::now().to_rfc3339();
        ScriptRun {
            run_id: new_id(),
            script_id: script_id.to_owned(),
            script_name: script_name.to_owned(),
            started_at: now.clone(),
            finished_at: Some(now),
            trigger,
            results: results.iter().map(RunHostResult::from).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_host_result() -> HostResult {
        HostResult {
            host_id: "h1".into(),
            hostname: "pve1".into(),
            address: "10.0.0.1".into(),
            status: RunStatus::Success,
            exit_code: Some(0),
            stdout: "ok\n".into(),
            stderr: String::new(),
            duration_ms: 123,
            learned_host_key: None,
        }
    }

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runs.json");
        let hist = RunHistory::load(&path);
        let run = RunHistory::new_run("s1", "test", RunTrigger::Manual, &[dummy_host_result()]);
        hist.record(run.clone()).unwrap();
        assert_eq!(hist.runs_for("s1").len(), 1);
        assert!(hist.run_by_id("s1", &run.run_id).is_some());
        let hist2 = RunHistory::load(&path);
        assert_eq!(hist2.runs_for("s1").len(), 1);
    }

    #[test]
    fn caps_at_max() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runs.json");
        let hist = RunHistory::load(&path);
        for _ in 0..30 {
            let run = RunHistory::new_run("s1", "test", RunTrigger::Manual, &[]);
            hist.record(run).unwrap();
        }
        assert_eq!(hist.runs_for("s1").len(), MAX_RUNS_PER_SCRIPT);
    }

    #[test]
    fn remove_script_cleans() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runs.json");
        let hist = RunHistory::load(&path);
        let run = RunHistory::new_run("s1", "test", RunTrigger::Manual, &[]);
        hist.record(run).unwrap();
        hist.remove_script("s1").unwrap();
        assert!(hist.runs_for("s1").is_empty());
    }
}
