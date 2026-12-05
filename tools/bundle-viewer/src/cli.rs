// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Kommandozeile: `--report <zip> [--out <datei>]` ohne Fenster.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::bundle::Bundle;
use crate::{report, rules};

pub const USAGE: &str = "Aufruf: justdns-bundle-viewer.exe [paket.zip]\n       justdns-bundle-viewer.exe --report <paket.zip> [--out <datei>]\n";

/// Textbericht für eine ZIP-Datei.
pub fn report_for_path(path: &Path) -> Result<String, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::panic::catch_unwind(|| {
        Bundle::from_zip_bytes(&name, &bytes).map(|b| {
            let f = rules::run_all(&b);
            report::full_report(&b, &f)
        })
    })
    .map_err(|_| format!("{name}: Paket konnte nicht ausgewertet werden (interner Fehler)"))?
}

/// None = kein CLI-Modus, Fenster öffnen. Sonst Exit-Code.
pub fn run(args: &[OsString]) -> Option<i32> {
    let has = |f: &str| args.iter().any(|a| a == f);
    if has("--help") || has("-h") || has("/?") {
        console_out(USAGE, false);
        return Some(0);
    }
    if !has("--report") {
        return None;
    }
    let value = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .and_then(|i| args.get(i + 1))
            .filter(|v| !v.to_string_lossy().starts_with("--"))
            .map(PathBuf::from)
    };
    let Some(zip) = value("--report") else {
        console_out(
            &format!("--report braucht einen Pfad zur ZIP-Datei.\n{USAGE}"),
            true,
        );
        return Some(2);
    };
    let text = match report_for_path(&zip) {
        Ok(t) => t,
        Err(e) => {
            console_out(&format!("Fehler: {e}\n"), true);
            return Some(1);
        }
    };
    if let Some(out) = value("--out") {
        if let Err(e) = std::fs::write(&out, text.as_bytes()) {
            console_out(&format!("Fehler: {}: {e}\n", out.display()), true);
            return Some(1);
        }
    } else if has("--out") {
        console_out(&format!("--out braucht einen Dateinamen.\n{USAGE}"), true);
        return Some(2);
    }
    console_out(&text, false);
    Some(0)
}

/// Ausgabe auf stdout/stderr; bei GUI-Subsystem vorher an die Konsole des Aufrufers hängen.
fn console_out(text: &str, err: bool) {
    attach_parent_console(err);
    let _ = if err {
        std::io::stderr().write_all(text.as_bytes())
    } else {
        let mut o = std::io::stdout();
        o.write_all(text.as_bytes()).and_then(|()| o.flush())
    };
}

#[cfg(windows)]
fn attach_parent_console(err: bool) {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    };
    let which = if err {
        STD_ERROR_HANDLE
    } else {
        STD_OUTPUT_HANDLE
    };
    // SAFETY: reine Win32-Abfragen ohne Zeiger-Argumente.
    unsafe {
        let h = GetStdHandle(which);
        // Umgeleitet (Pipe/Datei): Handle schon gültig
        if !h.is_null() && h != INVALID_HANDLE_VALUE {
            return;
        }
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console(_err: bool) {}
