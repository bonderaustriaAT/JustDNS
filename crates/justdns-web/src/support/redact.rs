// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Blanks secrets and optionally replaces device addresses and names.

use std::collections::{BTreeMap, HashSet};
use std::net::IpAddr;
use std::sync::OnceLock;

use regex::{Captures, Regex};
use serde_json::Value;

pub const MASK: &str = "[redacted]";

/// JSON keys whose values are always blanked (lowercase, substring match).
const SECRET_KEYS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "token",
    "apikey",
    "api_key",
    "privatekey",
    "private_key",
    "webhookurl",
    "webhook_url",
    "cookie",
    "authorization",
    "hash",
    "totp",
    "recovery",
    "mfa",
    "sealed",
    "clusterkey",
    "cluster_key",
    "keypem",
    "key_pem",
];

/// Keys that contain a secret word but are harmless (lowercase, exact).
const SAFE_KEYS: &[&str] = &[
    "haskey",
    "has_key",
    "mfaenabled",
    "mfa_enabled",
    "mfarequired",
    "tokencount",
    "hashkind",
    "keyid",
    "fingerprint",
    "checksums",
    "checksum",
    "key",
    "keyset",
    "cachekey",
    "publickey",
    "public_key",
];

/// Literal secrets shorter than this are not replaced (too many false hits).
const MIN_LITERAL: usize = 6;

fn patterns() -> &'static [(Regex, &'static str)] {
    static PATTERNS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            // PEM private keys.
            (r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----", MASK),
            // Authorization / Cookie headers.
            (r"(?i)\b(authorization|cookie|set-cookie|x-ha-auth|x-api-token)(\s*[:=]\s*)[^\r\n,;]+", "${1}${2}[redacted]"),
            (r"(?i)\bbearer\s+[A-Za-z0-9._~+/=-]+", "Bearer [redacted]"),
            // JustDNS API tokens and session cookies.
            (r"\bjdns_[A-Za-z0-9_-]{16,}", MASK),
            (r"(?i)\b(jdns_sess|jdnode_sess|justdns_session)=[^\s;,]+", "${1}=[redacted]"),
            // Password hashes.
            (r"\$argon2[a-z]*\$[^\s\x22']+", MASK),
            // key=value / key: value for secret words, quoted values and Debug `Some("..")` too.
            (
                r#"(?i)\b([a-z_]*(?:password|passwd|secret|token|apikey|api_key|key))(\x22?\s*[:=]\s*)(?:Some\()?(?:\x22(?:[^\x22\\]|\\.)*\x22|[^\s\x22,&;]+)"#,
                "${1}${2}[redacted]",
            ),
            // Telegram bot token in API paths.
            (r"(?i)(api\.telegram\.org/bot)[^/\s\x22]+", "${1}[redacted]"),
            // URL credentials and secret query parameters.
            (r"(?i)([a-z][a-z0-9+.-]*://[^/\s:@]+:)[^@\s/]+@", "${1}[redacted]@"),
            (r"(?i)([?&](?:token|key|secret|sig|signature|auth|password)=)[^&\s\x22]+", "${1}[redacted]"),
            // Webhook paths (Discord, Slack, ntfy topics, generic /hooks/).
            (r"(?i)(https?://[^\s\x22]*(?:/webhooks?/|/hooks/|/services/))[^\s\x22]+", "${1}[redacted]"),
            // Subscription/DoH URL path tokens: NextDNS, ControlD, custom DoH paths.
            (r"(?i)(https?://(?:dns|api)?\.?(?:nextdns|controld|adguard-dns|cleanbrowsing|dns\.sb|doh\.li|cloudflare-dns|doh\.dns\.apple|dns\.google)\.[a-z.]+/)[^\s\x22]+", "${1}[redacted]"),
            // Generic path-based capability tokens in subscription/upstream URLs
            // (hex or alphanumeric IDs of 6+ chars in a URL path segment).
            (r"(?i)(https?://[^\s\x22/]+/(?:dns-query/)?)([A-Za-z0-9_-]{16,})(/[^\s\x22]*)?", "${1}[redacted]${3}"),
        ]
        .into_iter()
        .map(|(p, r)| (Regex::new(p).expect("redaction pattern compiles"), r))
        .collect()
    })
}

