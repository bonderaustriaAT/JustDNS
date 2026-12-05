// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Keeps the log folder bounded: age limit, count limits, total size cap.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug)]
pub struct Rules {
    /// Rolling files older than this are removed.
    pub max_age: Duration,
    /// Cap for all managed files together.
    pub max_total_bytes: u64,
    pub keep_startup: usize,
    pub keep_crash: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            max_age: Duration::from_secs(24 * 3600),
            max_total_bytes: 100 * 1024 * 1024,
            keep_startup: 10,
            keep_crash: 5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `justdns.*.log` from the tracing file sink.
    Log,
    /// `journal-*.jsonl`.
    Journal,
    Startup,
    Crash,
}

pub fn classify(name: &str) -> Option<Kind> {
    if name.starts_with("justdns.") && name.ends_with(".log") {
        Some(Kind::Log)
    } else if name.starts_with(crate::FILE_PREFIX) && name.ends_with(crate::FILE_SUFFIX) {
        Some(Kind::Journal)
    } else if name.starts_with("startup-") && name.ends_with(".json") {
        Some(Kind::Startup)
    } else if name.starts_with("crash-") && name.ends_with(".txt") {
        Some(Kind::Crash)
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub struct ManagedFile {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub modified: SystemTime,
}

/// All managed files in `dir`, oldest first.
pub fn list(dir: &Path) -> Vec<ManagedFile> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<ManagedFile> = read
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_string();
            let kind = classify(&name)?;
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            Some(ManagedFile {
                path: entry.path(),
                name,
                kind,
                size: meta.len(),
                modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            })
        })
        .collect();
    files.sort_by(|a, b| {
        a.modified
            .cmp(&b.modified)
            .then_with(|| a.name.cmp(&b.name))
    });
    files
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub removed: usize,
    pub freed: u64,
}

pub fn prune(dir: &Path, rules: &Rules, now: SystemTime) -> Report {
    let mut report = Report::default();
    let mut files = list(dir);
    let remove = |file: &ManagedFile, report: &mut Report| {
        if fs::remove_file(&file.path).is_ok() {
            report.removed += 1;
            report.freed += file.size;
            true
        } else {
            false
        }
    };

    // Newest of each rolling kind is being written: never removed.
    let newest = |files: &[ManagedFile], kind: Kind| {
        files
            .iter()
            .rev()
            .find(|f| f.kind == kind)
            .map(|f| f.path.clone())
    };
    let protected: Vec<PathBuf> = [Kind::Log, Kind::Journal]
        .into_iter()
        .filter_map(|k| newest(&files, k))
        .collect();

    files.retain(|file| {
        let rolling = matches!(file.kind, Kind::Log | Kind::Journal);
        let old = now.duration_since(file.modified).unwrap_or_default() > rules.max_age;
        if rolling && old && !protected.contains(&file.path) {
            !remove(file, &mut report)
        } else {
            true
        }
    });

    for (kind, keep) in [
        (Kind::Startup, rules.keep_startup),
        (Kind::Crash, rules.keep_crash),
    ] {
        let mut of_kind: Vec<&ManagedFile> = files.iter().filter(|f| f.kind == kind).collect();
        of_kind.sort_by(|a, b| b.name.cmp(&a.name));
        let gone: Vec<PathBuf> = of_kind
            .into_iter()
            .skip(keep)
            .filter_map(|f| {
                let mut r = Report::default();
                remove(f, &mut r).then(|| {
                    report.removed += r.removed;
                    report.freed += r.freed;
                    f.path.clone()
                })
            })
            .collect();
        files.retain(|f| !gone.contains(&f.path));
    }

    let mut total: u64 = files.iter().map(|f| f.size).sum();
    let mut index = 0;
    while total > rules.max_total_bytes && index < files.len() {
        let file = &files[index];
        let rolling = matches!(file.kind, Kind::Log | Kind::Journal);
        if rolling && !protected.contains(&file.path) && remove(file, &mut report) {
            total = total.saturating_sub(file.size);
        }
        index += 1;
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    fn touch(dir: &Path, name: &str, bytes: usize, age: Duration) {
        let path = dir.join(name);
        fs::write(&path, vec![b'x'; bytes]).unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    const H: u64 = 3600;

    #[test]
    fn removes_rolling_files_older_than_max_age() {
        let dir = tempfile::tempdir().unwrap();
        touch(
            dir.path(),
            "justdns.2026-12-01.log",
            10,
            Duration::from_secs(30 * H),
        );
        touch(
            dir.path(),
            "justdns.2026-12-05-10.log",
            10,
            Duration::from_secs(2 * H),
        );
        touch(
            dir.path(),
            "journal-2026120410.jsonl",
            10,
            Duration::from_secs(25 * H),
        );
        touch(
            dir.path(),
            "journal-2026120510.jsonl",
            10,
            Duration::from_secs(H),
        );
        touch(dir.path(), ".running", 1, Duration::from_secs(40 * H));
        let report = prune(dir.path(), &Rules::default(), SystemTime::now());
        assert_eq!(report.removed, 2);
        assert_eq!(
            names(dir.path()),
            [
                ".running",
                "journal-2026120510.jsonl",
                "justdns.2026-12-05-10.log"
            ]
        );
    }

    #[test]
    fn keeps_current_file_even_when_old() {
        let dir = tempfile::tempdir().unwrap();
        touch(
            dir.path(),
            "justdns.2026-12-01.log",
            10,
            Duration::from_secs(30 * H),
        );
        prune(dir.path(), &Rules::default(), SystemTime::now());
        assert_eq!(names(dir.path()), ["justdns.2026-12-01.log"]);
    }

    #[test]
    fn keeps_newest_startup_and_crash_reports() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..12 {
            touch(
                dir.path(),
                &format!("startup-2026120{i:02}.json"),
                1,
                Duration::from_secs(100 * H),
            );
        }
        for i in 0..7 {
            touch(
                dir.path(),
                &format!("crash-2026120{i:02}.txt"),
                1,
                Duration::from_secs(100 * H),
            );
        }
        prune(dir.path(), &Rules::default(), SystemTime::now());
        let left = names(dir.path());
        assert_eq!(
            left.iter().filter(|n| n.starts_with("startup-")).count(),
            10
        );
        assert_eq!(left.iter().filter(|n| n.starts_with("crash-")).count(), 5);
        assert!(!left.contains(&"startup-202612000.json".to_string()));
    }

    #[test]
    fn size_cap_removes_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        touch(
            dir.path(),
            "justdns.2026-12-05-01.log",
            400,
            Duration::from_secs(5 * H),
        );
        touch(
            dir.path(),
            "justdns.2026-12-05-02.log",
            400,
            Duration::from_secs(4 * H),
        );
        touch(
            dir.path(),
            "justdns.2026-12-05-03.log",
            400,
            Duration::from_secs(3 * H),
        );
        touch(
            dir.path(),
            "journal-2026120503.jsonl",
            100,
            Duration::from_secs(3 * H),
        );
        let rules = Rules {
            max_total_bytes: 600,
            ..Rules::default()
        };
        prune(dir.path(), &rules, SystemTime::now());
        assert_eq!(
            names(dir.path()),
            ["journal-2026120503.jsonl", "justdns.2026-12-05-03.log"]
        );
    }
}
