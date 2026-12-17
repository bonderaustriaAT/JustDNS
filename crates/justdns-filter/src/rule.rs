// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extended Adblock-style rules with options ($dnstype, $important, $denyallow,
//! @@-exceptions). Plain domain rules stay in [`DomainSet`] for compactness;
//! only rules that carry options land here.

use std::net::IpAddr;

use crate::domain::normalise;

/// DNS record type filter, e.g. `$dnstype=A|AAAA` or `$dnstype=~MX`.
#[derive(Clone, Debug)]
pub struct DnsTypeFilter {
    types: Vec<u16>,
    exclude: bool,
}

impl DnsTypeFilter {
    fn matches(&self, qtype: u16) -> bool {
        let found = self.types.contains(&qtype);
        if self.exclude { !found } else { found }
    }
}

/// One parsed rule with options.
#[derive(Clone, Debug)]
pub struct Rule {
    pub domain: String,
    pub exception: bool,
    pub important: bool,
    pub dns_types: Option<DnsTypeFilter>,
    pub denyallow: Vec<String>,
}

impl Rule {
    /// Whether `name` matches this rule's domain pattern (exact or suffix).
    fn domain_matches(&self, name: &str) -> bool {
        if name == self.domain {
            return true;
        }
        // Suffix: name ends with ".domain"
        if let Some(prefix) = name.strip_suffix(&self.domain) {
            return prefix.ends_with('.');
        }
        false
    }

    /// Full match including options.
    pub fn matches(&self, name: &str, qtype: u16, _client: Option<IpAddr>) -> bool {
        if !self.domain_matches(name) {
            return false;
        }
        if let Some(ref dtf) = self.dns_types {
            if !dtf.matches(qtype) {
                return false;
            }
        }
        if !self.denyallow.is_empty() {
            for denied in &self.denyallow {
                if name == denied.as_str() || name.ends_with(&format!(".{denied}")) {
                    return false;
                }
            }
        }
        true
    }
}

/// Set of extended rules, searched linearly (expected to be small compared to
/// the millions of plain-domain entries in `DomainSet`).
#[derive(Clone, Debug, Default)]
pub struct RuleSet {
    rules: Vec<Rule>,
}

impl RuleSet {
    pub fn new() -> Self {
        Self { rules: Vec::new() }
    }

    pub fn push(&mut self, rule: Rule) {
        self.rules.push(rule);
    }

    pub fn len(&self) -> usize {
        self.rules.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Parse all extended rules from a blocklist text, skipping plain domain
    /// rules (those go to DomainSet).
    pub fn from_rules(text: &str) -> Self {
        let mut set = Self::new();
        for line in text.lines() {
            if let Some(rule) = parse_line_extended(line) {
                set.push(rule);
            }
        }
        set
    }

    /// Find the first exception (@@) rule that matches.
    pub fn find_exception(&self, name: &str, qtype: u16, client: Option<IpAddr>) -> bool {
        self.rules
            .iter()
            .any(|r| r.exception && r.matches(name, qtype, client))
    }

    /// Find the first important exception that matches.
    pub fn find_important_exception(&self, name: &str, qtype: u16, client: Option<IpAddr>) -> bool {
        self.rules
            .iter()
            .any(|r| r.exception && r.important && r.matches(name, qtype, client))
    }

    /// Find the first important block rule that matches.
    pub fn find_important_block(&self, name: &str, qtype: u16, client: Option<IpAddr>) -> Option<&Rule> {
        self.rules
            .iter()
            .find(|r| !r.exception && r.important && r.matches(name, qtype, client))
    }

    /// Find the first normal (non-important) block rule that matches.
    pub fn find_block(&self, name: &str, qtype: u16, client: Option<IpAddr>) -> Option<&Rule> {
        self.rules
            .iter()
            .find(|r| !r.exception && !r.important && r.matches(name, qtype, client))
    }
}

/// Parse a DNS record type name to its numeric value.
fn parse_dns_type(s: &str) -> Option<u16> {
    Some(match s.to_ascii_uppercase().as_str() {
        "A" => 1,
        "NS" => 2,
        "CNAME" => 5,
        "SOA" => 6,
        "PTR" => 12,
        "MX" => 15,
        "TXT" => 16,
        "AAAA" => 28,
        "SRV" => 33,
        "NAPTR" => 35,
        "DNSKEY" => 48,
        "HTTPS" => 65,
        "SVCB" => 64,
        "ANY" => 255,
        _ => s.parse().ok()?,
    })
}

/// Parse one rule line into a `Rule` if it carries options, or `None` if it's
/// a plain domain (those stay in `DomainSet`).
pub fn parse_extended_rule(line: &str) -> Option<Rule> {
    let line = line.trim().trim_start_matches('\u{FEFF}');
    if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
        return None;
    }

    // Strip @@ prefix
    let (exception, line) = if let Some(rest) = line.strip_prefix("@@") {
        (true, rest)
    } else {
        (false, line)
    };

    // Must have || prefix for adblock syntax with options
    let rest = line.strip_prefix("||")?;

    // Split domain^ from $options
    let (domain_part, options_str) = match rest.split_once('$') {
        Some((d, o)) => (d, Some(o)),
        None => return None, // no options = plain rule, stays in DomainSet
    };

    // For exception rules without options, also return a Rule
    if options_str.is_none() && !exception {
        return None;
    }

    let domain = domain_part.strip_suffix('^').unwrap_or(domain_part);
    let domain = normalise(domain);
    if domain.is_empty() || !domain.contains('.') {
        return None;
    }