/// Broad candidates, checked by parsing (IPv6 forms are too many for a regex).
fn ip_pattern() -> &'static Regex {
    static IP: OnceLock<Regex> = OnceLock::new();
    IP.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:\d{1,3}\.){3}\d{1,3}\b|(?:[0-9a-f]{0,4}:){2,7}(?:(?:\d{1,3}\.){3}\d{1,3}|[0-9a-f]{0,4})(?:%[0-9a-z]+)?",
        )
        .expect("ip pattern compiles")
    })
}

fn mac_pattern() -> &'static Regex {
    static MAC: OnceLock<Regex> = OnceLock::new();
    MAC.get_or_init(|| {
        Regex::new(r"(?i)\b(?:[0-9a-f]{2}[:-]){5}[0-9a-f]{2}\b").expect("mac pattern compiles")
    })
}

/// IP inside a candidate: plain, with `%zone`, or with a trailing `:port`.
fn parse_candidate(raw: &str) -> Option<(IpAddr, usize)> {
    let base = raw.split('%').next().unwrap_or(raw);
    if let Ok(ip) = base.parse::<IpAddr>() {
        return Some((ip, raw.len()));
    }
    let (head, _) = base.rsplit_once(':')?;
    head.parse::<IpAddr>().ok().map(|ip| (ip, head.len()))
}

/// Stable per-bundle replacements for device addresses and names.
#[derive(Default)]
struct Anonymizer {
    keep: HashSet<IpAddr>,
    ips: BTreeMap<IpAddr, String>,
    macs: BTreeMap<String, String>,
    names: Vec<(Regex, String)>,
}

pub struct Redactor {
    anon: Option<std::sync::Mutex<Anonymizer>>,
    /// Known secret values, replaced wherever they appear.
    literals: Vec<String>,
    count: std::sync::atomic::AtomicUsize,
}

impl Redactor {
    /// Secrets only, addresses unchanged.
    pub fn secrets_only() -> Self {
        Self {
            anon: None,
            literals: Vec::new(),
            count: Default::default(),
        }
    }

    /// Adds known secret values (settings, keys, env) that are always replaced.
    pub fn with_literals(mut self, values: impl IntoIterator<Item = String>) -> Self {
        let mut values: Vec<String> = values
            .into_iter()
            .map(|v| v.trim().to_string())
            .filter(|v| v.chars().count() >= MIN_LITERAL)
            .collect();
        values.sort_by_key(|v| std::cmp::Reverse(v.len()));
        values.dedup();
        self.literals = values;
        self
    }

    /// Secrets plus device addresses/names. `keep` = node, peer and upstream
    /// addresses that stay visible; `device_names` are replaced by `device-N`.
    pub fn anonymizing(
        keep: impl IntoIterator<Item = IpAddr>,
        device_names: impl IntoIterator<Item = String>,
    ) -> Self {
        let mut names: Vec<String> = device_names
            .into_iter()
            .map(|n| n.trim().to_string())
            .filter(|n| n.chars().count() >= 3)
            .collect();
        names.sort_by_key(|n| std::cmp::Reverse(n.len()));
        names.dedup();
        // Case-insensitive, also as first label of a host name (`tv.fritz.box`).
        let names = names
            .into_iter()
            .enumerate()
            .filter_map(|(i, n)| {
                let re = Regex::new(&format!(r"(?i){}", regex::escape(&n))).ok()?;
                Some((re, format!("device-{}", i + 1)))
            })
            .collect();
        Self {
            anon: Some(std::sync::Mutex::new(Anonymizer {
                keep: keep.into_iter().collect(),
                ips: BTreeMap::new(),
                macs: BTreeMap::new(),
                names,
            })),
            literals: Vec::new(),
            count: Default::default(),
        }
    }

