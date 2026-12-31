// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A set of blocked domains with sub-domain matching.
//!
//! A [`DomainSet`] stores each rule as a normalised domain. A query matches
//! when the queried name equals a stored domain or is a sub-domain of one, so
//! listing `doubleclick.net` also blocks `ad.doubleclick.net`. Matching walks
//! the name's parent labels, which is cheap and needs no per-query allocation
//! beyond lower-casing the name once.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::Arc;

use hashbrown::HashTable;

/// Max. Feeds in einem [`FeedIndex`] (Bitmaske u64).
pub const FEED_INDEX_MAX: usize = 64;

/// Domain-Tabelle: Arena `[len][bytes][maske]`, Hash-Tabelle nur mit `u32`-Offset.
/// ~30 Byte je Domain statt ~70 mit `HashSet<String>`.
#[derive(Clone, Default)]
struct Table {
    arena: Vec<u8>,
    slots: HashTable<u32>,
    hasher: RandomState,
    /// Bytes der Feed-Maske je Eintrag (0 = reine Menge).
    mask_bytes: u8,
}

impl Table {
    fn with_mask(mask_bytes: u8) -> Self {
        Self {
            mask_bytes,
            ..Self::default()
        }
    }

    fn name(&self, at: u32) -> &[u8] {
        let start = at as usize;
        let len = self.arena[start] as usize;
        &self.arena[start + 1..start + 1 + len]
    }

    fn mask(&self, at: u32) -> u64 {
        let start = at as usize + 1 + self.arena[at as usize] as usize;
        let mut buf = [0u8; 8];
        let width = self.mask_bytes as usize;
        buf[..width].copy_from_slice(&self.arena[start..start + width]);
        u64::from_le_bytes(buf)
    }

    fn find(&self, name: &[u8]) -> Option<u32> {
        let hash = self.hasher.hash_one(name);
        self.slots.find(hash, |&at| self.name(at) == name).copied()
    }

    /// Eintragen bzw. Maske ergaenzen. `true` wenn `bits` fuer den Namen neu ist.
    fn insert(&mut self, name: &[u8], bits: u64) -> bool {
        let Ok(len) = u8::try_from(name.len()) else {
            return false;
        };
        let hash = self.hasher.hash_one(name);
        let arena = &self.arena;
        let found = self.slots.find(hash, |&at| {
            let start = at as usize;
            &arena[start + 1..start + 1 + arena[start] as usize] == name
        });
        if let Some(&at) = found {
            if self.mask_bytes == 0 {
                return false;
            }
            let old = self.mask(at);
            if old & bits == bits {
                return false;
            }
            let start = at as usize + 1 + len as usize;
            let width = self.mask_bytes as usize;
            self.arena[start..start + width].copy_from_slice(&(old | bits).to_le_bytes()[..width]);
            return true;
        }
        let Ok(offset) = u32::try_from(self.arena.len()) else {
            return false;
        };
        self.arena.push(len);
        self.arena.extend_from_slice(name);
        self.arena
            .extend_from_slice(&bits.to_le_bytes()[..self.mask_bytes as usize]);
        let arena = &self.arena;
        let hasher = &self.hasher;
        self.slots.insert_unique(hash, offset, |&at| {
            let start = at as usize;
            hasher.hash_one(&arena[start + 1..start + 1 + arena[start] as usize])
        });
        true
    }

    fn reserve(&mut self, entries: usize, arena_bytes: usize) {
        self.arena.reserve(arena_bytes);
        let arena = &self.arena;
        let hasher = &self.hasher;
        self.slots.reserve(entries, |&at| {
            let start = at as usize;
            hasher.hash_one(&arena[start + 1..start + 1 + arena[start] as usize])
        });
    }

    fn shrink_to_fit(&mut self) {
        self.arena.shrink_to_fit();
        let arena = &self.arena;
        let hasher = &self.hasher;
        self.slots.shrink_to_fit(|&at| {
            let start = at as usize;
            hasher.hash_one(&arena[start + 1..start + 1 + arena[start] as usize])
        });
    }

