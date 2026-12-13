// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Die Quellen: Pi-hole v6 und AdGuard Home ueber ihre API, Pi-hole v5 ueber
//! Teleporter-Archiv oder `gravity.db`, AdGuard zusaetzlich ueber
//! `AdGuardHome.yaml`.

pub mod adguard;
pub mod pihole5;
pub mod pihole6;

use std::io::Read;

use crate::{ImportError, limits};

/// Vorgabe fuer ein fehlendes `enabled`, in allen Quellen gleich: ein Posten,
/// den die Quelle ohne Schalter fuehrt, gilt als eingeschaltet.
pub(crate) const fn enabled_default() -> bool {
    true
}

/// Antwort lesen, aber nie mehr als [`limits::MAX_RESPONSE_BYTES`].
pub(crate) fn read_capped(reader: impl Read, path: &str) -> Result<String, ImportError> {
    let mut text = String::new();
    reader
        .take(limits::MAX_RESPONSE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| ImportError::Malformed {
            path: path.to_owned(),
        })?;
    if text.len() as u64 > limits::MAX_RESPONSE_BYTES {
        return Err(ImportError::TooLarge);
    }
    Ok(text)
}

/// Fehler eines Zugriffs auf einen Fehler dieses Crates abbilden. Ein
/// Statuswert ausserhalb 2xx kommt bei ureq als Fehler zurueck und nicht als
/// Antwort, darum geht er hier durch dieselbe Abbildung wie ein gelesener
/// Status: eine 401 der Quelle bleibt die abgelehnte Anmeldung, ein 404 oder
/// 500 nennt Pfad und Statuswert, und nur eine wirkliche Stoerung der
/// Verbindung meldet die Quelle als nicht erreichbar.
pub(crate) fn transport_error(error: &ureq::Error, path: &str) -> ImportError {
    match error {
        ureq::Error::StatusCode(status) => check_status(*status, path)
            .err()
            .unwrap_or_else(|| ImportError::Unreachable("Verbindung abgebrochen".to_owned())),
        ureq::Error::Tls(_) => ImportError::Unreachable(CERT_TEXT.to_owned()),
        ureq::Error::Io(inner) if is_certificate_error(inner) => {
            ImportError::Unreachable(CERT_TEXT.to_owned())
        }
        ureq::Error::Io(_) => ImportError::Unreachable("Verbindung fehlgeschlagen".to_owned()),
        ureq::Error::Timeout(_) => ImportError::Unreachable("Zeitgrenze erreicht".to_owned()),
        _ => ImportError::Unreachable("Verbindung abgebrochen".to_owned()),
    }
}

/// Hinweis beim Zertifikat der Quelle: Pi-hole und AdGuard bringen im Heimnetz
/// oft ein eigenes mit, das hier niemand kennt.
const CERT_TEXT: &str = "Zertifikat der Quelle wird nicht anerkannt, Pi-hole und AdGuard bringen im Heimnetz oft ein eigenes mit; dann http:// statt https:// angeben";

/// Gescheiterter TLS-Aufbau: rustls reicht seinen Grund als `io::Error` durch.
fn is_certificate_error(error: &std::io::Error) -> bool {
    let text = error.to_string().to_lowercase();
    text.contains("certificate") || text.contains("zertifikat")
}

/// HTTP-Status auf einen Fehler ohne Zugangsdaten abbilden.
pub(crate) fn check_status(status: u16, path: &str) -> Result<(), ImportError> {
    match status {
        200..=299 => Ok(()),
        401 | 403 => Err(ImportError::Unauthorized),
        _ => Err(ImportError::Status {
            path: path.to_owned(),
            status,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_outside_two_hundred_keeps_its_meaning() {
        // ureq meldet einen Statuswert als Fehler, nicht als Antwort. Die
        // Abbildung muss darum dieselbe sein wie bei einem gelesenen Status.
        assert!(matches!(
            transport_error(&ureq::Error::StatusCode(401), "/api/auth"),
            ImportError::Unauthorized
        ));
        assert!(matches!(
            transport_error(&ureq::Error::StatusCode(403), "/api/auth"),
            ImportError::Unauthorized
        ));
        match transport_error(&ureq::Error::StatusCode(500), "/api/domains") {
            ImportError::Status { path, status } => {
                assert_eq!(path, "/api/domains");
                assert_eq!(status, 500);
            }
            other => panic!("{other:?}"),
        }
        // Eine Stoerung der Verbindung bleibt eine Stoerung der Verbindung.
        let broken = ureq::Error::Io(std::io::Error::from(std::io::ErrorKind::ConnectionRefused));
        match transport_error(&broken, "/api/auth") {
            ImportError::Unreachable(text) => assert_eq!(text, "Verbindung fehlgeschlagen"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_certificate_of_its_own_is_named() {
        // rustls reicht den gescheiterten Aufbau als io::Error durch; der Fall
        // bekommt seinen eigenen Text, jede andere Stoerung behaelt ihren.
        let refused = ureq::Error::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid peer certificate: UnknownIssuer",
        ));
        match transport_error(&refused, "/api/auth") {
            ImportError::Unreachable(text) => {
                assert!(text.contains("Zertifikat"), "{text}");
                assert!(text.contains("http://"), "{text}");
                assert!(!text.contains("/api/auth"), "{text}");
            }
            other => panic!("{other:?}"),
        }
        match transport_error(&ureq::Error::Tls("handshake"), "/api/auth") {
            ImportError::Unreachable(text) => assert!(text.contains("Zertifikat"), "{text}"),
            other => panic!("{other:?}"),
        }
    }
}
