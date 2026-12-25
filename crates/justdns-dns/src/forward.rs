// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Conditional Forwarding: chosen zones (or the reverse zones of a network) are
//! answered by their own resolvers instead of the normal upstream pool.
//!
//! Rules are validated and compiled into a [`ForwardTable`] that the pipeline
//! reads through an `ArcSwap`, so a rule change is one pointer swap. A small,
//! bounded PTR cache names private clients from network rules for the log.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use futures_util::future::BoxFuture;
use hickory_proto::ProtoError;
use hickory_proto::op::DnsResponse;
use hickory_proto::rr::{Name, RData, RecordType};
use justdns_clients::{ClientMatch, ClientResolver, Device, parse_target};
use justdns_config::{ForwardKind, ForwardProtocol, ForwardRule, ForwardTarget};
use serde::Serialize;

use crate::client::UpstreamClient;
use crate::observer::DnssecStatus;
use crate::router::Resolved;
use crate::upstream::Upstream;

/// Per-target deadline.
pub const TARGET_TIMEOUT: Duration = Duration::from_secs(2);
/// Deadline for one forwarded lookup across all targets.
pub const OVERALL_TIMEOUT: Duration = Duration::from_secs(4);
/// Most targets a rule may list.
pub const MAX_TARGETS: usize = 4;
/// Most reverse zones one network rule may expand to.
pub const MAX_REVERSE_ZONES: usize = 256;
/// Most rules the table accepts (bounded memory).
pub const MAX_RULES: usize = 512;
const MAX_SCOPE_ENTRIES: usize = 256;
const MAX_NAME_LEN: usize = 64;
const MAX_NOTE_LEN: usize = 500;

/// PTR cache bounds.
const PTR_CAPACITY: usize = 4096;
const PTR_MIN_TTL: Duration = Duration::from_secs(300);
const PTR_MAX_TTL: Duration = Duration::from_secs(86_400);
const PTR_NEGATIVE_TTL: Duration = Duration::from_secs(600);
const PTR_MAX_INFLIGHT: usize = 16;

/// One forwarding resolver, object-safe so tests can stand in for the network.
pub trait ForwardResolve: Send + Sync {
    fn lookup(
        &self,
        name: Name,
        record_type: RecordType,
    ) -> BoxFuture<'_, Result<(DnsResponse, Option<DnssecStatus>), ProtoError>>;
}

impl ForwardResolve for UpstreamClient {
    fn lookup(
        &self,
        name: Name,
        record_type: RecordType,
    ) -> BoxFuture<'_, Result<(DnsResponse, Option<DnssecStatus>), ProtoError>> {
        Box::pin(self.query(name, record_type))
    }
}

/// A parsed, validated target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetSpec {
    pub upstream: Upstream,
    pub doh_path: Option<String>,
    /// Display label, e.g. `10.0.0.53` or `dns.lan (10.0.0.53, DoT)`.
    pub label: Arc<str>,
}

/// Builds the resolver for a target; `dnssec` is the rule's validation switch.
pub type TargetFactory<'a> =
    &'a (dyn Fn(&TargetSpec, bool) -> Arc<dyn ForwardResolve> + Send + Sync);

/// The real network client for a target.
pub fn network_target(spec: &TargetSpec, dnssec: bool) -> Arc<dyn ForwardResolve> {
    Arc::new(UpstreamClient::with_doh_path(
        &spec.upstream,
        Arc::new(AtomicBool::new(dnssec)),
        spec.doh_path.as_deref(),
    ))
}

struct CompiledTarget {
    resolver: Arc<dyn ForwardResolve>,
    label: Arc<str>,
}

/// One compiled rule as the pipeline uses it.
pub struct CompiledRule {
    pub id: String,
    /// Rule name, or its zone/network when the name is empty.
    pub label: Arc<str>,
    /// Resolver label for the query log: `forward:<label>`.
    pub log_label: Arc<str>,
    /// Cache scope: rule id plus a hash of what shapes the answer.
    pub cache_scope: Arc<str>,
    pub filter: bool,
    pub dnssec: bool,
    names_in_log: bool,
    devices: Vec<String>,
    groups: Vec<String>,
    network: Option<ClientMatch>,
    targets: Vec<CompiledTarget>,
    /// The targets' addresses. A query coming from one of them is never sent
    /// back to it: a router that uses JustDNS as its upstream would loop.
    target_ips: Vec<IpAddr>,
}

impl CompiledRule {
    /// 0 = device scope, 1 = group scope, 2 = all clients; `None` = not for this client.
    fn rank(&self, device: Option<&Device>, client: IpAddr) -> Option<u8> {
        if self.target_ips.contains(&client) {
            return None;
        }
        if self.devices.is_empty() && self.groups.is_empty() {
            return Some(2);
        }
        let device = device?;
        if self.devices.contains(&device.target) {
            return Some(0);
        }
        match &device.group {
            Some(group) if self.groups.iter().any(|g| g == group) => Some(1),
            _ => None,
        }
    }

    /// Resolve through the targets in order, [`TARGET_TIMEOUT`] each and
    /// [`OVERALL_TIMEOUT`] in total. `resolver` on the answer is the target label.
    pub async fn resolve(
        &self,
        name: Name,
        record_type: RecordType,
    ) -> Result<Resolved, ProtoError> {
        let lookup = async {
            let mut last = ProtoError::from("no forwarding targets");
            for target in &self.targets {
                match tokio::time::timeout(
                    TARGET_TIMEOUT,
                    target.resolver.lookup(name.clone(), record_type),
                )
                .await
                {
                    Ok(Ok((response, dnssec))) => {
                        return Ok(Resolved::new(response, Some(target.label.clone()), dnssec));
                    }
                    Ok(Err(error)) => last = error,
                    Err(_) => last = ProtoError::from("forwarding target timed out"),
                }
            }
            Err(last)
        };
        tokio::time::timeout(OVERALL_TIMEOUT, lookup)
            .await
            .unwrap_or_else(|_| Err(ProtoError::from("forwarded lookup timed out")))
    }
}

/// The compiled lookup: zone (no trailing dot) to its rules, best scope first.
#[derive(Default)]
pub struct ForwardTable {
    enabled: bool,
    zones: HashMap<String, Vec<Arc<CompiledRule>>>,
    clients: Option<ClientResolver>,
    has_ptr_rules: bool,
    rule_count: usize,
}

impl ForwardTable {
    /// Compile `rules` with real network targets.
    pub fn compile(rules: &[ForwardRule], enabled: bool, devices: Vec<Device>) -> Self {
        Self::compile_with(rules, enabled, devices, &network_target)
    }