    fn heap_bytes(&self) -> usize {
        self.arena.capacity() + self.slots.capacity() * (std::mem::size_of::<u32>() + 1)
    }
}

/// Mehrere Block-Feeds in einer Tabelle: jede Domain einmal, dazu die Maske der
/// Feeds, die sie fuehren. Gebaut mit [`FeedIndexBuilder`], danach unveraenderlich.
pub struct FeedIndex {
    table: Table,
    counts: Vec<usize>,
}

impl std::fmt::Debug for FeedIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FeedIndex")
            .field("feeds", &self.counts.len())
            .field("domains", &self.table.slots.len())
            .field("heap_bytes", &self.table.heap_bytes())
            .finish()
    }
}

impl FeedIndex {
    /// Feed `feed` als [`DomainSet`]-Sicht auf diesen Index.
    pub fn view(self: &Arc<Self>, feed: usize) -> DomainSet {
        assert!(feed < self.counts.len(), "feed {feed} not in index");
        DomainSet {
            inner: Inner::View(View {
                index: Arc::clone(self),
                bit: feed as u8,
                len: self.counts[feed],
            }),
        }
    }

    /// Verschiedene Domains ueber alle Feeds.
    pub fn len(&self) -> usize {
        self.table.slots.len()
    }

    /// Ob der Index leer ist.
    pub fn is_empty(&self) -> bool {
        self.table.slots.is_empty()
    }

    /// Heap-Bytes (Arena + Tabelle).
    pub fn heap_bytes(&self) -> usize {
        self.table.heap_bytes()
    }

    /// Masken aller Suffixe von `name` (normalisiert), laengster zuerst.
    pub(crate) fn suffix_masks<'n>(&self, name: &'n str) -> SuffixMasks<'n> {
        let mut out = SuffixMasks {
            name,
            hits: [(0, 0); SUFFIX_HITS],
            len: 0,
            overflow: false,
            union: 0,
        };
        if name.is_empty() || self.is_empty() {
            return out;
        }
        let mut start = 0;
        loop {
            if let Some(at) = self.table.find(&name.as_bytes()[start..]) {
                let mask = self.table.mask(at);
                if out.len == SUFFIX_HITS {
                    out.overflow = true;
                    return out;
                }
                out.hits[out.len] = (start, mask);
                out.len += 1;
                out.union |= mask;
            }
            match name[start..].find('.') {
                Some(dot) => start += dot + 1,
                None => return out,
            }
        }
    }
}

const SUFFIX_HITS: usize = 16;

/// Ergebnis von [`FeedIndex::suffix_masks`]: ein Suffix-Durchlauf fuer alle Feeds.
pub(crate) struct SuffixMasks<'n> {
    name: &'n str,
    hits: [(usize, u64); SUFFIX_HITS],
    len: usize,
    /// Mehr Treffer als Platz: Aufrufer faellt auf Einzel-Lookup zurueck.
    pub(crate) overflow: bool,
    union: u64,
}

impl<'n> SuffixMasks<'n> {
    /// Laengste Regel von Feed `bit`, falls vorhanden.
    pub(crate) fn rule(&self, bit: u8) -> Option<&'n str> {
        let flag = 1u64 << bit;
        if self.union & flag == 0 {
            return None;
        }
        self.hits[..self.len]
            .iter()
            .find(|(_, mask)| mask & flag != 0)
            .map(|&(start, _)| &self.name[start..])
    }
}

/// Baut einen [`FeedIndex`]. Feed-Nummer = Bit, max. [`FEED_INDEX_MAX`].
pub struct FeedIndexBuilder {
    table: Table,
    counts: Vec<usize>,
}