    /// Whole-word names replaced by `<prefix>-N` (user names, host name).
    /// No effect without anonymizing. Generic names (admin, root) stay.
    pub fn with_aliases(self, names: impl IntoIterator<Item = String>, prefix: &str) -> Self {
        const GENERIC: &[&str] = &[
            "admin",
            "administrator",
            "root",
            "viewer",
            "user",
            "justdns",
        ];
        if let Some(anon) = &self.anon {
            let mut anon = anon
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut names: Vec<String> = names
                .into_iter()
                .map(|n| n.trim().to_string())
                .filter(|n| {
                    n.chars().count() >= 3 && !GENERIC.contains(&n.to_ascii_lowercase().as_str())
                })
                .collect();
            names.sort_by_key(|n| std::cmp::Reverse(n.len()));
            names.dedup();
            for (i, name) in names.into_iter().enumerate() {
                let pattern = format!(r"(?i)\b{}\b", regex::escape(&name));
                if let Ok(re) = Regex::new(&pattern) {
                    anon.names.push((re, format!("{prefix}-{}", i + 1)));
                }
            }
        }
        self
    }

    pub fn anonymizes(&self) -> bool {
        self.anon.is_some()
    }

    /// Number of replaced secrets so far.
    pub fn redactions(&self) -> usize {
        self.count.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn text(&self, input: &str) -> String {
        let mut out = input.to_string();
        for literal in &self.literals {
            if out.contains(literal.as_str()) {
                self.count
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                out = out.replace(literal.as_str(), MASK);
            }
        }
        for (re, rep) in patterns() {
            let hits = re.find_iter(&out).count();
            if hits > 0 {
                self.count
                    .fetch_add(hits, std::sync::atomic::Ordering::Relaxed);
                out = re.replace_all(&out, *rep).into_owned();
            }
        }
        if let Some(anon) = &self.anon {
            let mut anon = anon
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            out = anonymize_macs(&mut anon, &out);
            out = anonymize_ips(&mut anon, &out);
            for (name, alias) in &anon.names {
                out = name.replace_all(&out, alias.as_str()).into_owned();
            }
        }
        out
    }

    pub fn json(&self, value: &mut Value) {
        match value {
            Value::Object(map) => {
                // Keys too (maps keyed by address or name).
                if self.anon.is_some() || !self.literals.is_empty() {
                    let old = std::mem::take(map);
                    for (key, item) in old {
                        map.insert(self.text(&key), item);
                    }
                }
                for (key, item) in map.iter_mut() {
                    if is_secret_key(key) && !item.is_null() && !matches!(item, Value::Bool(_)) {
                        let empty = matches!(item, Value::String(s) if s.is_empty());
                        if !empty {
                            *item = Value::String(MASK.into());
                            self.count
                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    } else {
                        self.json(item);
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|i| self.json(i)),
            Value::String(text) => *text = self.text(text),
            _ => {}
        }
    }
}

fn is_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    if SAFE_KEYS.contains(&k.as_str()) {
        return false;
    }
    let time = k.ends_with("ms")
        && !["params", "items", "algorithms", "terms"]
            .iter()
            .any(|w| k.ends_with(w));
    let flag = (k.starts_with("has") && !k.starts_with("hash")) || k.ends_with("count") || time;
    if flag {
        return false;
    }
    SECRET_KEYS.iter().any(|s| k.contains(s))
        || k.ends_with("key")
        || k.contains("credential")
        || k == "psk"
        || k == "auth"
}

fn anonymize_macs(anon: &mut Anonymizer, text: &str) -> String {
    mac_pattern()
        .replace_all(text, |caps: &Captures| {
            let raw = caps[0].to_ascii_lowercase().replace('-', ":");
            let next = anon.macs.len() + 1;
            anon.macs
                .entry(raw)
                .or_insert_with(|| format!("mac-{next}"))
                .clone()
        })
        .into_owned()
}

fn anonymize_ips(anon: &mut Anonymizer, text: &str) -> String {
    ip_pattern()
        .replace_all(text, |caps: &Captures| {
            let whole = caps.get(0).expect("match");
            let raw = whole.as_str();
            // `crate::module` paths: `::e` would parse as IPv6.
            let glued = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
            if raw.contains(':')
                && (text.as_bytes()[..whole.start()]
                    .last()
                    .is_some_and(|c| glued(*c))
                    || text.as_bytes()[whole.end()..]
                        .first()
                        .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_'))
            {
                return raw.to_string();
            }
            let Some((ip, used)) = parse_candidate(raw) else {
                return raw.to_string();
            };
            if anon.keep.contains(&ip)
                || ip.is_loopback()
                || ip.is_unspecified()
                || is_infrastructure(&ip)
            {
                return raw.to_string();
            }
            let next = anon.ips.len() + 1;
            let alias = anon
                .ips
                .entry(ip)
                .or_insert_with(|| match ip {
                    IpAddr::V4(v4) => {
                        let o = v4.octets();
                        format!("client-{next}({}.x.x.x)", o[0])
                    }
                    IpAddr::V6(_) => format!("client-{next}(v6)"),
                })
                .clone();
            format!("{alias}{}", &raw[used..])
        })
        .into_owned()
}

/// Private gateways/broadcast and well known resolvers stay readable.
fn is_infrastructure(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            (v4.is_private() && (o[3] == 1 || o[3] == 255))
                || v4.is_broadcast()
                || matches!(
                    o,
                    [1, 1, 1, 1]
                        | [1, 0, 0, 1]
                        | [8, 8, 8, 8]
                        | [8, 8, 4, 4]
                        | [9, 9, 9, 9]
                        | [149, 112, 112, 112]
                )
        }
        IpAddr::V6(v6) => v6.is_multicast(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blanks_common_secrets_in_text() {
        let r = Redactor::secrets_only();
        let input = "Authorization: Bearer abc.def\npassword=hunter22 token: xyz123 \
                     https://user:pw@host/x https://discord.com/api/webhooks/123/abc \
                     jdns_ABCDEFGHIJKLMNOPQRSTUV jdns_sess=zzz $argon2id$v=19$m=1,t=1$salt$hash";
        let out = r.text(input);
        for secret in [
            "abc.def",
            "hunter22",
            "xyz123",
            ":pw@",
            "123/abc",
            "ABCDEFGHIJKLMNOPQRSTUV",
            "zzz",
            "salt$hash",
        ] {
            assert!(!out.contains(secret), "{secret} left in {out}");
        }
        assert!(r.redactions() >= 8);
    }

    #[test]
    fn blanks_private_keys() {
        let r = Redactor::secrets_only();
        let out = r.text("a\n-----BEGIN PRIVATE KEY-----\nMIIabc\n-----END PRIVATE KEY-----\nb");
        assert!(!out.contains("MIIabc"));
        assert!(out.starts_with("a\n") && out.ends_with("\nb"));
    }

    #[test]
    fn blanks_secret_json_keys_but_keeps_flags() {
        let r = Redactor::secrets_only();
        let mut v = serde_json::json!({
            "webhookUrl": "https://x/y",
            "metricsToken": "t0k",
            "hasKey": true,
            "key": "check:abc",
            "webhookFormat": "discord",
            "updatedAtMs": 5,
            "backupSync": {"password": "p", "host": "nas"},
            "empty": {"password": ""},
        });
        r.json(&mut v);
        assert_eq!(v["webhookUrl"], MASK);
        assert_eq!(v["metricsToken"], MASK);
        assert_eq!(v["hasKey"], true);
        assert_eq!(v["key"], "check:abc");
        assert_eq!(v["webhookFormat"], "discord");
        assert_eq!(v["updatedAtMs"], 5);
        assert_eq!(v["backupSync"]["password"], MASK);
        assert_eq!(v["backupSync"]["host"], "nas");
        assert_eq!(v["empty"]["password"], "");
    }

    #[test]
    fn anonymizes_devices_stably_and_keeps_nodes() {
        let node: IpAddr = "192.168.20.5".parse().unwrap();
        let r = Redactor::anonymizing([node], ["Wohnzimmer-TV".to_string()]);
        let a = r.text("query from 192.168.20.77 to 192.168.20.5 via 192.168.20.1, Wohnzimmer-TV");
        let b = r.text("again 192.168.20.77 and 10.0.0.9");
        assert!(a.contains("client-1(192.x.x.x)"));
        assert!(a.contains("192.168.20.5") && a.contains("192.168.20.1"));
        assert!(a.contains("device-1") && !a.contains("Wohnzimmer"));
        assert!(b.contains("client-1(192.x.x.x)") && b.contains("client-2(10.x.x.x)"));
    }

    #[test]
    fn anonymizes_compressed_ipv6_fully() {
        let r = Redactor::anonymizing([], []);
        let out = r.text("from fe80::a8bb:ccff:fe11:2233 and 2a02:8388::1:2:3 at [fd00::5]:853");
        assert!(!out.contains("ccff") && !out.contains("fe11") && !out.contains("2233"));
        assert!(!out.contains("8388"));
        assert!(!out.contains("fd00::5"));
        assert!(out.contains("]:853"));
    }

    #[test]
    fn anonymizes_macs_and_names_case_insensitive() {
        let r = Redactor::anonymizing([], ["Wohnzimmer-TV".to_string()]);
        let out = r.text("wohnzimmer-tv.fritz.box AA:BB:CC:DD:EE:FF aa-bb-cc-dd-ee-ff");
        assert!(out.starts_with("device-1.fritz.box"));
        assert_eq!(out.matches("mac-1").count(), 2);
    }

    #[test]
    fn blanks_quoted_and_debug_values_and_literals() {
        let r = Redactor::secrets_only().with_literals(["s3cr3t-webhook-path".to_string()]);
        let out = r.text(
            "password: \"correct horse battery\" token: Some(\"hunter2\") \
             https://api.telegram.org/bot123:ABC/sendMessage url=https://x/s3cr3t-webhook-path",
        );
        for secret in [
            "correct",
            "battery",
            "hunter2",
            "123:ABC",
            "s3cr3t-webhook-path",
        ] {
            assert!(!out.contains(secret), "{secret} left in {out}");
        }
    }

    #[test]
    fn secret_key_rules() {
        for key in ["hashedPassword", "syncKey", "psk", "credentials"] {
            assert!(is_secret_key(key), "{key}");
        }
        for key in [
            "hasKey",
            "updatedAtMs",
            "key",
            "keySet",
            "tokenCount",
            "items",
        ] {
            assert!(!is_secret_key(key), "{key}");
        }
    }

    #[test]
    fn public_dot_one_is_anonymized() {
        let r = Redactor::anonymizing([], []);
        assert!(r.text("85.10.20.1").starts_with("client-1"));
        assert_eq!(r.text("192.168.1.1"), "192.168.1.1");
    }

    #[test]
    fn aliases_users_and_host_but_not_generic_names() {
        let r = Redactor::anonymizing([], [])
            .with_aliases(["justin".to_string(), "admin".to_string()], "user")
            .with_aliases(["nas-box".to_string()], "host");
        let out = r.text("login by Justin and admin on nas-box, justinx stays");
        assert_eq!(out, "login by user-1 and admin on host-1, justinx stays");
        let plain = Redactor::secrets_only().with_aliases(["justin".to_string()], "user");
        assert_eq!(plain.text("justin"), "justin");
    }

    #[test]
    fn redacts_subscription_url_path_tokens() {
        let r = Redactor::secrets_only();
        let out = r.text("url: https://dns.nextdns.io/abc123/blocklist");
        assert!(!out.contains("abc123"), "NextDNS token leaked: {out}");
        let out = r.text("https://controld.com/members/abc123def456xyz7/dns-query");
        assert!(!out.contains("abc123def456xyz7"), "ControlD token leaked: {out}");
        let out = r.text("https://example.com/dns-query/ABCDEFGHIJKLMNOP");
        assert!(!out.contains("ABCDEFGHIJKLMNOP"), "DoH path token leaked: {out}");
    }

    #[test]
    fn leaves_rust_paths_alone() {
        let r = Redactor::anonymizing([], []);
        let line = "ERROR justdns::endpoints: listener down; justdns_dns::server::udp";
        assert_eq!(r.text(line), line);
    }

    #[test]
    fn leaves_versions_and_times_alone() {
        let r = Redactor::anonymizing([], []);
        let out = r.text("v0.56.0-rc11 at 12:30:45 port 853");
        assert_eq!(out, "v0.56.0-rc11 at 12:30:45 port 853");
    }
}
