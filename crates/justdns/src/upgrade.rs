// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Startup guards that keep an update or a rollback from damaging the data
//! volume: the data format marker and the missing master key check.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// On-disk data format this binary reads and writes. Bump when a change makes
/// files unreadable for older releases.
pub const DATA_FORMAT: u32 = 1;

/// Marker file name inside the data dir.
pub const FORMAT_FILE: &str = ".justdns-format";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormatMarker {
    pub format: u32,
    #[serde(default)]
    pub written_by: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FormatDecision {
    /// Known or legacy data: write the current marker.
    Write,
    /// Written by a newer release: refuse to start.
    Refuse { format: u32, written_by: String },
}

/// `None` = no marker yet (legacy data or fresh install).
pub fn decide_format(existing: Option<&FormatMarker>, current: u32) -> FormatDecision {
    match existing {
        Some(marker) if marker.format > current => FormatDecision::Refuse {
            format: marker.format,
            written_by: marker.written_by.clone(),
        },
        _ => FormatDecision::Write,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UpgradeError {
    #[error(
        "data written by newer JustDNS {written_by} (format {format}, this build reads {DATA_FORMAT}); update again or restore the pre-update backup"
    )]
    NewerFormat { format: u32, written_by: String },
    #[error("format marker {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("format marker {path} is not valid: {source}")]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error(
        "master.key missing at {key}, but {sealed} is sealed with it; restore it from backup or the old /keys volume"
    )]
    MissingKey { key: PathBuf, sealed: PathBuf },
}

/// Check the marker in `data_dir` and refresh it. Runs before any store opens.
pub fn check_data_format(data_dir: &Path, version: &str) -> Result<(), UpgradeError> {
    let path = data_dir.join(FORMAT_FILE);
    let io_err = |source| UpgradeError::Io {
        path: path.clone(),
        source,
    };
    let existing =
        match fs::read(&path) {
            Ok(bytes) => Some(serde_json::from_slice::<FormatMarker>(&bytes).map_err(
                |source| UpgradeError::Parse {
                    path: path.clone(),
                    source,
                },
            )?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(io_err(error)),
        };
    match decide_format(existing.as_ref(), DATA_FORMAT) {
        FormatDecision::Refuse { format, written_by } => {
            Err(UpgradeError::NewerFormat { format, written_by })
        }
        FormatDecision::Write => {
            let marker = FormatMarker {
                format: DATA_FORMAT,
                written_by: version.to_owned(),
            };
            if existing.as_ref() == Some(&marker) {
                return Ok(());
            }
            fs::create_dir_all(data_dir).map_err(io_err)?;
            let json = serde_json::to_vec(&marker).expect("marker serializes");
            let tmp = data_dir.join(format!("{FORMAT_FILE}.tmp"));
            fs::write(&tmp, json).map_err(io_err)?;
            fs::rename(&tmp, &path).map_err(io_err)
        }
    }
}

/// Refuse to mint a new master key when sealed files already exist: a new key
/// cannot open them, and the next save would overwrite them.
pub fn check_key_present(key_path: &Path, sealed_candidates: &[&Path]) -> Result<(), UpgradeError> {
    if key_path.exists() {
        return Ok(());
    }
    for candidate in sealed_candidates {
        if file_is_sealed(candidate) {
            return Err(UpgradeError::MissingKey {
                key: key_path.to_path_buf(),
                sealed: candidate.to_path_buf(),
            });
        }
    }
    Ok(())
}

fn file_is_sealed(path: &Path) -> bool {
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut head = Vec::with_capacity(16);
    if file.take(16).read_to_end(&mut head).is_err() {
        return false;
    }
    justdns_secret::is_sealed(&head)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(format: u32) -> FormatMarker {
        FormatMarker {
            format,
            written_by: format!("v0.{format}.0"),
        }
    }

    #[test]
    fn missing_marker_is_legacy_and_written() {
        assert_eq!(decide_format(None, 1), FormatDecision::Write);
    }

    #[test]
    fn same_or_older_marker_is_refreshed() {
        assert_eq!(decide_format(Some(&marker(1)), 1), FormatDecision::Write);
        assert_eq!(decide_format(Some(&marker(0)), 1), FormatDecision::Write);
    }

    #[test]
    fn newer_marker_refuses() {
        assert_eq!(
            decide_format(Some(&marker(2)), 1),
            FormatDecision::Refuse {
                format: 2,
                written_by: "v0.2.0".into()
            }
        );
    }

    #[test]
    fn marker_file_roundtrip_and_refusal() {
        let dir = tempfile::tempdir().unwrap();
        check_data_format(dir.path(), "v1.0.0").unwrap();
        let raw = fs::read_to_string(dir.path().join(FORMAT_FILE)).unwrap();
        assert!(raw.contains("\"writtenBy\":\"v1.0.0\""), "{raw}");

        fs::write(
            dir.path().join(FORMAT_FILE),
            r#"{"format":99,"writtenBy":"v9.0.0"}"#,
        )
        .unwrap();
        let error = check_data_format(dir.path(), "v1.0.0").unwrap_err();
        assert!(error.to_string().contains("v9.0.0"));
    }

    #[test]
    fn missing_key_against_sealed_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("master.key");
        let config = dir.path().join("config.json");
        let auth = dir.path().join("auth.json");

        // Fresh install: nothing exists.
        check_key_present(&key, &[&config, &auth]).unwrap();

        // Plaintext legacy file: fine, it is sealed on next save.
        fs::write(&config, b"{}").unwrap();
        check_key_present(&key, &[&config, &auth]).unwrap();

        let sealed = justdns_secret::Sealer::ephemeral().seal("auth-v1", b"x");
        fs::write(&auth, sealed).unwrap();
        assert!(matches!(
            check_key_present(&key, &[&config, &auth]),
            Err(UpgradeError::MissingKey { .. })
        ));

        fs::write(&key, [0u8; 32]).unwrap();
        check_key_present(&key, &[&config, &auth]).unwrap();
    }
}