impl FeedIndexBuilder {
    /// Builder fuer `feeds` Feeds; `entries` und `text_bytes` (Groesse der
    /// Feed-Dateien) als Vorab-Groesse, verhindert Umkopieren beim Wachsen.
    pub fn new(feeds: usize, entries: usize, text_bytes: usize) -> Self {
        let feeds = feeds.min(FEED_INDEX_MAX);
        let mask_bytes = feeds.div_ceil(8).next_power_of_two().clamp(1, 8) as u8;
        let mut table = Table::with_mask(mask_bytes);
        table.reserve(entries, text_bytes + entries * mask_bytes as usize);
        Self {
            table,
            counts: vec![0; feeds],
        }
    }

    /// Eine Regel-Zeile fuer Feed `feed`.
    pub fn add_rule(&mut self, feed: usize, line: &str) {
        if feed >= self.counts.len() {
            return;
        }
        let bit = 1u64 << feed;
        let table = &mut self.table;
        let count = &mut self.counts[feed];
        for_each_rule(line, |domain| {
            if table.insert(domain.as_bytes(), bit) {
                *count += 1;
            }
        });
    }

    /// Fertig: Reserve freigeben, Index einfrieren.
    pub fn finish(mut self) -> Arc<FeedIndex> {
        self.table.shrink_to_fit();
        Arc::new(FeedIndex {
            table: self.table,
            counts: self.counts,
        })
    }
}

#[derive(Clone)]
struct View {
    index: Arc<FeedIndex>,
    bit: u8,
    len: usize,
}

#[derive(Clone)]
enum Inner {
    Own(Table),
    View(View),
}

impl Default for Inner {
    fn default() -> Self {
        Self::Own(Table::default())
    }
}

/// A collection of blocked domains that answers "is this name blocked?".
/// Eigene kompakte Tabelle oder Sicht auf einen gemeinsamen [`FeedIndex`].
#[derive(Clone, Default)]
pub struct DomainSet {
    inner: Inner,
}

impl std::fmt::Debug for DomainSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DomainSet")
            .field("len", &self.len())
            .field("shared", &self.view().is_some())
            .finish()
    }
}

impl DomainSet {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a set from the text of a block list. See [`parse_rule`] for the
    /// accepted line formats; lines that are blank, comments or unparseable are
    /// skipped.
    pub fn from_rules(text: &str) -> Self {
        let mut set = Self::new();
        set.add_rules(text);
        set.shrink_to_fit();
        set
    }

    /// Add every rule in `text` to this set, keeping what is already there.
    pub fn add_rules(&mut self, text: &str) {
        for line in text.lines() {
            self.add_rule(line);
        }
    }

    /// Add one rule line to this set. Public so a huge feed can be parsed
    /// line-by-line from disk: the file's full text never has to sit in memory
    /// next to the set it fills. Eine Sicht wird vorher zur eigenen Kopie.
    pub fn add_rule(&mut self, line: &str) {
        let table = self.own_mut();
        for_each_rule(line, |domain| {
            table.insert(domain.as_bytes(), 0);
        });
    }

    /// Wie [`add_rule`](Self::add_rule), fuer Freigaben: zusaetzlich
    /// `@@||domain^`, `$important` und URLs (Host wird genommen).
    pub fn add_allow_rule(&mut self, line: &str) {
        let table = self.own_mut();
        let mut any = false;
        for_each_rule(line, |domain| {
            table.insert(domain.as_bytes(), 0);
            any = true;
        });
        if !any {
            if let Some(domain) = parse_allow_rule(line) {
                table.insert(domain.as_bytes(), 0);
            }
        }
    }

    /// Alle Zeilen von `text` per [`add_allow_rule`](Self::add_allow_rule).
    pub fn add_allow_rules(&mut self, text: &str) {
        for line in text.lines() {
            self.add_allow_rule(line);
        }
    }