    /// Compile with a custom target factory. Disabled or invalid rules are
    /// skipped; a disabled module compiles to an empty table.
    pub fn compile_with(
        rules: &[ForwardRule],
        enabled: bool,
        devices: Vec<Device>,
        make: TargetFactory<'_>,
    ) -> Self {
        let mut table = Self {
            enabled,
            ..Self::default()
        };
        if !enabled {
            return table;
        }
        let mut scoped = false;
        for rule in rules.iter().filter(|rule| rule.enabled).take(MAX_RULES) {
            let rule = match normalize_rule(rule) {
                Ok(rule) => rule,
                Err(error) => {
                    tracing::warn!(id = %rule.id, %error, "skipping invalid forwarding rule");
                    continue;
                }
            };
            let Ok(zones) = rule_zones(&rule) else {
                continue;
            };
            let specs: Vec<TargetSpec> = rule
                .targets
                .iter()
                .filter_map(|target| parse_target_spec(target).ok())
                .collect();
            let label = display_label(&rule);
            let compiled = Arc::new(CompiledRule {
                log_label: Arc::from(format!("forward:{label}")),
                label: Arc::from(label),
                cache_scope: Arc::from(format!("fwd:{}:{:x}", rule.id, answer_hash(&rule))),
                filter: rule.filter,
                dnssec: rule.dnssec,
                names_in_log: rule.kind == ForwardKind::Network && rule.names_in_log,
                network: (rule.kind == ForwardKind::Network)
                    .then(|| parse_target(&rule.network))
                    .flatten(),
                targets: specs
                    .iter()
                    .map(|spec| CompiledTarget {
                        resolver: make(spec, rule.dnssec),
                        label: spec.label.clone(),
                    })
                    .collect(),
                target_ips: specs
                    .iter()
                    .map(|spec| spec.upstream.address.to_canonical())
                    .collect(),
                devices: rule.devices.clone(),
                groups: rule.groups.clone(),
                id: rule.id.clone(),
            });
            scoped |= !compiled.devices.is_empty() || !compiled.groups.is_empty();
            table.has_ptr_rules |= compiled.names_in_log;
            table.rule_count += 1;
            for zone in zones {
                table.zones.entry(zone).or_default().push(compiled.clone());
            }
        }
        // Stable: equal scope keeps the configured order.
        for rules in table.zones.values_mut() {
            rules.sort_by_key(|rule| {
                if !rule.devices.is_empty() {
                    0
                } else if !rule.groups.is_empty() {
                    1
                } else {
                    2
                }
            });
        }
        if scoped {
            table.clients = Some(ClientResolver::new(devices));
        }
        table
    }

    /// Number of active rules.
    pub fn len(&self) -> usize {
        self.rule_count
    }

    pub fn is_empty(&self) -> bool {
        self.rule_count == 0
    }

    /// The rule for `name` (lowercase ASCII, trailing dot optional) asked by
    /// `client`. Longest zone wins; on one zone device beats group beats all.
    pub fn lookup(&self, name: &str, client: IpAddr) -> Option<Arc<CompiledRule>> {
        if !self.enabled || self.zones.is_empty() {
            return None;
        }
        let client = client.to_canonical();
        let mut device: Option<Option<&Device>> = None;
        let mut rest = name.trim_end_matches('.');
        loop {
            if let Some(rules) = self.zones.get(rest) {
                let device = *device.get_or_insert_with(|| {
                    self.clients
                        .as_ref()
                        .and_then(|clients| clients.resolve(client))
                });
                let best = rules
                    .iter()
                    .filter_map(|rule| rule.rank(device, client).map(|rank| (rank, rule)))
                    .min_by_key(|(rank, _)| *rank);
                if let Some((_, rule)) = best {
                    return Some(rule.clone());
                }
            }
            let dot = rest.find('.')?;
            rest = &rest[dot + 1..];
        }
    }

    /// The network rule naming `ip` in the log, ignoring client scope.
    fn ptr_rule(&self, ip: IpAddr) -> Option<Arc<CompiledRule>> {
        if !self.enabled || !self.has_ptr_rules {
            return None;
        }
        let reverse = reverse_name(ip);
        let mut rest = reverse.as_str();
        loop {
            if let Some(rule) = self
                .zones
                .get(rest)
                .and_then(|rules| rules.iter().find(|rule| rule.names_in_log))
            {
                return Some(rule.clone());
            }
            let dot = rest.find('.')?;
            rest = &rest[dot + 1..];
        }
    }

    /// A network rule (any, enabled) covering `ip`, for the test endpoint.
    fn network_rule_for(&self, ip: IpAddr) -> Option<Arc<CompiledRule>> {
        if !self.enabled {
            return None;
        }
        let reverse = reverse_name(ip);
        let mut rest = reverse.as_str();
        loop {
            if let Some(rule) = self
                .zones
                .get(rest)
                .and_then(|rules| rules.iter().find(|rule| rule.network.is_some()))
            {
                return Some(rule.clone());
            }
            let dot = rest.find('.')?;
            rest = &rest[dot + 1..];
        }
    }
}

/// Live handle shared by the pipeline and the web layer.
pub struct Forwarder {
    table: ArcSwap<ForwardTable>,
    fingerprint: Mutex<u64>,
    ptr: Arc<PtrCache>,
}

impl Default for Forwarder {
    fn default() -> Self {
        Self::new()
    }
}

impl Forwarder {
    pub fn new() -> Self {
        Self {
            table: ArcSwap::from_pointee(ForwardTable::default()),
            fingerprint: Mutex::new(0),
            ptr: Arc::new(PtrCache::default()),
        }
    }

    /// Recompile from the settings and devices; a no-op when nothing relevant changed.
    pub fn publish(&self, rules: &[ForwardRule], enabled: bool, devices: Vec<Device>) {
        let mut hasher = DefaultHasher::new();
        enabled.hash(&mut hasher);
        // stabil: ForwardRule + alle Felder leiten Debug ab
        format!("{rules:?}").hash(&mut hasher);
        if rules
            .iter()
            .any(|r| !r.devices.is_empty() || !r.groups.is_empty())
        {
            for device in &devices {
                device.target.hash(&mut hasher);
                device.group.hash(&mut hasher);
            }
        }
        let fingerprint = hasher.finish() | 1;
        let mut last = self
            .fingerprint
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *last == fingerprint {
            return;
        }
        *last = fingerprint;
        let table = ForwardTable::compile(rules, enabled, devices);
        tracing::info!(
            rules = table.len(),
            enabled,
            "conditional forwarding table published"
        );
        self.table.store(Arc::new(table));
        self.ptr.clear();
    }

    /// Swap in a prebuilt table (tests, custom targets).
    pub fn store(&self, table: ForwardTable) {
        *self
            .fingerprint
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = 0;
        self.table.store(Arc::new(table));
        self.ptr.clear();
    }

    /// The current table.
    pub fn table(&self) -> Arc<ForwardTable> {
        self.table.load_full()
    }

    /// See [`ForwardTable::lookup`].
    pub fn lookup(&self, name: &str, client: IpAddr) -> Option<Arc<CompiledRule>> {
        self.table.load().lookup(name, client)
    }

