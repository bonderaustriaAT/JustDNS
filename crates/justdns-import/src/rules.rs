// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Regelzeilen der Quelle in Domainnamen uebersetzen. Geparst wird mit den
//! bestehenden Funktionen aus `justdns-filter`, hier kommt nur die Zuordnung
//! der Gruende dazu.

use justdns_filter::{parse_allow_rule, parse_rule};

use crate::limits;
use crate::model::{Import, SkipReason, SkippedItem};

/// Blockzeile uebernehmen oder mit Grund vermerken.
pub(crate) fn push_block(import: &mut Import, line: &str) {
    if import.block.len() >= limits::MAX_RULES {
        skip(
            import,
            SkippedItem::BlockRule,
            line,
            SkipReason::LimitReached,
        );
        return;
    }
    match parse_rule(line) {
        Some(domain) => import.block.push(domain),
        None => skip(import, SkippedItem::BlockRule, line, reason_for(line)),
    }
}

/// Allowzeile uebernehmen oder mit Grund vermerken.
pub(crate) fn push_allow(import: &mut Import, line: &str) {
    if import.allow.len() >= limits::MAX_RULES {
        skip(
            import,
            SkippedItem::AllowRule,
            line,
            SkipReason::LimitReached,
        );
        return;
    }
    match parse_allow_rule(line) {
        Some(domain) => import.allow.push(domain),
        None => skip(import, SkippedItem::AllowRule, line, reason_for(line)),
    }
}

/// Warum eine Zeile nicht uebernehmbar ist.
fn reason_for(line: &str) -> SkipReason {
    let line = line.trim();
    let body = line.strip_prefix("@@").unwrap_or(line);
    if body.starts_with('/') && body.ends_with('/') && body.len() > 2 {
        return SkipReason::Regex;
    }
    if body.contains('$') {
        return SkipReason::RestrictiveOption;
    }
    SkipReason::Invalid
}

/// Vermerk nur bis zur Obergrenze, damit eine ueberfuellte Quelle den Bericht
/// nicht sprengt.
pub(crate) fn skip(import: &mut Import, item: SkippedItem, raw: &str, reason: SkipReason) {
    if import.skipped.len() >= limits::MAX_SKIPPED {
        return;
    }
    import.skip(item, raw, reason);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SourceInfo, SourceKind};

    fn empty() -> Import {
        Import::new(SourceInfo {
            kind: SourceKind::AdGuardHome,
            version: None,
            origin: None,
        })
    }

    #[test]
    fn adblock_lines_split_into_rules_and_reasons() {
        let mut import = empty();
        push_block(&mut import, "||werbung001.tracker1.com^");
        push_block(&mut import, "||beispiel.de^");
        push_block(&mut import, "||anzeigen.labor.test^$dnstype=AAAA");
        push_block(&mut import, r"/^ads?[0-9]*\./");
        push_allow(&mut import, "@@||freigabe01.beispiel.de^");
        push_allow(&mut import, "@@||cdn.freigabe.beispiel.de^$important");
        push_allow(&mut import, "@@||eingeschraenkt.test^$client=10.0.0.1");
        assert_eq!(import.block, ["werbung001.tracker1.com", "beispiel.de"]);
        assert_eq!(
            import.allow,
            ["freigabe01.beispiel.de", "cdn.freigabe.beispiel.de"]
        );
        assert_eq!(import.skipped_count(SkipReason::Regex), 1);
        assert_eq!(import.skipped_count(SkipReason::RestrictiveOption), 2);
    }
}