    fn own_mut(&mut self) -> &mut Table {
        if let Inner::View(view) = &self.inner {
            let mut table = Table::default();
            let flag = 1u64 << view.bit;
            let source = &view.index.table;
            for &at in source.slots.iter() {
                if source.mask(at) & flag != 0 {
                    table.insert(source.name(at), 0);
                }
            }
            self.inner = Inner::Own(table);
        }
        match &mut self.inner {
            Inner::Own(table) => table,
            Inner::View(_) => unreachable!("view replaced above"),
        }
    }

    /// Wachstums-Reserve freigeben, wenn die Menge fertig ist.
    pub fn shrink_to_fit(&mut self) {
        if let Inner::Own(table) = &mut self.inner {
            table.shrink_to_fit();
        }
    }

    /// Heap-Bytes dieser Menge; eine Sicht zaehlt 0 (Index separat).
    pub fn heap_bytes(&self) -> usize {
        match &self.inner {
            Inner::Own(table) => table.heap_bytes(),
            Inner::View(_) => 0,
        }
    }

    /// Index und Bit, falls die Menge eine Sicht ist.
    pub(crate) fn view(&self) -> Option<(&Arc<FeedIndex>, u8)> {
        match &self.inner {
            Inner::View(view) => Some((&view.index, view.bit)),
            Inner::Own(_) => None,
        }
    }

    /// Number of distinct domains in the set.
    pub fn len(&self) -> usize {
        match &self.inner {
            Inner::Own(table) => table.slots.len(),
            Inner::View(view) => view.len,
        }
    }

    /// Whether the set holds no domains.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn contains(&self, name: &str) -> bool {
        match &self.inner {
            Inner::Own(table) => table.find(name.as_bytes()).is_some(),
            Inner::View(view) => view
                .index
                .table
                .find(name.as_bytes())
                .is_some_and(|at| view.index.table.mask(at) & (1u64 << view.bit) != 0),
        }
    }

    /// Whether `name` is blocked: true when the normalised name equals a stored
    /// domain or is a sub-domain of one.
    pub fn blocks(&self, name: &str) -> bool {
        self.matching(name).is_some()
    }

    /// The stored rule that blocks `name` — the name itself or the parent domain
    /// it is a sub-domain of — or `None` if nothing matches. This is the "why"
    /// behind a block: for `ad.doubleclick.net` it returns `doubleclick.net`.
    pub fn matching(&self, name: &str) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        self.matching_normalised(&normalise(name))
            .map(str::to_owned)
    }

    /// [`matching`](Self::matching) for a name already passed through
    /// [`normalise`], so a caller checking many sets normalises once.
    pub(crate) fn matching_normalised<'a>(&self, name: &'a str) -> Option<&'a str> {
        if self.is_empty() || name.is_empty() {
            return None;
        }

        // Check the full name, then each parent suffix: for `a.b.example.com`
        // try `a.b.example.com`, `b.example.com`, `example.com`, `com`.
        let mut candidate = name;
        loop {
            if self.contains(candidate) {
                return Some(candidate);
            }
            // No dot left means no parent suffix to try, so nothing matched.
            let dot = candidate.find('.')?;
            candidate = &candidate[dot + 1..];
        }
    }

    /// [`blocks`](Self::blocks) for an already normalised name.
    pub(crate) fn blocks_normalised(&self, name: &str) -> bool {
        self.matching_normalised(name).is_some()
    }
}

/// Parse one block-list line into a normalised domain, or `None` if the line
/// carries no rule. Accepts three common formats:
///
/// - a bare domain: `doubleclick.net`
/// - a hosts-file line: `0.0.0.0 doubleclick.net` (the address is dropped)
/// - an Adblock-style host rule: `||doubleclick.net^`
///
/// Blank lines and comments (`#` or `!`) yield `None`, as do lines that do not
/// look like a plain host name (anything with a path, wildcard or option is
/// left for a richer rule engine in a later milestone). A hosts line naming
/// several hosts yields the first; [`DomainSet::add_rule`] keeps them all.
pub fn parse_rule(line: &str) -> Option<String> {
    let mut first = None;
    for_each_rule(line, |domain| {
        if first.is_none() {
            first = Some(domain);
        }
    });
    first
}