    /// The cached PTR name of `ip`, when a network rule with `namesInLog`
    /// covers it. A miss (or a stale entry) queues a background lookup.
    pub fn ptr_name(&self, ip: IpAddr) -> Option<String> {
        let ip = ip.to_canonical();
        if !is_local_address(ip) {
            return None;
        }
        let (name, fresh) = match self.ptr.get(ip) {
            Some((name, fresh)) => (name, fresh),
            None => (None, false),
        };
        if !fresh {
            self.prefetch(ip);
        }
        name.map(|name| name.to_string())
    }

    /// Queue a PTR lookup for `ip` when it is uncached. Never blocks on the
    /// network; call freely from the query path.
    pub fn note_client(&self, ip: IpAddr) {
        let ip = ip.to_canonical();
        if !self.table.load().has_ptr_rules || !is_local_address(ip) {
            return;
        }
        if !matches!(self.ptr.get(ip), Some((_, true))) {
            self.prefetch(ip);
        }
    }

    fn prefetch(&self, ip: IpAddr) {
        let Some(rule) = self.table.load().ptr_rule(ip) else {
            return;
        };
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        if !self.ptr.begin(ip) {
            return;
        }
        let cache = self.ptr.clone();
        handle.spawn(async move {
            let (name, ttl) = lookup_ptr(&rule, ip).await;
            cache.finish(ip, name, ttl);
        });
    }
}

/// One PTR lookup through `rule`: the name and how long to keep it.
async fn lookup_ptr(rule: &CompiledRule, ip: IpAddr) -> (Option<Arc<str>>, Duration) {
    let Ok(name) = Name::from_ascii(format!("{}.", reverse_name(ip))) else {
        return (None, PTR_NEGATIVE_TTL);
    };
    match rule.resolve(name, RecordType::PTR).await {
        Ok(resolved) => {
            let found = resolved
                .response
                .answers
                .iter()
                .find_map(|record| match &record.data {
                    RData::PTR(ptr) => Some((ptr.0.to_ascii(), record.ttl)),
                    _ => None,
                });
            match found {
                Some((host, ttl)) => {
                    let host = host.trim_end_matches('.').to_owned();
                    let ttl = Duration::from_secs(u64::from(ttl)).clamp(PTR_MIN_TTL, PTR_MAX_TTL);
                    if host.is_empty() {
                        (None, PTR_NEGATIVE_TTL)
                    } else {
                        (Some(Arc::from(host)), ttl)
                    }
                }
                None => (None, PTR_NEGATIVE_TTL),
            }
        }
        Err(_) => (None, PTR_NEGATIVE_TTL),
    }
}

struct PtrEntry {
    name: Option<Arc<str>>,
    expires: Instant,
}

/// Bounded PTR name cache with in-flight dedupe.
#[derive(Default)]
struct PtrCache {
    entries: Mutex<HashMap<IpAddr, PtrEntry>>,
    inflight: Mutex<HashSet<IpAddr>>,
}

impl PtrCache {
    /// The cached name and whether it is still fresh.
    fn get(&self, ip: IpAddr) -> Option<(Option<Arc<str>>, bool)> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        entries
            .get(&ip)
            .map(|entry| (entry.name.clone(), entry.expires > Instant::now()))
    }

    /// Claim a lookup slot; false when already running or too many are.
    fn begin(&self, ip: IpAddr) -> bool {
        let mut inflight = self
            .inflight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if inflight.len() >= PTR_MAX_INFLIGHT {
            return false;
        }
        inflight.insert(ip)
    }

    fn finish(&self, ip: IpAddr, name: Option<Arc<str>>, ttl: Duration) {
        self.insert(ip, name, ttl);
        self.inflight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&ip);
    }

    fn insert(&self, ip: IpAddr, name: Option<Arc<str>>, ttl: Duration) {
        let now = Instant::now();
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if entries.len() >= PTR_CAPACITY && !entries.contains_key(&ip) {
            entries.retain(|_, entry| entry.expires > now);
            if entries.len() >= PTR_CAPACITY {
                if let Some(oldest) = entries
                    .iter()
                    .min_by_key(|(_, entry)| entry.expires)
                    .map(|(ip, _)| *ip)
                {
                    entries.remove(&oldest);
                }
            }
        }
        entries.insert(
            ip,
            PtrEntry {
                name,
                expires: now + ttl,
            },
        );
    }

    fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.lock().unwrap().len()
    }
}

/// Private, ULA or link-local: the only addresses named from PTR.
pub fn is_local_address(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// The reverse lookup name of `ip`, without trailing dot.
pub fn reverse_name(ip: IpAddr) -> String {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, c, d] = v4.octets();
            format!("{d}.{c}.{b}.{a}.in-addr.arpa")
        }
        IpAddr::V6(v6) => {
            let mut out = String::with_capacity(72);
            for byte in v6.octets().iter().rev() {
                out.push(nibble(byte & 0x0f));
                out.push('.');
                out.push(nibble(byte >> 4));
                out.push('.');
            }
            out.push_str("ip6.arpa");
            out
        }
    }
}

fn nibble(value: u8) -> char {
    char::from_digit(u32::from(value), 16).unwrap_or('0')
}

/// The reverse zones a CIDR covers. IPv4 needs /8 or longer and is enumerated
/// per octet boundary (a /20 gives sixteen /24 zones); IPv6 needs /16 or longer
/// and is rounded up to whole nibbles. At most [`MAX_REVERSE_ZONES`] zones.
pub fn reverse_zones(network: &str) -> Result<Vec<String>, String> {
    let Some(ClientMatch::Net { base, prefix }) = parse_cidr(network) else {
        return Err(format!("invalid network: {network}"));
    };
    match base {
        IpAddr::V4(v4) => {
            if prefix < 8 {
                return Err("IPv4 network must be /8 or longer".to_owned());
            }
            let octets = usize::from(prefix.div_ceil(8));
            let spare = (octets as u32) * 8 - u32::from(prefix);
            let count = 1usize << spare;
            if count > MAX_REVERSE_ZONES {
                return Err("network expands to too many reverse zones".to_owned());
            }
            let base = u32::from(v4);
            let step_shift = 32 - (octets as u32) * 8;
            Ok((0..count as u32)
                .map(|i| {
                    let addr = base.wrapping_add(i.checked_shl(step_shift).unwrap_or(0));
                    let bytes = addr.to_be_bytes();
                    let mut labels: Vec<String> =
                        bytes[..octets].iter().rev().map(u8::to_string).collect();
                    labels.push("in-addr.arpa".to_owned());
                    labels.join(".")
                })
                .collect())
        }
        IpAddr::V6(v6) => {
            if prefix < 16 {
                return Err("IPv6 network must be /16 or longer".to_owned());
            }
            let nibbles = usize::from(prefix.div_ceil(4));
            let spare = (nibbles as u32) * 4 - u32::from(prefix);
            let count = 1usize << spare;
            if count > MAX_REVERSE_ZONES {
                return Err("network expands to too many reverse zones".to_owned());
            }
            let base = u128::from(v6);
            let step_shift = 128 - (nibbles as u32) * 4;
            Ok((0..count as u128)
                .map(|i| {
                    let addr = base.wrapping_add(i.checked_shl(step_shift).unwrap_or(0));
                    let mut labels: Vec<String> = (0..nibbles)
                        .map(|n| {
                            let shift = 124 - (n as u32) * 4;
                            nibble(((addr >> shift) & 0x0f) as u8).to_string()
                        })
                        .collect();
                    labels.reverse();
                    labels.push("ip6.arpa".to_owned());
                    labels.join(".")
                })
                .collect())
        }
    }
}

