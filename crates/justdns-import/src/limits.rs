// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Obergrenzen gegen eine Quelle, die zu viel oder zu grosses liefert.

/// Hoechstzahl uebernommener Abos.
pub const MAX_SUBSCRIPTIONS: usize = 500;
/// Hoechstzahl uebernommener Block- oder Allowzeilen, je Bereich.
pub const MAX_RULES: usize = 250_000;
/// Hoechstzahl uebernommener Geraete.
pub const MAX_DEVICES: usize = 2_000;
/// Hoechstzahl Eintraege in der Liste der nicht uebernommenen Posten.
pub const MAX_SKIPPED: usize = 5_000;
/// Hoechstzahl benannter Posten je nur gezaehltem Bereich.
pub const MAX_NOTE_ITEMS: usize = 50;
/// Hoechstlaenge eines Namens.
pub const MAX_NAME: usize = 128;
/// Hoechstlaenge einer Abo-URL.
pub const MAX_URL: usize = 2_048;
/// Hoechstlaenge einer Geraeteadresse.
pub const MAX_TARGET: usize = 64;
/// Hoechstlaenge eines Rohwerts in der Liste der nicht uebernommenen Posten.
pub const MAX_RAW: usize = 256;
/// Hoechstgroesse einer hochgeladenen Datei (Teleporter, YAML, gravity.db).
/// Derselbe Wert gilt in der Web-Schicht und fuer den entpackten Inhalt eines
/// Archivs, damit der Spitzenbedarf je Anfrage berechenbar bleibt.
pub const MAX_UPLOAD_BYTES: u64 = 64 * 1024 * 1024;
/// Hoechstgroesse einer einzelnen Datei im Teleporter-Archiv.
pub const MAX_ARCHIVE_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
/// Hoechstzahl Eintraege in einem Teleporter-Archiv.
pub const MAX_ARCHIVE_ENTRIES: usize = 200;
/// Hoechstgroesse einer API-Antwort.
pub const MAX_RESPONSE_BYTES: u64 = 64 * 1024 * 1024;
/// Hoechste Verschachtelungstiefe einer YAML-Datei, in Ebenen wie in Spalten
/// der Einrueckung.
pub const MAX_YAML_DEPTH: usize = 64;
/// Hoechstzahl Anker in einer YAML-Datei.
pub const MAX_YAML_ANCHORS: usize = 32;
/// Hoechstzahl Alias-Verweise in einer YAML-Datei. Eine Alias-Bombe baut aus
/// wenigen Ankern exponentiell viele Knoten, darum eine knappe Grenze: eine
/// echte `AdGuardHome.yaml` fuehrt keinen einzigen Verweis.
pub const MAX_YAML_ALIASES: usize = 64;