/// Eine Freigabe-Zeile als Domain: alles was [`parse_rule`] kennt, dazu
/// Adblock-Ausnahmen (`@@||domain^`, `@@||domain^$important`) und URLs (`https://www.example.com/pfad` ergibt `www.example.com`).
/// Optionen die den Geltungsbereich einschraenken (`$client=`, `$dnstype=` ...)
/// werden abgelehnt, damit eine Freigabe nie breiter wirkt als gemeint.
pub fn parse_allow_rule(line: &str) -> Option<String> {
    let line = strip_inline_comment(line.trim_start_matches('\u{FEFF}')).trim();
    if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
        return None;
    }
    let exception = line.strip_prefix("@@");
    let line = exception.unwrap_or(line);
    let line = match line.split_once('$') {
        // `||x^$important` ohne `@@` ist eine Sperre.
        Some(_) if exception.is_none() => return None,
        Some((rule, options)) => {
            let harmless = options
                .split(',')
                .all(|option| matches!(option.trim(), "important" | "all"));
            if !harmless {
                return None;
            }
            rule
        }
        None => line,
    };
    if let Some(rest) = line.strip_prefix("||") {
        let domain = rest.strip_suffix('^').unwrap_or(rest);
        return accept_host(domain);
    }
    if let Some(host) = url_host(line) {
        return accept_host(host);
    }
    parse_rule(line)
}

/// Host aus einer URL (`scheme://[user@]host[:port][/...]`), sonst `None`.
fn url_host(line: &str) -> Option<&str> {
    let (scheme, rest) = line.split_once("://")?;
    if scheme.is_empty() || !scheme.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    // `\` gilt im Browser wie `/`.
    let authority = rest.split(['/', '\\', '?', '#']).next()?;
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    // IPv6-Literal: kein Domainname.
    if host.starts_with('[') {
        return None;
    }
    let host = host.split_once(':').map_or(host, |(h, _)| h);
    (!host.is_empty()).then_some(host)
}

/// Every domain on one rule line, in order. Strips a UTF-8 BOM and an inline
/// ` # comment`; a hosts line yields each host after the address.
fn for_each_rule(line: &str, mut emit: impl FnMut(String)) {
    let line = strip_inline_comment(line.trim_start_matches('\u{FEFF}')).trim();
    if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
        return;
    }

    // Adblock host rule: ||domain^ (no path, no options).
    if let Some(rest) = line.strip_prefix("||") {
        let domain = rest.strip_suffix('^').unwrap_or(rest);
        if let Some(domain) = accept_host(domain) {
            emit(domain);
        }
        return;
    }

    // Hosts-file line: an address followed by one or more names, minus the
    // loopback aliases a hosts file usually carries.
    let mut fields = line.split_whitespace();
    let Some(first) = fields.next() else {
        return;
    };
    let mut hosts = fields.peekable();
    if hosts.peek().is_none() {
        if let Some(domain) = accept_host(first) {
            emit(domain);
        }
        return;
    }
    // More than one field but no leading address: not a host line.
    if !is_ip_like(first) {
        return;
    }
    for host in hosts {
        if matches!(
            host,
            "localhost" | "localhost.localdomain" | "broadcasthost"
        ) {
            continue;
        }
        if let Some(domain) = accept_host(host) {
            emit(domain);
        }
    }
}

/// Cut a `#` comment that follows whitespace. A `#` inside a token (adblock
/// `##` cosmetic rules) is left alone, so such a line stays unparseable.
fn strip_inline_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'#' && index > 0 && bytes[index - 1].is_ascii_whitespace() {
            return &line[..index];
        }
    }
    line
}