/// A CIDR (a bare address counts as a host prefix), masked.
fn parse_cidr(network: &str) -> Option<ClientMatch> {
    let network = network.trim();
    if network.contains('/') {
        parse_target(network)
    } else {
        let ip: IpAddr = network.parse().ok()?;
        let prefix = if ip.is_ipv4() { 32 } else { 128 };
        parse_target(&format!("{ip}/{prefix}"))
    }
}

fn rule_zones(rule: &ForwardRule) -> Result<Vec<String>, String> {
    match rule.kind {
        ForwardKind::Domain => Ok(vec![rule.zone.clone()]),
        ForwardKind::Network => reverse_zones(&rule.network),
    }
}

fn display_label(rule: &ForwardRule) -> String {
    if !rule.name.trim().is_empty() {
        rule.name.trim().to_owned()
    } else if rule.kind == ForwardKind::Network {
        rule.network.clone()
    } else {
        rule.zone.clone()
    }
}

/// Hash of the fields that shape a forwarded answer, so an edited rule never
/// serves answers cached under its old targets.
fn answer_hash(rule: &ForwardRule) -> u64 {
    let mut hasher = DefaultHasher::new();
    format!("{:?}", rule.targets).hash(&mut hasher);
    rule.dnssec.hash(&mut hasher);
    hasher.finish()
}

/// Normalise a zone to lowercase ASCII (punycode), no trailing dot.
pub fn normalize_zone(zone: &str) -> Result<String, String> {
    let trimmed = zone.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        return Err("zone is required".to_owned());
    }
    let name = Name::from_utf8(trimmed).map_err(|_| format!("invalid zone: {zone}"))?;
    let ascii = name.to_ascii().to_ascii_lowercase();
    let ascii = ascii.trim_end_matches('.').to_owned();
    if !valid_hostname(&ascii) {
        return Err(format!("invalid zone: {zone}"));
    }
    Ok(ascii)
}

fn valid_hostname(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
}

fn default_port(protocol: ForwardProtocol) -> u16 {
    match protocol {
        ForwardProtocol::Plain => 53,
        ForwardProtocol::Dot => 853,
        ForwardProtocol::Doh => 443,
    }
}

fn parse_socket(address: &str, default: u16) -> Result<SocketAddr, String> {
    let address = address.trim();
    if let Ok(ip) = address.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, default));
    }
    if let Some(inner) = address.strip_prefix('[').and_then(|a| a.strip_suffix(']')) {
        if let Ok(ip) = inner.parse::<IpAddr>() {
            return Ok(SocketAddr::new(ip, default));
        }
    }
    let socket: SocketAddr = address
        .parse()
        .map_err(|_| format!("invalid target address: {address}"))?;
    if socket.port() == 0 {
        return Err(format!("invalid target port: {address}"));
    }
    Ok(socket)
}

/// Validate a target and normalise its fields.
pub fn normalize_target(target: &ForwardTarget) -> Result<ForwardTarget, String> {
    let default = default_port(target.protocol);
    let socket = parse_socket(&target.address, default)?;
    let ip = socket.ip().to_canonical();
    let address = if socket.port() == default {
        ip.to_string()
    } else {
        SocketAddr::new(ip, socket.port()).to_string()
    };
    let server_name = target
        .server_name
        .as_deref()
        .map(|name| name.trim().trim_end_matches('.').to_ascii_lowercase())
        .filter(|name| !name.is_empty());
    let (server_name, path) = match target.protocol {
        ForwardProtocol::Plain => (None, None),
        ForwardProtocol::Dot | ForwardProtocol::Doh => {
            let Some(name) = server_name else {
                return Err("DoT/DoH target needs a TLS server name".to_owned());
            };
            if !(valid_hostname(&name) || name.parse::<IpAddr>().is_ok()) {
                return Err(format!("invalid TLS server name: {name}"));
            }
            let path = if target.protocol == ForwardProtocol::Doh {
                let path = target
                    .path
                    .as_deref()
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .unwrap_or("/dns-query");
                if !path.starts_with('/')
                    || path.len() > 128
                    || path.chars().any(|c| c.is_whitespace() || c.is_control())
                {
                    return Err(format!("invalid DoH path: {path}"));
                }
                Some(path.to_owned())
            } else {
                None
            };
            (Some(name), path)
        }
    };
    Ok(ForwardTarget {
        protocol: target.protocol,
        address,
        server_name,
        path,
    })
}

/// Parse a (normalised or raw) target into what the client needs.
pub fn parse_target_spec(target: &ForwardTarget) -> Result<TargetSpec, String> {
    let target = normalize_target(target)?;
    let socket = parse_socket(&target.address, default_port(target.protocol))?;
    let ip = socket.ip();
    let (mut upstream, label) = match target.protocol {
        ForwardProtocol::Plain => (Upstream::plain(ip), target.address.clone()),
        ForwardProtocol::Dot => {
            let name = target.server_name.clone().unwrap_or_default();
            let label = format!("{name} ({}, DoT)", target.address);
            (Upstream::dot(ip, name), label)
        }
        ForwardProtocol::Doh => {
            let name = target.server_name.clone().unwrap_or_default();
            let label = format!("{name} ({}, DoH)", target.address);
            (Upstream::doh(ip, name), label)
        }
    };
    upstream.port = socket.port();
    Ok(TargetSpec {
        upstream,
        doh_path: target.path.clone(),
        label: Arc::from(label),
    })
}

/// Full validation; returns the normalised rule (id untouched).
pub fn normalize_rule(rule: &ForwardRule) -> Result<ForwardRule, String> {
    let mut out = rule.clone();
    out.name = rule.name.trim().to_owned();
    if out.name.chars().count() > MAX_NAME_LEN {
        return Err(format!("name is longer than {MAX_NAME_LEN} characters"));
    }
    out.note = rule.note.trim().to_owned();
    if out.note.chars().count() > MAX_NOTE_LEN {
        return Err(format!("note is longer than {MAX_NOTE_LEN} characters"));
    }
    match rule.kind {
        ForwardKind::Domain => {
            out.zone = normalize_zone(&rule.zone)?;
            out.network = String::new();
            out.names_in_log = false;
        }
        ForwardKind::Network => {
            let Some(ClientMatch::Net { base, prefix }) = parse_cidr(&rule.network) else {
                return Err(format!("invalid network: {}", rule.network.trim()));
            };
            out.network = format!("{base}/{prefix}");
            reverse_zones(&out.network)?;
            out.zone = String::new();
        }
    }
    if rule.targets.is_empty() {
        return Err("at least one target is required".to_owned());
    }
    if rule.targets.len() > MAX_TARGETS {
        return Err(format!("at most {MAX_TARGETS} targets"));
    }
    out.targets = rule
        .targets
        .iter()
        .map(normalize_target)
        .collect::<Result<_, _>>()?;
    out.devices = normalize_ids(&rule.devices, true)?;
    out.groups = normalize_ids(&rule.groups, false)?;
    Ok(out)
}

