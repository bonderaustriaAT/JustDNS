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
    /// Die Version, die vorher auf diesen Daten lief. Steht nach einem Update
    /// im Support-Paket und sagt, von wo gesprungen wurde — bei einem großen
    /// Sprung ist genau das die erste Frage. Fehlt bei einer Erstinstallation
    /// und in Markern älterer Releases.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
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
    #[error(
        "format marker {path} is not valid: {source}. It says which release wrote this \
         data; if you are sure no newer release did, delete the file and start again"
    )]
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
            // Die vorige Version festhalten, aber nur wenn sie eine andere war:
            // ein Neustart derselben Version darf die Herkunft nicht wegwischen.
            let previous = match existing.as_ref() {
                Some(old) if old.written_by.is_empty() => None,
                Some(old) if old.written_by != version => Some(old.written_by.clone()),
                Some(old) => old.previous.clone(),
                None => None,
            };
            let marker = FormatMarker {
                format: DATA_FORMAT,
                written_by: version.to_owned(),
                previous,
            };
            if existing.as_ref() == Some(&marker) {
                return Ok(());
            }
            fs::create_dir_all(data_dir).map_err(io_err)?;
            let json = serde_json::to_vec(&marker).expect("marker serializes");
            // Eigener Name je Prozess: der Updater kann alten und neuen Container
            // kurz gleichzeitig laufen lassen, und ein gemeinsamer .tmp liesse den
            // Verlierer in einen halb geschriebenen Marker hineinbenennen.
            let tmp = data_dir.join(format!("{FORMAT_FILE}.{}.tmp", std::process::id()));
            // Erst auf die Platte, dann umbenennen: nach einem Stromausfall ist der
            // Marker entweder der alte oder der neue, nie ein Rest von beidem. Ein
            // kaputter Marker verweigert den Start, das darf kein Zufall sein.
            let file = fs::File::create(&tmp).map_err(io_err)?;
            {
                use std::io::Write;
                let mut file = &file;
                file.write_all(&json).map_err(io_err)?;
                file.flush().map_err(io_err)?;
            }
            file.sync_all().map_err(io_err)?;
            drop(file);
            fs::rename(&tmp, &path).map_err(io_err)?;
            // Das Verzeichnis selbst, damit der Name das Umbenennen ueberlebt.
            // Auf Windows gibt es dafuer kein Handle; dort faellt es weg.
            #[cfg(unix)]
            if let Ok(dir) = fs::File::open(data_dir) {
                let _ = dir.sync_all();
            }
            Ok(())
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
            previous: None,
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

        // Ein Update: die vorige Version bleibt als Herkunft stehen, ein
        // Neustart derselben Version aendert daran nichts.
        check_data_format(dir.path(), "v2.0.0").unwrap();
        let marker: FormatMarker =
            serde_json::from_str(&fs::read_to_string(dir.path().join(FORMAT_FILE)).unwrap())
                .unwrap();
        assert_eq!(marker.previous.as_deref(), Some("v1.0.0"));
        check_data_format(dir.path(), "v2.0.0").unwrap();
        let marker: FormatMarker =
            serde_json::from_str(&fs::read_to_string(dir.path().join(FORMAT_FILE)).unwrap())
                .unwrap();
        assert_eq!(marker.previous.as_deref(), Some("v1.0.0"));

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