/// Accept `host` as a block rule if it is a plausible domain name, returning it
/// normalised. Rejects anything with a path, port, wildcard or illegal label
/// so a malformed line never becomes an over-broad rule.
pub(crate) fn accept_host(host: &str) -> Option<String> {
    let host = normalise(host);
    // Queries are matched in ASCII (punycode), so a rule typed with umlauts is
    // stored the same way.
    let host = if host.is_ascii() {
        host
    } else {
        idna::domain_to_ascii(&host).ok()?
    };
    // Max. DNS-Namenslaenge.
    if host.is_empty() || host.len() > 253 || !host.contains('.') {
        return None;
    }
    let valid = host.split('.').all(|label| {
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    });
    valid.then_some(host)
}

/// Lower-case `name` and strip a trailing dot and a leading `*.` wildcard so
/// stored rules and queried names compare directly.
pub(crate) fn normalise(name: &str) -> String {
    let name = name.trim().trim_end_matches('.');
    let name = name.strip_prefix("*.").unwrap_or(name);
    name.to_ascii_lowercase()
}

/// Whether `field` looks like the address column of a hosts-file line.
fn is_ip_like(field: &str) -> bool {
    field.parse::<std::net::IpAddr>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_rules_accept_exception_syntax_and_urls() {
        for (line, want) in [
            ("example.com", "example.com"),
            ("Example.COM.", "example.com"),
            ("*.example.com", "example.com"),
            ("||example.com^", "example.com"),
            ("@@||example.com^", "example.com"),
            ("@@||example.com^$important", "example.com"),
            ("@@||Sub.Example.com^", "sub.example.com"),
            ("https://www.example.com/pfad?x=1", "www.example.com"),
            ("http://user@example.com:8080/", "example.com"),
            ("HTTPS://Example.com", "example.com"),
            ("bücher.example", "xn--bcher-kva.example"),
            ("https://bücher.example/", "xn--bcher-kva.example"),
            ("0.0.0.0 example.com", "example.com"),
            ("https://evil.example\\@good.example/", "evil.example"),
        ] {
            assert_eq!(parse_allow_rule(line).as_deref(), Some(want), "{line}");
        }
        for line in [
            "",
            "# comment",
            "@@||example.com^$client=10.0.0.1",
            "@@||example.com^$dnstype=A",
            "https://[2001:db8::1]/",
            "||example.com^$important",
            "||example.com^$all",
            "not a domain",
        ] {
            assert_eq!(parse_allow_rule(line), None, "{line}");
        }
    }

    #[test]
    fn allow_set_matches_what_the_user_typed() {
        let mut set = DomainSet::new();
        set.add_allow_rules(
            "@@||adblock.example^\nhttps://www.url.example/a/b\n0.0.0.0 h1.example h2.example\n",
        );
        assert!(set.blocks("adblock.example"));
        assert!(set.blocks("cdn.adblock.example"));
        assert!(set.blocks("www.url.example"));
        assert!(set.blocks("h1.example"));
        assert!(set.blocks("h2.example"), "every host of a hosts line");
        assert!(!set.blocks("url.example"), "only the URL's host");
    }

    #[test]
    fn block_rules_never_take_an_exception_line_as_a_block() {
        let set = DomainSet::from_rules("@@||allowed.example^\n@@||x.example^$important\n");
        assert!(set.is_empty(), "an @@ line is an exception, never a block");
        assert_eq!(
            parse_rule("https://evil.example/x"),
            None,
            "URL lists stay strict"
        );
    }

    #[test]
    fn a_rule_with_umlauts_matches_its_punycode_query() {
        let set = DomainSet::from_rules(
            "bücher.example
",
        );
        assert!(set.blocks("xn--bcher-kva.example"));
        assert!(set.blocks("shop.xn--bcher-kva.example"));
    }

    #[test]
    fn matches_domain_and_subdomains() {
        let set = DomainSet::from_rules("doubleclick.net\n");
        assert!(set.blocks("doubleclick.net"));
        assert!(set.blocks("ad.doubleclick.net"));
        assert!(set.blocks("a.b.doubleclick.net"));
        assert!(set.blocks("DOUBLECLICK.NET"));
        assert!(set.blocks("ad.doubleclick.net.")); // trailing dot
    }

    #[test]
    fn does_not_match_unrelated_or_partial_names() {
        let set = DomainSet::from_rules("doubleclick.net\n");
        assert!(!set.blocks("example.com"));
        assert!(!set.blocks("net"));
        // A name that merely ends with the text but not on a label boundary.
        assert!(!set.blocks("faveddoubleclick.net"));
        // A blocked name appearing as a left-hand label must not match.
        assert!(!set.blocks("doubleclick.net.evil.com"));
    }

    #[test]
    fn empty_set_blocks_nothing() {
        let set = DomainSet::new();
        assert!(set.is_empty());
        assert!(!set.blocks("doubleclick.net"));
        assert_eq!(set.matching("doubleclick.net"), None);
    }

    #[test]
    fn matching_returns_the_rule_that_hit() {
        let set = DomainSet::from_rules("doubleclick.net\n");
        assert_eq!(
            set.matching("doubleclick.net").as_deref(),
            Some("doubleclick.net")
        );
        // A sub-domain reports the parent rule, not the queried name.
        assert_eq!(
            set.matching("ad.doubleclick.net").as_deref(),
            Some("doubleclick.net")
        );
        assert_eq!(set.matching("example.com"), None);
    }

    #[test]
    fn parses_the_three_line_formats() {
        assert_eq!(
            parse_rule("doubleclick.net"),
            Some("doubleclick.net".into())
        );
        assert_eq!(
            parse_rule("0.0.0.0 ads.example.com"),
            Some("ads.example.com".into())
        );
        assert_eq!(
            parse_rule("127.0.0.1\ttracker.example.net"),
            Some("tracker.example.net".into())
        );
        assert_eq!(
            parse_rule("||analytics.example.org^"),
            Some("analytics.example.org".into())
        );
    }

    #[test]
    fn skips_comments_blanks_and_loopback() {
        assert_eq!(parse_rule(""), None);
        assert_eq!(parse_rule("   "), None);
        assert_eq!(parse_rule("# a comment"), None);
        assert_eq!(parse_rule("! adblock comment"), None);
        assert_eq!(parse_rule("127.0.0.1 localhost"), None);
        assert_eq!(parse_rule("::1 localhost"), None);
    }

    #[test]
    fn rejects_malformed_or_overbroad_hosts() {
        assert_eq!(parse_rule("com"), None); // no dot, would block a whole TLD
        assert_eq!(parse_rule("ads.example.com/path"), None);
        assert_eq!(parse_rule("ads example com bad"), None);
        assert_eq!(parse_rule("-bad.example.com"), None);
        assert_eq!(parse_rule("bad-.example.com"), None);
        let long = format!("{}.com", vec!["a".repeat(60); 5].join("."));
        assert_eq!(parse_rule(&long), None);
    }

    #[test]
    fn hosts_line_inline_comment_is_cut() {
        assert_eq!(
            parse_rule("0.0.0.0 ads.example.com # tracker"),
            Some("ads.example.com".into())
        );
        assert_eq!(
            parse_rule("ads.example.com\t# note"),
            Some("ads.example.com".into())
        );
        // A cosmetic adblock rule is not turned into a domain block.
        assert_eq!(parse_rule("example.com##.banner"), None);
    }

    #[test]
    fn hosts_line_keeps_every_host() {
        let set = DomainSet::from_rules("0.0.0.0 a.example b.example c.example # three\n");
        assert_eq!(set.len(), 3);
        assert!(set.blocks("a.example"));
        assert!(set.blocks("b.example"));
        assert!(set.blocks("c.example"));
        assert_eq!(
            parse_rule("127.0.0.1 localhost a.example"),
            Some("a.example".into())
        );
    }

    #[test]
    fn utf8_bom_is_stripped() {
        let set = DomainSet::from_rules("\u{FEFF}first.example\nsecond.example\n");
        assert!(set.blocks("first.example"));
        assert_eq!(
            parse_rule("\u{FEFF}0.0.0.0 bom.example"),
            Some("bom.example".into())
        );
    }

    fn index(feeds: &[&str]) -> Arc<FeedIndex> {
        let mut builder = FeedIndexBuilder::new(feeds.len(), 0, 0);
        for (bit, text) in feeds.iter().enumerate() {
            for line in text.lines() {
                builder.add_rule(bit, line);
            }
        }
        builder.finish()
    }

    #[test]
    fn feed_index_stores_shared_domains_once() {
        let index = index(&[
            "a.example
shared.example
",
            "shared.example
b.example
",
        ]);
        assert_eq!(index.len(), 3);
        let first = index.view(0);
        let second = index.view(1);
        assert_eq!(first.len(), 2);
        assert_eq!(second.len(), 2);
        assert!(first.blocks("x.a.example"));
        assert!(!first.blocks("b.example"));
        assert!(second.blocks("b.example"));
        assert!(first.blocks("shared.example") && second.blocks("shared.example"));
        assert_eq!(
            first.matching("deep.x.a.example").as_deref(),
            Some("a.example")
        );
    }

    #[test]
    fn feed_index_counts_duplicates_within_a_feed_once() {
        let index = index(&["dup.example
0.0.0.0 dup.example
||dup.example^
"]);
        assert_eq!(index.view(0).len(), 1);
    }

    #[test]
    fn feed_index_reports_the_longest_rule_per_feed() {
        let index = index(&[
            "example.com
",
            "ads.example.com
",
        ]);
        let masks = index.suffix_masks("x.ads.example.com");
        assert_eq!(masks.rule(0), Some("example.com"));
        assert_eq!(masks.rule(1), Some("ads.example.com"));
        assert_eq!(index.suffix_masks("other.org").rule(0), None);
    }

    #[test]
    fn feed_index_handles_wide_masks() {
        let feeds: Vec<String> = (0..FEED_INDEX_MAX)
            .map(|i| {
                format!(
                    "f{i}.example
all.example
"
                )
            })
            .collect();
        let refs: Vec<&str> = feeds.iter().map(String::as_str).collect();
        let index = index(&refs);
        for bit in 0..FEED_INDEX_MAX {
            let view = index.view(bit);
            assert!(view.blocks(&format!("f{bit}.example")), "feed {bit}");
            assert!(view.blocks("all.example"));
            assert!(!view.blocks(&format!("f{}.example", (bit + 1) % FEED_INDEX_MAX)));
            assert_eq!(view.len(), 2);
        }
        assert_eq!(index.len(), FEED_INDEX_MAX + 1);
    }

    #[test]
    fn adding_to_a_view_copies_only_its_feed() {
        let index = index(&[
            "a.example
",
            "b.example
",
        ]);
        let mut set = index.view(0);
        set.add_rule("c.example");
        assert!(set.blocks("a.example") && set.blocks("c.example"));
        assert!(!set.blocks("b.example"));
        assert_eq!(set.len(), 2);
        assert!(!index.view(0).blocks("c.example"), "index stays unchanged");
    }

    #[test]
    fn compact_set_is_smaller_than_a_string_set() {
        let text: String = (0..10_000)
            .map(|i| {
                format!(
                    "host{i}.tracker-example.com
"
                )
            })
            .collect();
        let set = DomainSet::from_rules(&text);
        assert_eq!(set.len(), 10_000);
        // HashSet<String>: >= 24 B Header + 32 B Heap + Slot je Eintrag.
        assert!(set.heap_bytes() < 10_000 * 40, "{}", set.heap_bytes());
    }

    #[test]
    fn from_rules_counts_distinct_domains() {
        let set = DomainSet::from_rules("a.example\n# comment\n\nb.example\na.example\n");
        assert_eq!(set.len(), 2);
    }
}
