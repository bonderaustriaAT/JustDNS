// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Regelzeilen der Quelle in Domainnamen uebersetzen. Geparst wird mit den
//! bestehenden Funktionen aus `justdns-filter`, hier kommt nur die Zuordnung
//! der Gruende dazu.

use justdns_filter::{parse_allow_rule, parse_rule};

use crate::limits;
use crate::model::{Import, Rule, SkipReason, SkippedItem};

/// Blockzeile uebernehmen oder mit Grund vermerken.
pub(crate) fn push_block(import: &mut Import, line: &str, enabled: bool) {
    if import.block.len() >= limits::MAX_RULES {
        skip(
            import,
            SkippedItem::BlockRule,
            line,
            SkipReason::LimitReached,
        );
        return;
    }
    match parse_rule(line).or_else(|| parse_rule(&without_harmless_options(line))) {
        Some(domain) => import.block.push(Rule { domain, enabled }),
        None => skip(import, SkippedItem::BlockRule, line, reason_for(line)),
    }
}

/// Optionen abschneiden, die den Geltungsbereich nicht einschraenken. Eine
/// Sperre mit `$important` ist dieselbe Sperre; bei Freigaben laesst
/// `parse_allow_rule` sie schon durch, hier gilt dasselbe fuer Sperren.
fn without_harmless_options(line: &str) -> String {
    let Some((rule, options)) = line.trim().split_once('$') else {
        return String::new();
    };
    let harmless = options
        .split(',')
        .all(|option| matches!(option.trim(), "important" | "all"));
    if harmless { rule.to_owned() } else { String::new() }
}

/// Allowzeile uebernehmen oder mit Grund vermerken.
pub(crate) fn push_allow(import: &mut Import, line: &str, enabled: bool) {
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
        Some(domain) => import.allow.push(Rule { domain, enabled }),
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
        import.skipped_over_limit += 1;
        return;
    }
    import.skip(item, raw, reason);
}

/// Wie [`skip`], mit Zusatz.
pub(crate) fn skip_with(
    import: &mut Import,
    item: SkippedItem,
    raw: &str,
    reason: SkipReason,
    detail: &str,
) {
    if import.skipped.len() >= limits::MAX_SKIPPED {
        import.skipped_over_limit += 1;
        return;
    }
    import.skip_with(item, raw, reason, detail);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Rule, SourceInfo, SourceKind};

    fn domains(rules: &[Rule]) -> Vec<&str> {
        rules.iter().map(|rule| rule.domain.as_str()).collect()
    }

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
        push_block(&mut import, "||werbung001.tracker1.com^", true);
        push_block(&mut import, "||beispiel.de^", true);
        push_block(&mut import, "||anzeigen.labor.test^$dnstype=AAAA", true);
        push_block(&mut import, r"/^ads?[0-9]*\./", true);
        push_allow(&mut import, "@@||freigabe01.beispiel.de^", true);
        push_allow(&mut import, "@@||cdn.freigabe.beispiel.de^$important", true);
        push_block(&mut import, "||wichtig.test^$important", true);
        push_allow(
            &mut import,
            "@@||eingeschraenkt.test^$client=10.0.0.1",
            true,
        );
        push_block(&mut import, "||abgeschaltet.test^", false);
        assert_eq!(
            domains(&import.block),
            [
                "werbung001.tracker1.com",
                "beispiel.de",
                "wichtig.test",
                "abgeschaltet.test"
            ]
        );
        assert_eq!(Import::disabled_rules(&import.block), 1);
        assert_eq!(
            domains(&import.allow),
            ["freigabe01.beispiel.de", "cdn.freigabe.beispiel.de"]
        );
        assert_eq!(import.skipped_count(SkipReason::Regex), 1);
        assert_eq!(import.skipped_count(SkipReason::RestrictiveOption), 2);
    }
}
