// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Uebernahme bestehender Einstellungen aus Pi-hole und AdGuard Home.
//!
//! Das Crate liest nur: jede Quelle wird in das quellunabhaengige
//! [`model::Import`] uebersetzt, Posten die JustDNS nicht abbilden kann landen
//! mit Grund in [`model::Import::skipped`]. Uebernommen werden ausschliesslich
//! Blocklisten-Abos, Block- und Allowzeilen sowie benannte Geraete.
//!
//! Zugangsdaten der Quelle bleiben im Speicher des Aufrufers: sie tauchen in
//! keiner Rueckgabe, keinem Fehlertext und keinem Log dieses Crates auf.

pub mod limits;
pub mod model;
mod rules;
pub mod source;
mod sqlite;
pub mod validate;

pub use model::{
    Device, Import, ListKind, Note, SkipReason, Skipped, SkippedItem, SourceInfo, SourceKind,
    Subscription, Topic,
};

use std::time::Duration;

/// Zeitgrenze je Abruf an der Quelle.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Fehler beim Lesen einer Quelle. Haelt nie Zugangsdaten: ein Aufruf nennt
/// Status und Pfad, nie Passwort, Token oder Session.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("Quelle nicht erreichbar: {0}")]
    Unreachable(String),
    #[error("Anmeldung an der Quelle abgelehnt")]
    Unauthorized,
    #[error("{path} antwortete mit HTTP {status}")]
    Status { path: String, status: u16 },
    #[error("Antwort von {path} ist unverstaendlich")]
    Malformed { path: String },
    #[error("Datei ist unverstaendlich: {0}")]
    BadFile(String),
    #[error("Datei ist groesser als erlaubt")]
    TooLarge,
    #[error("Zieladresse der Quelle ist unbrauchbar")]
    BadEndpoint,
}

/// Basisadresse der Quelle pruefen und auf die Form `http(s)://host[:port]`
/// bringen. Nur vom Nutzer eingegebene Adressen kommen hier an.
pub(crate) fn normalise_base_url(raw: &str) -> Result<String, ImportError> {
    let url = raw.trim().trim_end_matches('/');
    if url.is_empty() || url.len() > limits::MAX_URL {
        return Err(ImportError::BadEndpoint);
    }
    if url.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err(ImportError::BadEndpoint);
    }
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .ok_or(ImportError::BadEndpoint)?;
    // Pfad, Query und Zugangsdaten gehoeren nicht in eine Basisadresse.
    if rest.is_empty() || rest.contains(['/', '?', '#', '@']) {
        return Err(ImportError::BadEndpoint);
    }
    Ok(url.to_owned())
}

/// Agent ohne Weiterleitungen: eine Quelle, die auf eine andere Adresse zeigt,
/// wird nicht verfolgt.
pub(crate) fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .max_redirects(0)
        .build();
    config.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_urls_stay_plain_hosts() {
        assert_eq!(
            normalise_base_url("http://192.168.20.180/").ok().as_deref(),
            Some("http://192.168.20.180")
        );
        assert_eq!(
            normalise_base_url("https://pihole.lan:8443")
                .ok()
                .as_deref(),
            Some("https://pihole.lan:8443")
        );
        for bad in [
            "",
            "pihole.lan",
            "file:///etc",
            "http://user:pass@pihole.lan",
            "http://pihole.lan/admin",
        ] {
            assert!(normalise_base_url(bad).is_err(), "{bad}");
        }
    }
}