    let mut important = false;
    let mut dns_types = None;
    let mut denyallow = Vec::new();

    if let Some(opts) = options_str {
        for opt in opts.split(',') {
            let opt = opt.trim();
            if opt == "important" {
                important = true;
            } else if opt == "all" {
                // $all = match all types, no filter needed
            } else if let Some(types_str) = opt.strip_prefix("dnstype=") {
                let exclude = types_str.starts_with('~');
                let types: Vec<u16> = types_str
                    .split('|')
                    .filter_map(|t| {
                        let t = t.trim_start_matches('~');
                        parse_dns_type(t)
                    })
                    .collect();
                if !types.is_empty() {
                    dns_types = Some(DnsTypeFilter { types, exclude });
                }
            } else if let Some(domains) = opt.strip_prefix("denyallow=") {
                for d in domains.split('|') {
                    let d = normalise(d);
                    if !d.is_empty() {
                        denyallow.push(d);
                    }
                }
            } else {
                // Unknown option: skip entire rule for safety
                return None;
            }
        }
    }

    Some(Rule {
        domain,
        exception,
        important,
        dns_types,
        denyallow,
    })
}

/// Parse a line, returning either an extended Rule (Some) or None (plain domain
/// for DomainSet). Exception rules without options also return a Rule.
pub fn parse_line_extended(line: &str) -> Option<Rule> {
    let line = line.trim().trim_start_matches('\u{FEFF}');
    if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
        return None;
    }

    // @@ exception rules always go to RuleSet, even without options
    if line.starts_with("@@") {
        let rest = line.strip_prefix("@@")?;
        let rest = rest.strip_prefix("||").unwrap_or(rest);
        let (domain_part, options_str) = match rest.split_once('$') {
            Some((d, o)) => (d, Some(o)),
            None => (rest, None),
        };
        let domain = domain_part.strip_suffix('^').unwrap_or(domain_part);
        let domain = normalise(domain);
        if domain.is_empty() || !domain.contains('.') {
            return None;
        }

        let mut important = false;
        let mut dns_types = None;
        let mut denyallow = Vec::new();

        if let Some(opts) = options_str {
            for opt in opts.split(',') {
                let opt = opt.trim();
                if opt == "important" {
                    important = true;
                } else if opt == "all" {
                    // no-op
                } else if let Some(types_str) = opt.strip_prefix("dnstype=") {
                    let exclude = types_str.starts_with('~');
                    let types: Vec<u16> = types_str
                        .split('|')
                        .filter_map(|t| parse_dns_type(t.trim_start_matches('~')))
                        .collect();
                    if !types.is_empty() {
                        dns_types = Some(DnsTypeFilter { types, exclude });
                    }
                } else if let Some(domains) = opt.strip_prefix("denyallow=") {
                    for d in domains.split('|') {
                        let d = normalise(d);
                        if !d.is_empty() {
                            denyallow.push(d);
                        }
                    }
                } else {
                    return None;
                }
            }
        }

        return Some(Rule {
            domain,
            exception: true,
            important,
            dns_types,
            denyallow,
        });
    }

    // Non-exception: needs || and $options
    parse_extended_rule(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_domain_returns_none() {
        assert!(parse_line_extended("doubleclick.net").is_none());
        assert!(parse_line_extended("||doubleclick.net^").is_none());
        assert!(parse_line_extended("0.0.0.0 doubleclick.net").is_none());
    }

    #[test]
    fn exception_rule_parsed() {
        let r = parse_line_extended("@@||example.com^").unwrap();
        assert!(r.exception);
        assert!(!r.important);
        assert_eq!(r.domain, "example.com");
    }

    #[test]
    fn important_block() {
        let r = parse_line_extended("||tracker.com^$important").unwrap();
        assert!(!r.exception);
        assert!(r.important);
        assert_eq!(r.domain, "tracker.com");
    }

    #[test]
    fn important_exception() {
        let r = parse_line_extended("@@||example.com^$important").unwrap();
        assert!(r.exception);
        assert!(r.important);
    }

    #[test]
    fn dnstype_filter() {
        let r = parse_line_extended("||example.com^$dnstype=AAAA").unwrap();
        assert!(r.matches("example.com", 28, None));
        assert!(!r.matches("example.com", 1, None));
    }

    #[test]
    fn dnstype_exclude() {
        let r = parse_line_extended("||example.com^$dnstype=~A|~AAAA").unwrap();
        // exclude A and AAAA, so MX(15) should match
        assert!(r.matches("example.com", 15, None));
        assert!(!r.matches("example.com", 1, None));
        assert!(!r.matches("example.com", 28, None));
    }

    #[test]
    fn denyallow() {
        let r = parse_line_extended("||example.com^$denyallow=safe.example.com").unwrap();
        assert!(r.matches("evil.example.com", 1, None));
        assert!(!r.matches("safe.example.com", 1, None));
    }

    #[test]
    fn subdomain_matching() {
        let r = parse_line_extended("||example.com^$important").unwrap();
        assert!(r.matches("sub.example.com", 1, None));
        assert!(r.matches("deep.sub.example.com", 1, None));
        assert!(!r.matches("notexample.com", 1, None));
    }

    #[test]
    fn unknown_option_skipped() {
        assert!(parse_line_extended("||example.com^$unknown=value").is_none());
    }

    #[test]
    fn combined_options() {
        let r = parse_line_extended("||tracker.com^$important,dnstype=AAAA").unwrap();
        assert!(r.important);
        assert!(r.matches("tracker.com", 28, None));
        assert!(!r.matches("tracker.com", 1, None));
    }
}
