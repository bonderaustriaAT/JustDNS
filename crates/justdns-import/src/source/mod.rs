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
