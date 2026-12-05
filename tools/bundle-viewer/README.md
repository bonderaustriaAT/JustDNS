<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# JustDNS Bundle Viewer

Kleines Windows-Programm, das ein JustDNS Support-Paket (`.zip`, bundleFormat 1) öffnet und erklärt, was los ist:

- **Diagnose**: Regeln erkennen typische Probleme (Port belegt, HA-Beitritt mit 404, unsauberer Stopp/OOM, Upstream, Listen, TLS, Backup, Updater, hängende Hintergrund-Aufgaben, Systemlog-Zusammenfassung, Unterschiede zwischen Startberichten) samt Erklärung, Was-tun und Belegen.
- **Bereiche**: Journal je Bereich mit Ampel und Zeitleiste.
- **System**, **Systemlog** (Filter nach Level, Target, Text), **Absturzberichte**, **Audit**, **Updater-Log**, **Rohdateien**.
- **Alles als Bericht kopieren**: kompakter Textbericht zum Einfügen in Chat oder Ticket.

Fehlende oder kaputte Teile im Paket werden als "nicht im Paket" bzw. als Hinweis angezeigt.

## Bauen

Eigener Cargo-Workspace, unabhängig vom Haupt-Workspace.

```powershell
cd tools\bundle-viewer
cargo build --release
# Ergebnis: target\release\justdns-bundle-viewer.exe
```

Tests und Beispiel-Paket:

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
cargo run --example make_fixture -- beispiel.zip
```

## Benutzen

- Paket über **Paket öffnen** wählen, per Drag and Drop ins Fenster ziehen oder als Argument übergeben (`justdns-bundle-viewer.exe paket.zip`). Damit lässt sich die Exe auch per "Öffnen mit" für `.zip` nutzen.
- Ohne Fenster: `justdns-bundle-viewer.exe --report paket.zip [--out bericht.txt]` gibt denselben Textbericht wie "Alles als Bericht kopieren" auf stdout aus, mit `--out` zusätzlich in eine Datei. Exit-Code 0 = ok, 1 = Paket nicht lesbar, 2 = falsche Argumente.
- Jeder Fund, jedes Ereignis und jede Logzeile hat einen Kopieren-Knopf.

## Neue Regel

In `src/rules.rs` eine Funktion `fn(&Bundle) -> Vec<Finding>` schreiben und in `RULES` eintragen.