fn normalize_ids(ids: &[String], devices: bool) -> Result<Vec<String>, String> {
    if ids.len() > MAX_SCOPE_ENTRIES {
        return Err("too many devices or groups".to_owned());
    }
    let mut out: Vec<String> = Vec::with_capacity(ids.len());
    for id in ids {
        let id = id.trim();
        if id.is_empty() {
            return Err("empty device or group id".to_owned());
        }
        let id = if devices {
            parse_target(id).map_or_else(|| id.to_owned(), |m| m.to_string())
        } else {
            id.to_owned()
        };
        if !out.contains(&id) {
            out.push(id);
        }
    }
    Ok(out)
}

/// One target's outcome in a test.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TargetCheck {
    pub target: String,
    pub ok: bool,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TestRecord {
    #[serde(rename = "type")]
    pub record_type: String,
    pub data: String,
    pub ttl: u32,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TestAnswer {
    pub name: String,
    pub rcode: String,
    pub records: Vec<TestRecord>,
    pub via: Option<String>,
    pub dnssec_checked: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TestReverse {
    pub ip: String,
    pub name: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TestReport {
    pub targets: Vec<TargetCheck>,
    pub answer: Option<TestAnswer>,
    pub reverse: Option<TestReverse>,
}

/// Parse the test record type; `None` picks A for names and PTR for addresses.
pub fn parse_test_type(value: Option<&str>) -> Result<Option<RecordType>, String> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    match value.to_ascii_uppercase().as_str() {
        "A" => Ok(Some(RecordType::A)),
        "AAAA" => Ok(Some(RecordType::AAAA)),
        "PTR" => Ok(Some(RecordType::PTR)),
        "SOA" => Ok(Some(RecordType::SOA)),
        "TXT" => Ok(Some(RecordType::TXT)),
        "SRV" => Ok(Some(RecordType::SRV)),
        other => Err(format!("unsupported record type: {other}")),
    }
}

fn rcode_name(code: u16) -> String {
    match code {
        0 => "NOERROR".to_owned(),
        1 => "FORMERR".to_owned(),
        2 => "SERVFAIL".to_owned(),
        3 => "NXDOMAIN".to_owned(),
        4 => "NOTIMP".to_owned(),
        5 => "REFUSED".to_owned(),
        other => other.to_string(),
    }
}

/// Run a test lookup of `name` against every target of the (normalised) `rule`
/// at once, 2 s each, then one PTR lookup through the matching network rule
/// (the tested one when it covers the address, else the live table's).
pub async fn test_rule(
    rule: &ForwardRule,
    name: &str,
    record_type: Option<RecordType>,
    live: &ForwardTable,
    make: TargetFactory<'_>,
) -> Result<TestReport, String> {
    let rule = normalize_rule(rule)?;
    let raw = name.trim().trim_end_matches('.');
    if raw.is_empty() {
        return Err("name is required".to_owned());
    }
    let ip_query: Option<IpAddr> = raw.parse().ok();
    let (query_name, record_type) = match ip_query {
        Some(ip) => (reverse_name(ip), record_type.unwrap_or(RecordType::PTR)),
        None => (normalize_zone(raw)?, record_type.unwrap_or(RecordType::A)),
    };
    let dns_name =
        Name::from_ascii(format!("{query_name}.")).map_err(|_| format!("invalid name: {name}"))?;

    let specs: Vec<TargetSpec> = rule
        .targets
        .iter()
        .map(parse_target_spec)
        .collect::<Result<_, _>>()?;
    let resolvers: Vec<Arc<dyn ForwardResolve>> =
        specs.iter().map(|spec| make(spec, rule.dnssec)).collect();
    let checks = futures_util::future::join_all(resolvers.iter().map(|resolver| {
        let dns_name = dns_name.clone();
        async move {
            let started = Instant::now();
            let result =
                tokio::time::timeout(TARGET_TIMEOUT, resolver.lookup(dns_name, record_type))
                    .await
                    .unwrap_or_else(|_| Err(ProtoError::from("timed out")));
            (result, started.elapsed())
        }
    }))
    .await;

    let mut targets = Vec::with_capacity(checks.len());
    let mut answer = None;
    let mut first_address = None;
    for ((result, elapsed), spec) in checks.into_iter().zip(&specs) {
        let latency = Some(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
        match result {
            Ok((response, dnssec)) => {
                targets.push(TargetCheck {
                    target: spec.label.to_string(),
                    ok: true,
                    latency_ms: latency,
                    error: None,
                });
                if answer.is_none() {
                    first_address = response.answers.iter().find_map(|r| match &r.data {
                        RData::A(a) => Some(IpAddr::V4(a.0)),
                        RData::AAAA(a) => Some(IpAddr::V6(a.0)),
                        _ => None,
                    });
                    answer = Some(TestAnswer {
                        name: query_name.clone(),
                        rcode: rcode_name(u16::from(response.response_code)),
                        records: response
                            .answers
                            .iter()
                            .take(32)
                            .map(|r| TestRecord {
                                record_type: r.record_type().to_string(),
                                data: r.data.to_string(),
                                ttl: r.ttl,
                            })
                            .collect(),
                        via: Some(spec.label.to_string()),
                        dnssec_checked: rule.dnssec && dnssec.is_some(),
                    });
                }
            }
            Err(error) => targets.push(TargetCheck {
                target: spec.label.to_string(),
                ok: false,
                latency_ms: None,
                error: Some(error.to_string()),
            }),
        }
    }

    let reverse_ip = ip_query.or(first_address);
    let reverse = match reverse_ip {
        Some(ip) => {
            let own = (rule.kind == ForwardKind::Network
                && parse_target(&rule.network).is_some_and(|net| net.contains(ip)))
            .then(|| {
                Arc::new(CompiledRule {
                    id: rule.id.clone(),
                    label: Arc::from(display_label(&rule)),
                    log_label: Arc::from(""),
                    cache_scope: Arc::from(""),
                    filter: rule.filter,
                    dnssec: rule.dnssec,
                    names_in_log: true,
                    devices: Vec::new(),
                    groups: Vec::new(),
                    network: None,
                    target_ips: Vec::new(),
                    targets: specs
                        .iter()
                        .zip(&resolvers)
                        .map(|(spec, resolver)| CompiledTarget {
                            resolver: resolver.clone(),
                            label: spec.label.clone(),
                        })
                        .collect(),
                })
            });
            let via = own.or_else(|| live.network_rule_for(ip));
            let name = match via {
                Some(rule) => lookup_ptr(&rule, ip).await.0.map(|n| n.to_string()),
                None => None,
            };
            Some(TestReverse {
                ip: ip.to_string(),
                name,
            })
        }
        None => None,
    };

    Ok(TestReport {
        targets,
        answer,
        reverse,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use hickory_proto::op::{Message, MessageType, ResponseCode};
    use hickory_proto::rr::Record;
    use hickory_proto::rr::rdata::{A, PTR};

    /// A scripted target: answers with `ip`, fails, or hangs.
    #[derive(Clone)]
    enum Script {
        Answer(Ipv4Addr),
        Ptr(&'static str),
        Fail,
        Hang,
    }

    struct Fake {
        script: Script,
        calls: Arc<AtomicUsize>,
    }

    impl ForwardResolve for Fake {
        fn lookup(
            &self,
            name: Name,
            _record_type: RecordType,
        ) -> BoxFuture<'_, Result<(DnsResponse, Option<DnssecStatus>), ProtoError>> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            let script = self.script.clone();
            Box::pin(async move {
                let mut message = Message::query();
                message.metadata.message_type = MessageType::Response;
                message.metadata.response_code = ResponseCode::NoError;
                match script {
                    Script::Answer(ip) => {
                        message.add_answer(Record::from_rdata(name, 60, RData::A(A(ip))));
                    }
                    Script::Ptr(host) => {
                        message.add_answer(Record::from_rdata(
                            name,
                            30,
                            RData::PTR(PTR(Name::from_ascii(host).unwrap())),
                        ));
                    }
                    Script::Fail => return Err(ProtoError::from("refused")),
                    Script::Hang => {
                        tokio::time::sleep(Duration::from_secs(60)).await;
                    }
                }
                Ok((DnsResponse::from_message(message)?, None))
            })
        }
    }

    /// Factory keyed by the target address's last octet: .1 answers, .2 fails,
    /// .3 hangs, .4 answers PTR.
    fn fake_factory(
        calls: Arc<AtomicUsize>,
    ) -> impl Fn(&TargetSpec, bool) -> Arc<dyn ForwardResolve> {
        move |spec, _| {
            let last = match spec.upstream.address {
                IpAddr::V4(v4) => v4.octets()[3],
                IpAddr::V6(_) => 1,
            };
            let script = match last {
                1 => Script::Answer(Ipv4Addr::new(192, 168, 20, 77)),
                2 => Script::Fail,
                3 => Script::Hang,
                _ => Script::Ptr("nas.lan."),
            };
            Arc::new(Fake {
                script,
                calls: calls.clone(),
            })
        }
    }

    fn target(address: &str) -> ForwardTarget {
        ForwardTarget {
            protocol: ForwardProtocol::Plain,
            address: address.to_owned(),
            server_name: None,
            path: None,
        }
    }

    fn domain(id: &str, zone: &str) -> ForwardRule {
        ForwardRule {
            id: id.to_owned(),
            zone: zone.to_owned(),
            targets: vec![target("10.0.0.1")],
            ..ForwardRule::default()
        }
    }

    fn network(id: &str, cidr: &str) -> ForwardRule {
        ForwardRule {
            id: id.to_owned(),
            kind: ForwardKind::Network,
            network: cidr.to_owned(),
            targets: vec![target("10.0.0.4")],
            ..ForwardRule::default()
        }
    }

    fn table(rules: &[ForwardRule], devices: Vec<Device>) -> ForwardTable {
        let calls = Arc::new(AtomicUsize::new(0));
        ForwardTable::compile_with(rules, true, devices, &fake_factory(calls))
    }

    fn device(target: &str, group: Option<&str>) -> Device {
        Device {
            target: target.to_owned(),
            name: target.to_owned(),
            group: group.map(str::to_owned),
            ..Device::default()
        }
    }

    const LAPTOP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 10));
    const PHONE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 11));
    const OTHER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 12));

    #[test]
    fn domain_rule_matches_zone_and_subdomains_only() {
        let t = table(&[domain("a", "fritz.box")], vec![]);
        assert_eq!(t.lookup("fritz.box.", OTHER).unwrap().id, "a");
        assert_eq!(t.lookup("nas.fritz.box", OTHER).unwrap().id, "a");
        assert_eq!(t.lookup("a.b.fritz.box.", OTHER).unwrap().id, "a");
        assert!(t.lookup("notfritz.box.", OTHER).is_none());
        assert!(t.lookup("box.", OTHER).is_none());
        assert!(t.lookup("example.com.", OTHER).is_none());
    }

    #[test]
    fn longest_zone_wins() {
        let t = table(
            &[
                domain("short", "corp.example"),
                domain("long", "ad.corp.example"),
            ],
            vec![],
        );
        assert_eq!(t.lookup("dc1.ad.corp.example.", OTHER).unwrap().id, "long");
        assert_eq!(t.lookup("www.corp.example.", OTHER).unwrap().id, "short");
    }

    #[test]
    fn on_equal_zone_device_beats_group_beats_all() {
        let all = domain("all", "lan");
        let group = ForwardRule {
            groups: vec!["kids".into()],
            ..domain("group", "lan")
        };
        let dev = ForwardRule {
            devices: vec!["192.168.20.10".into()],
            ..domain("device", "lan")
        };
        let devices = vec![
            device("192.168.20.10", Some("kids")),
            device("192.168.20.11", Some("kids")),
        ];
        // Configured order must not matter.
        let t = table(&[all.clone(), group.clone(), dev.clone()], devices.clone());
        assert_eq!(t.lookup("x.lan.", LAPTOP).unwrap().id, "device");
        assert_eq!(t.lookup("x.lan.", PHONE).unwrap().id, "group");
        assert_eq!(t.lookup("x.lan.", OTHER).unwrap().id, "all");
        let t = table(&[dev, group, all], devices);
        assert_eq!(t.lookup("x.lan.", LAPTOP).unwrap().id, "device");
        assert_eq!(t.lookup("x.lan.", OTHER).unwrap().id, "all");
    }

    #[test]
    fn scoped_rule_skips_other_clients_and_falls_back_to_shorter_zone() {
        let scoped = ForwardRule {
            devices: vec!["192.168.20.10".into()],
            ..domain("scoped", "nas.lan")
        };
        let t = table(
            &[scoped, domain("all", "lan")],
            vec![device("192.168.20.10", None)],
        );
        assert_eq!(t.lookup("nas.lan.", LAPTOP).unwrap().id, "scoped");
        assert_eq!(t.lookup("nas.lan.", OTHER).unwrap().id, "all");
    }

    #[test]
    fn range_device_and_mapped_client_resolve_like_policies() {
        let scoped = ForwardRule {
            devices: vec!["192.168.30.0/24".into()],
            ..domain("range", "lan")
        };
        let t = table(&[scoped], vec![device("192.168.30.0/24", None)]);
        let mapped: IpAddr = "::ffff:192.168.30.5".parse().unwrap();
        assert_eq!(t.lookup("a.lan.", mapped).unwrap().id, "range");
        assert!(t.lookup("a.lan.", OTHER).is_none());
    }

    #[test]
    fn disabled_rule_and_disabled_module_match_nothing() {
        let off = ForwardRule {
            enabled: false,
            ..domain("off", "lan")
        };
        assert!(table(&[off], vec![]).lookup("a.lan.", OTHER).is_none());
        let calls = Arc::new(AtomicUsize::new(0));
        let t =
            ForwardTable::compile_with(&[domain("a", "lan")], false, vec![], &fake_factory(calls));
        assert!(t.lookup("a.lan.", OTHER).is_none());
    }

    #[test]
    fn reverse_zones_for_octet_and_odd_prefixes() {
        assert_eq!(
            reverse_zones("192.168.20.0/24").unwrap(),
            vec!["20.168.192.in-addr.arpa"]
        );
        assert_eq!(
            reverse_zones("10.0.0.0/8").unwrap(),
            vec!["10.in-addr.arpa"]
        );
        let z = reverse_zones("172.16.0.0/20").unwrap();
        assert_eq!(z.len(), 16);
        assert_eq!(z[0], "0.16.172.in-addr.arpa");
        assert_eq!(z[15], "15.16.172.in-addr.arpa");
        let z = reverse_zones("172.16.0.0/12").unwrap();
        assert_eq!(z.len(), 16);
        assert_eq!(z[0], "16.172.in-addr.arpa");
        assert_eq!(z[15], "31.172.in-addr.arpa");
        assert_eq!(reverse_zones("192.168.1.128/25").unwrap().len(), 128);
        assert_eq!(
            reverse_zones("192.168.1.7/32").unwrap(),
            vec!["7.1.168.192.in-addr.arpa"]
        );
        assert!(reverse_zones("10.0.0.0/7").is_err());
        assert!(reverse_zones("nonsense").is_err());
    }

    #[test]
    fn reverse_zones_for_ipv6_round_to_nibbles() {
        assert_eq!(
            reverse_zones("fd00:1::/32").unwrap(),
            vec!["1.0.0.0.0.0.d.f.ip6.arpa"]
        );
        let z = reverse_zones("fd00:1::/30").unwrap();
        assert_eq!(z.len(), 4);
        assert_eq!(z[0], "0.0.0.0.0.0.d.f.ip6.arpa");
        assert_eq!(z[3], "3.0.0.0.0.0.d.f.ip6.arpa");
        let z = reverse_zones("fd00:1:2:3::/64").unwrap();
        assert_eq!(z, vec!["3.0.0.0.2.0.0.0.1.0.0.0.0.0.d.f.ip6.arpa"]);
        assert!(reverse_zones("fd00::/15").is_err());
    }

    #[test]
    fn reverse_names() {
        assert_eq!(
            reverse_name(IpAddr::V4(Ipv4Addr::new(192, 168, 20, 5))),
            "5.20.168.192.in-addr.arpa"
        );
        let v6: IpAddr = "fd00::1".parse().unwrap();
        assert!(reverse_name(v6).starts_with("1.0.0.0.0.0.0.0"));
        assert!(reverse_name(v6).ends_with("0.0.d.f.ip6.arpa"));
    }

    #[test]
    fn network_rule_matches_ptr_queries_in_odd_prefix() {
        let t = table(&[network("n", "172.16.0.0/20")], vec![]);
        assert_eq!(t.lookup("9.5.16.172.in-addr.arpa.", OTHER).unwrap().id, "n");
        assert!(t.lookup("9.5.17.172.in-addr.arpa.", OTHER).is_none());
        assert!(t.lookup("9.5.16.172.in-addr.arpa.", OTHER).is_some());
        assert!(t.lookup("9.20.16.172.in-addr.arpa.", OTHER).is_none());
    }

    #[test]
    fn validation_errors() {
        let mut bad = domain("x", "");
        assert!(normalize_rule(&bad).is_err(), "empty zone");
        bad.zone = "bad zone!".into();
        assert!(normalize_rule(&bad).is_err());
        let none = ForwardRule {
            targets: vec![],
            ..domain("x", "lan")
        };
        assert!(normalize_rule(&none).unwrap_err().contains("target"));
        let many = ForwardRule {
            targets: vec![target("10.0.0.1"); 5],
            ..domain("x", "lan")
        };
        assert!(normalize_rule(&many).is_err());
        let dot = ForwardRule {
            targets: vec![ForwardTarget {
                protocol: ForwardProtocol::Dot,
                ..target("10.0.0.1")
            }],
            ..domain("x", "lan")
        };
        assert!(normalize_rule(&dot).unwrap_err().contains("server name"));
        let addr = ForwardRule {
            targets: vec![target("not-an-ip")],
            ..domain("x", "lan")
        };
        assert!(normalize_rule(&addr).is_err());
        assert!(normalize_rule(&network("n", "10.0.0.0/7")).is_err());
        assert!(normalize_rule(&network("n", "fd00::/8")).is_err());
        assert!(normalize_rule(&network("n", "300.1.1.0/24")).is_err());
    }

    #[test]
    fn normalisation() {
        let rule = ForwardRule {
            zone: " Fritz.Box. ".into(),
            targets: vec![
                target("192.168.178.1:53"),
                target("[fd00::1]:5353"),
                ForwardTarget {
                    protocol: ForwardProtocol::Doh,
                    address: "10.0.0.5".into(),
                    server_name: Some("DNS.Lan".into()),
                    path: None,
                },
            ],
            names_in_log: true,
            ..domain("x", "")
        };
        let out = normalize_rule(&rule).unwrap();
        assert_eq!(out.zone, "fritz.box");
        assert!(!out.names_in_log, "domain rules never name clients");
        assert_eq!(out.targets[0].address, "192.168.178.1");
        assert_eq!(out.targets[1].address, "[fd00::1]:5353");
        assert_eq!(out.targets[2].server_name.as_deref(), Some("dns.lan"));
        assert_eq!(out.targets[2].path.as_deref(), Some("/dns-query"));
        let idn = normalize_zone("bücher.example").unwrap();
        assert_eq!(idn, "xn--bcher-kva.example");
        let net = normalize_rule(&network("n", "192.168.20.77/24")).unwrap();
        assert_eq!(net.network, "192.168.20.0/24");
        assert!(net.zone.is_empty());
    }

    #[tokio::test]
    async fn fallback_tries_targets_in_order() {
        let calls = Arc::new(AtomicUsize::new(0));
        let rule = ForwardRule {
            targets: vec![target("10.0.0.2"), target("10.0.0.1"), target("10.0.0.3")],
            ..domain("f", "lan")
        };
        let t = ForwardTable::compile_with(&[rule], true, vec![], &fake_factory(calls.clone()));
        let compiled = t.lookup("a.lan.", OTHER).unwrap();
        let resolved = compiled
            .resolve(Name::from_ascii("a.lan.").unwrap(), RecordType::A)
            .await
            .unwrap();
        assert_eq!(resolved.resolver.as_deref(), Some("10.0.0.1"));
        assert_eq!(calls.load(Ordering::Relaxed), 2, "third target never asked");
    }

    #[tokio::test(start_paused = true)]
    async fn hanging_targets_hit_the_overall_deadline() {
        let calls = Arc::new(AtomicUsize::new(0));
        let rule = ForwardRule {
            targets: vec![target("10.0.0.3"), target("10.0.0.3"), target("10.0.0.3")],
            ..domain("f", "lan")
        };
        let t = ForwardTable::compile_with(&[rule], true, vec![], &fake_factory(calls.clone()));
        let compiled = t.lookup("a.lan.", OTHER).unwrap();
        let started = tokio::time::Instant::now();
        let result = compiled
            .resolve(Name::from_ascii("a.lan.").unwrap(), RecordType::A)
            .await;
        assert!(result.is_err());
        assert_eq!(started.elapsed(), OVERALL_TIMEOUT, "2 s each, 4 s overall");
        assert!(calls.load(Ordering::Relaxed) >= 2);
    }

    #[test]
    fn cache_scope_changes_with_targets_not_with_name() {
        let a = table(&[domain("r", "lan")], vec![])
            .lookup("lan.", OTHER)
            .unwrap();
        let renamed = ForwardRule {
            name: "Router".into(),
            ..domain("r", "lan")
        };
        let b = table(&[renamed], vec![]).lookup("lan.", OTHER).unwrap();
        assert_eq!(a.cache_scope, b.cache_scope);
        assert_eq!(b.log_label.as_ref(), "forward:Router");
        assert_eq!(a.log_label.as_ref(), "forward:lan");
        let moved = ForwardRule {
            targets: vec![target("10.0.0.9")],
            ..domain("r", "lan")
        };
        let c = table(&[moved], vec![]).lookup("lan.", OTHER).unwrap();
        assert_ne!(a.cache_scope, c.cache_scope);
        let other = table(&[domain("q", "lan")], vec![])
            .lookup("lan.", OTHER)
            .unwrap();
        assert_ne!(a.cache_scope, other.cache_scope);
    }

    #[test]
    fn local_addresses() {
        assert!(is_local_address("192.168.1.2".parse().unwrap()));
        assert!(is_local_address("10.1.2.3".parse().unwrap()));
        assert!(is_local_address("169.254.1.1".parse().unwrap()));
        assert!(is_local_address("fd00::5".parse().unwrap()));
        assert!(is_local_address("fe80::1".parse().unwrap()));
        assert!(is_local_address("::ffff:192.168.1.2".parse().unwrap()));
        assert!(!is_local_address("8.8.8.8".parse().unwrap()));
        assert!(!is_local_address("2001:db8::1".parse().unwrap()));
        assert!(!is_local_address(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    }

    #[tokio::test]
    async fn ptr_names_are_filled_in_the_background() {
        let forwarder = Forwarder::new();
        forwarder.store(table(&[network("n", "192.168.20.0/24")], vec![]));
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 5));
        assert_eq!(forwarder.ptr_name(ip), None, "first read misses and queues");
        for _ in 0..50 {
            if forwarder.ptr_name(ip).is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(forwarder.ptr_name(ip).as_deref(), Some("nas.lan"));
        // Outside the rule, public or rule without namesInLog: never looked up.
        assert_eq!(forwarder.ptr_name("192.168.21.5".parse().unwrap()), None);
        assert_eq!(forwarder.ptr_name("8.8.8.8".parse().unwrap()), None);
        tokio::task::yield_now().await;
        assert_eq!(forwarder.ptr.len(), 1);

        let quiet = ForwardRule {
            names_in_log: false,
            ..network("n", "192.168.20.0/24")
        };
        forwarder.store(table(&[quiet], vec![]));
        forwarder.note_client(ip);
        tokio::task::yield_now().await;
        assert_eq!(forwarder.ptr.len(), 0);
    }

    #[test]
    fn ptr_cache_is_bounded() {
        let cache = PtrCache::default();
        for i in 0..(PTR_CAPACITY as u32 + 50) {
            cache.insert(
                IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + i)),
                None,
                PTR_NEGATIVE_TTL,
            );
        }
        assert_eq!(cache.len(), PTR_CAPACITY);
    }

    #[test]
    fn publish_skips_unchanged_input() {
        let forwarder = Forwarder::new();
        forwarder.publish(&[domain("a", "lan")], true, vec![]);
        let first = forwarder.table();
        forwarder.publish(&[domain("a", "lan")], true, vec![]);
        assert!(Arc::ptr_eq(&first, &forwarder.table()));
        forwarder.publish(&[domain("a", "lan")], false, vec![]);
        assert!(forwarder.lookup("x.lan.", OTHER).is_none());
    }

    #[tokio::test]
    async fn test_rule_reports_each_target_and_the_reverse_name() {
        let calls = Arc::new(AtomicUsize::new(0));
        let factory = fake_factory(calls);
        let rule = ForwardRule {
            targets: vec![target("10.0.0.2"), target("10.0.0.1")],
            ..domain("", "lan")
        };
        let live = table(&[network("n", "192.168.20.0/24")], vec![]);
        let report = test_rule(&rule, "nas.lan", None, &live, &factory)
            .await
            .unwrap();
        assert_eq!(report.targets.len(), 2);
        assert!(!report.targets[0].ok && report.targets[0].error.is_some());
        assert!(report.targets[1].ok && report.targets[1].latency_ms.is_some());
        let answer = report.answer.unwrap();
        assert_eq!(answer.via.as_deref(), Some("10.0.0.1"));
        assert_eq!(answer.rcode, "NOERROR");
        assert_eq!(answer.records[0].data, "192.168.20.77");
        assert_eq!(answer.records[0].record_type, "A");
        let reverse = report.reverse.unwrap();
        assert_eq!(reverse.ip, "192.168.20.77");
        assert_eq!(reverse.name.as_deref(), Some("nas.lan"));

        let ip_test = test_rule(
            &network("", "192.168.20.0/24"),
            "192.168.20.9",
            None,
            &ForwardTable::default(),
            &factory,
        )
        .await
        .unwrap();
        assert_eq!(ip_test.answer.unwrap().name, "9.20.168.192.in-addr.arpa");
        assert_eq!(ip_test.reverse.unwrap().name.as_deref(), Some("nas.lan"));
        assert!(test_rule(&rule, "", None, &live, &factory).await.is_err());
        assert!(parse_test_type(Some("MX")).is_err());
    }
}
