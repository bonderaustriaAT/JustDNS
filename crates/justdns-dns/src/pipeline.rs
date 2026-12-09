// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The query pipeline: cache lookup, upstream forwarding and response building.
//!
//! This is where an incoming query becomes an answer. A cache hit is served
//! straight away; a miss goes to the [`Router`], and the upstream's answer is
//! cached before it is returned. IPv6 answers are suppressed unless enabled.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arc_swap::ArcSwapOption;
use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use hickory_proto::ProtoError;
use hickory_proto::op::DnsResponse;
use hickory_proto::op::{Edns, Message, MessageType, OpCode, Query, ResponseCode};
use hickory_proto::rr::rdata::{A, AAAA, CNAME, SOA, SRV};
use hickory_proto::rr::{Name, RData, Record, RecordType};
use justdns_filter::{IpBlocker, PhishingDetector, PhishingHit, PhishingMode, PolicyEngine};
use justdns_rewrite::{Rewriter, SrvRecord};
use justdns_zone::{Answer as ZoneAnswer, Lookup as ZoneLookup, MAX_CHAIN, Zones};

use crate::cache::{CacheHit, CacheKey, CachedEntry, CachedResponse, DnsCache};
use crate::forward::{CompiledRule, Forwarder};
use crate::observer::{
    AnswerSource, BlockStage, DnssecStatus, ForwardTrace, QueryObserver, QueryRecord,
};
use crate::router::{Resolve, Resolved};
use crate::safesearch;

/// Negative answers without an SOA are cached this long (seconds).
const DEFAULT_NEGATIVE_TTL: u64 = 60;
/// Upper bound on any negative-cache TTL (seconds).
const MAX_NEGATIVE_TTL: u64 = 3600;
/// TTL on a locally rewritten answer. Short, since a LAN mapping can change and
/// the lookup is cheap enough to repeat; long enough to spare a flood of repeats.
const REWRITE_TTL: u32 = 300;
/// Vorgabe-TTL der Block-Antworten. Kurz, damit Freigaben sofort greifen.
pub const DEFAULT_BLOCK_TTL: u32 = 10;
/// Obergrenze der Block-TTL.
pub const MAX_BLOCK_TTL: u32 = 3600;
/// UDP payload size advertised in the EDNS OPT of a reply (DNS flag day 2020).
const EDNS_PAYLOAD: u16 = 1232;

/// One upstream lookup shared by every query for the same key while it runs.
type Flight = Shared<BoxFuture<'static, Result<Resolved, ProtoError>>>;

/// Options the pipeline reads while handling a query. `ipv6_enabled` is a
/// shared flag rather than a plain bool so the config store can flip it at
/// runtime and the next query sees the change without a restart.
#[derive(Clone, Debug)]
pub struct PipelineOptions {
    /// Whether to answer AAAA queries. Off by default, so IPv6 names resolve to
    /// nothing and clients fall back to IPv4.
    pub ipv6_enabled: Arc<AtomicBool>,
    /// Whether to force the big search engines to their safe-search endpoints.
    /// A shared flag so the config store can flip it live, like `ipv6_enabled`.
    pub safe_search: Arc<AtomicBool>,
    /// Whether to uncloak CNAME-cloaked trackers: inspect the CNAME targets in an
    /// answer and block the query when a target is on a block list, even if the
    /// queried first-party name is not. A shared flag so the config store flips it
    /// live, like `safe_search`.
    pub uncloak_cname: Arc<AtomicBool>,
    /// How a blocked name is answered: `true` hands back the null IP
    /// (`0.0.0.0` / `::`), `false` answers NXDOMAIN. A shared flag so the config
    /// store flips it live. Defaults to `false` here (NXDOMAIN); the product
    /// default of null-IP is set by the config layer and wired in by the binary.
    pub block_null_ip: Arc<AtomicBool>,
    /// Where a blocked name points when the custom block page is on: the IP the
    /// block-page web server listens on, so the browser connects to it and sees
    /// the explanation page instead of a dead connection. Empty (the common case)
    /// means the block page is off and `block_null_ip` decides the answer. A
    /// shared, swappable slot so the binary can flip it live from the settings.
    pub block_page: Arc<ArcSwapOption<BlockPageTarget>>,
    /// TTL (Sekunden) jeder Block-Antwort, live; gekappt auf [`MAX_BLOCK_TTL`].
    pub block_ttl: Arc<AtomicU32>,
    /// Whether DNSSEC validation is on. The validating is done entirely by the
    /// upstream client (it sets the DO bit, reads the AD flag, and confirms Bogus
    /// with a checking-disabled retry) and the per-query verdict rides out on the
    /// resolved answer, so the pipeline no longer consults this flag directly. It
    /// is kept here because the binary wires the one shared switch to both the
    /// router and these options; flipping it toggles validation live. With
    /// validation off the client never reports a verdict, so no answer is ever
    /// judged Bogus and that path stays inert.
    pub dnssec_validate: Arc<AtomicBool>,
    /// A troubleshooting pause on all blocking: while the wall-clock time is
    /// before this deadline (Unix milliseconds), the policy block, the phishing
    /// block and CNAME uncloaking are all skipped, so every name resolves
    /// normally. `0` means not paused. A shared, swappable slot so the web layer
    /// can arm it live and the deadline makes it expire on its own without any
    /// timer. Mirrored across an HA cluster (a pause on one node pauses them all,
    /// to the same absolute deadline), but runtime-only and never persisted to
    /// disk, so a full restart still clears it.
    pub pause_until: Arc<AtomicU64>,
    /// Ausfallprobe: bis zu dieser Frist (Unix-ms) beantworten die Listener
    /// nichts. `0` = aus. Nur Laufzeit.
    pub drain_until: Arc<AtomicU64>,
    /// The response-IP block set: IPv4 addresses and CIDR ranges that must not
    /// appear in an answer. When an upstream or cached answer resolves to one of
    /// them the whole answer is refused with the configured block response, like a
    /// name block. The binary rebuilds and publishes it live from the user's IP
    /// lists; `None` (the default) means no response-IP filtering.
    pub ip_block: Option<Arc<IpBlocker>>,
    /// The answer-IP allow set that overrides [`ip_block`](Self::ip_block): an
    /// answer IP on this set is never treated as a block hit, so a big CDN that
    /// shares address space with a flagged host still resolves. Holds the built-in
    /// CDN allowlist, which is always active and not user-editable. `None` (the
    /// default) means no override, so every block hit stands.
    pub ip_allow: Option<Arc<IpBlocker>>,
    /// Only answer queries from private/internal IPs (RFC 1918, RFC 4193,
    /// loopback, link-local). Public source IPs get REFUSED.
    pub private_clients_only: Arc<AtomicBool>,
}

/// The address the custom block page is reached at, per family. A blocked `A`
/// query is answered with [`v4`](Self::v4) and a blocked `AAAA` with
/// [`v6`](Self::v6); a family with no address falls back to the null IP so the
/// connection still fails fast rather than leaking to a real host.
#[derive(Clone, Debug)]
pub struct BlockPageTarget {
    /// The IPv4 the block-page server listens on, if any.
    pub v4: Option<Ipv4Addr>,
    /// The IPv6 the block-page server listens on, if any.
    pub v6: Option<Ipv6Addr>,
}

impl PipelineOptions {
    /// Build options with a fresh IPv6 flag set to `enabled`, safe search off,
    /// blocked names answered with NXDOMAIN, the block page off, and DNSSEC
    /// validation off.
    pub fn with_ipv6(enabled: bool) -> Self {
        Self {
            ipv6_enabled: Arc::new(AtomicBool::new(enabled)),
            safe_search: Arc::new(AtomicBool::new(false)),
            uncloak_cname: Arc::new(AtomicBool::new(false)),
            block_null_ip: Arc::new(AtomicBool::new(false)),
            block_page: Arc::new(ArcSwapOption::empty()),
            block_ttl: Arc::new(AtomicU32::new(DEFAULT_BLOCK_TTL)),
            dnssec_validate: Arc::new(AtomicBool::new(false)),
            pause_until: Arc::new(AtomicU64::new(0)),
            drain_until: Arc::new(AtomicU64::new(0)),
            ip_block: None,
            ip_allow: None,
            private_clients_only: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Default for PipelineOptions {
    fn default() -> Self {
        Self::with_ipv6(false)
    }
}

/// How a query was answered: where the answer came from and, when it came from
/// an upstream, which resolver gave it. Carried out of [`Pipeline::answer`] so
/// [`Pipeline::handle`] can record both on the query.
struct Answered {
    source: AnswerSource,
    resolver: Option<Arc<str>>,
    /// The DNSSEC verdict for an upstream answer when validation was on; `None`
    /// for a local answer or when validation is off.
    dnssec: Option<DnssecStatus>,
    /// Which stage refused the answer, when `source` is [`AnswerSource::Blocked`].
    block_stage: Option<BlockStage>,
    /// The forwarding rule that answered, if any.
    forward: Option<ForwardTrace>,
    /// Key of the list behind a name or CNAME block.
    block_list: Option<Arc<str>>,
    /// JustZone entry that answered, for the trace.
    zone: Option<String>,
}

impl Answered {
    /// An answer produced without a tracked upstream resolver (cache, block,
    /// rewrite, local). Never carries a DNSSEC verdict.
    fn local(source: AnswerSource) -> Self {
        Self {
            source,
            resolver: None,
            dnssec: None,
            block_stage: None,
            forward: None,
            block_list: None,
            zone: None,
        }
    }

    /// A blocked answer refused at `stage`.
    fn blocked(stage: BlockStage) -> Self {
        Self {
            source: AnswerSource::Blocked,
            resolver: None,
            dnssec: None,
            block_stage: Some(stage),
            forward: None,
            block_list: None,
            zone: None,
        }
    }

    /// A list block, tagged with the list's key.
    fn blocked_by(stage: BlockStage, list: Arc<str>) -> Self {
        let mut answered = Self::blocked(stage);
        answered.block_list = Some(list);
        answered
    }

    /// An upstream answer attributed to `resolver` (which may be `None` if the
    /// lookup failed before any resolver answered), with its DNSSEC verdict when
    /// validation was on.
    fn upstream(resolver: Option<Arc<str>>, dnssec: Option<DnssecStatus>) -> Self {
        Self {
            source: AnswerSource::Upstream,
            resolver,
            dnssec,
            block_stage: None,
            forward: None,
            block_list: None,
            zone: None,
        }
    }

    fn with_forward(mut self, forward: Option<ForwardTrace>) -> Self {
        self.forward = forward;
        self
    }
}

pub struct Pipeline<R> {
    cache: DnsCache,
    /// The resolver a cache miss is forwarded to. Held as `Arc<R>` rather than a
    /// concrete router so it can be a `SharedRouter` (live-swappable) in the
    /// binary and a plain `Router` in tests.
    router: Arc<R>,
    options: PipelineOptions,
    observer: Option<Arc<dyn QueryObserver>>,
    policy_engine: Option<Arc<PolicyEngine>>,
    phishing: Option<Arc<PhishingDetector>>,
    rewriter: Option<Arc<Rewriter>>,
    /// Conditional Forwarding rules, consulted right after the rewrites.
    forwarder: Option<Arc<Forwarder>>,
    /// JustZone, after rewrites and module names.
    zones: Option<Arc<Zones>>,
    /// Upstream lookups in flight, per key: concurrent misses and refreshes for
    /// the same name share one upstream query. Bounded by the listeners'
    /// in-flight limits, each entry removed when its lookup ends.
    inflight: Arc<Mutex<HashMap<CacheKey, Flight>>>,
    /// The DNSSEC switch as last seen, to clear the cache when it flips.
    dnssec_seen: AtomicBool,
}

impl<R: Resolve + Send + Sync + 'static> Pipeline<R> {
    pub fn new(cache: DnsCache, router: Arc<R>, options: PipelineOptions) -> Self {
        Self {
            cache,
            router,
            observer: None,
            policy_engine: None,
            phishing: None,
            rewriter: None,
            forwarder: None,
            zones: None,
            inflight: Arc::new(Mutex::new(HashMap::new())),
            dnssec_seen: AtomicBool::new(options.dnssec_validate.load(Ordering::Relaxed)),
            options,
        }
    }

    /// Report every handled query to `observer`, which feeds the query log.
    #[must_use]
    pub fn with_observer(mut self, observer: Arc<dyn QueryObserver>) -> Self {
        self.observer = Some(observer);
        self
    }

    /// Filter queries through `engine`: a name blocked for the query's client is
    /// refused before any cache or upstream lookup. The engine resolves the
    /// client to its effective policy (device, group or global default). Without
    /// one, nothing is blocked.
    #[must_use]
    pub fn with_policy_engine(mut self, engine: Arc<PolicyEngine>) -> Self {
        self.policy_engine = Some(engine);
        self
    }

    /// Check each query's name with `detector` for a lookalike/Punycode brand
    /// imitation or a newly registered domain. A warn-mode hit only marks the
    /// query (the answer is unchanged); a block-mode hit refuses it before any
    /// lookup, like the policy block. Without one, nothing is checked.
    #[must_use]
    pub fn with_phishing_detector(mut self, detector: Arc<PhishingDetector>) -> Self {
        self.phishing = Some(detector);
        self
    }

    /// Answer names with a local rewrite from `rewriter` instead of forwarding
    /// them. Without one, nothing is rewritten.
    #[must_use]
    pub fn with_rewriter(mut self, rewriter: Arc<Rewriter>) -> Self {
        self.rewriter = Some(rewriter);
        self
    }

    /// Send zones matched by a Conditional Forwarding rule to the rule's own
    /// targets. Without one, nothing is forwarded conditionally.
    #[must_use]
    pub fn with_forwarder(mut self, forwarder: Arc<Forwarder>) -> Self {
        self.forwarder = Some(forwarder);
        self
    }

    /// Answer names in JustZone zones locally.
    #[must_use]
    pub fn with_zones(mut self, zones: Arc<Zones>) -> Self {
        self.zones = Some(zones);
        self
    }

    /// Turn a request message into a response, recording how it was answered.
    pub async fn handle(&self, request: &Message, client: IpAddr) -> Message {
        let start = Instant::now();

        // An IPv4-mapped IPv6 peer (dual-stack socket) is the IPv4 client.
        let client = client.to_canonical();

        // Public clients refused when the guard is on.
        if self.options.private_clients_only.load(Ordering::Relaxed)
            && !is_private_ip(client)
        {
            let mut refused = Message::query();
            refused.metadata.id = request.id;
            refused.metadata.message_type = MessageType::Response;
            refused.metadata.op_code = request.op_code;
            refused.metadata.recursion_desired = request.recursion_desired;
            refused.metadata.recursion_available = false;
            refused.metadata.response_code = ResponseCode::Refused;
            if let Some(q) = request.queries.first().cloned() {
                refused.add_query(q);
            }
            return refused;
        }

        let mut response = Message::query();
        response.metadata.id = request.id;
        response.metadata.message_type = MessageType::Response;
        response.metadata.op_code = request.op_code;
        response.metadata.recursion_desired = request.recursion_desired;
        response.metadata.recursion_available = true;

        // RFC 6891: a request with OPT gets OPT back; DO is echoed (RFC 3225).
        let dnssec_ok = request
            .edns
            .as_ref()
            .is_some_and(|edns| edns.flags().dnssec_ok);
        if request.edns.is_some() {
            let mut edns = Edns::new();
            edns.set_max_payload(EDNS_PAYLOAD).set_dnssec_ok(dnssec_ok);
            response.set_edns(edns);
        }

        if request.op_code != OpCode::Query {
            response.metadata.response_code = ResponseCode::NotImp;
            return response;
        }

        let Some(query) = request.queries.first().cloned() else {
            // No question to answer, so nothing meaningful to record either.
            response.metadata.response_code = ResponseCode::FormErr;
            return response;
        };
        response.add_query(query.clone());

        // One lowercase ASCII form per query for every rule match and the log:
        // `Name`'s Display decodes `xn--` labels to Unicode, which ASCII rules
        // never match.
        let name = query.name().to_ascii().to_ascii_lowercase();
        // A rewrite still wins over this inside `answer`.
        let rule = self
            .forwarder
            .as_ref()
            .and_then(|forwarder| forwarder.lookup(&name, client));
        let unfiltered = rule.as_ref().is_some_and(|rule| !rule.filter);
        // Eigene Freigabe im Geltungsbereich des Clients: schlaegt auch
        // Phishing/NRD, CNAME-Uncloaking und Antwort-IP. Nur nachsehen, wenn
        // eine dieser Schichten aktiv ist.
        let layers_on = self.phishing.is_some()
            || self.options.uncloak_cname.load(Ordering::Relaxed)
            || self
                .options
                .ip_block
                .as_ref()
                .is_some_and(|block| !block.is_empty());
        let allowed = !unfiltered
            && layers_on
            && self
                .policy_engine
                .as_ref()
                .is_some_and(|engine| engine.allows(client, &name));
        // Compute the phishing verdict once, up front: it decides whether to block
        // and is recorded on the query whatever the answer source. A warn-mode hit
        // leaves the answer untouched; a block-mode hit refuses it in `answer`.
        let phishing = if unfiltered || allowed {
            None
        } else {
            self.phishing
                .as_ref()
                .and_then(|detector| detector.check(&name))
        };

        let mut answered = self
            .answer(
                &query,
                &name,
                &mut response,
                client,
                phishing.as_ref(),
                rule,
                allowed,
            )
            .await;
        let unfiltered = answered
            .forward
            .as_ref()
            .is_some_and(|forward| !forward.filtered);

        // A user's own rewrite is trusted and exempt from the phishing block, so a
        // rewritten name carries no phishing marker: without this, a block-mode hit
        // would record a "blocked" verdict on a name the rewrite actually answered.
        let phishing = if answered.source == AnswerSource::Rewrite {
            None
        } else {
            phishing
        };

        // Response-IP filter: an upstream or cached answer that resolves to a
        // blocked IP is refused wholesale with the configured block answer, like a
        // name block. Only resolved answers are checked: a rewrite, safe-search or
        // local answer is trusted, and a name block has no real address to inspect.
        // Honours the troubleshooting pause, like every other block.
        let mut block_reason: Option<&'static str> = None;
        if matches!(
            answered.source,
            AnswerSource::Upstream | AnswerSource::Cache
        ) && !unfiltered
            && !allowed
            && !self.blocking_paused()
        {
            if let Some(ip_block) = &self.options.ip_block {
                let ip_allow = self.options.ip_allow.as_deref();
                if !ip_block.is_empty() && answer_hits_ip_block(&response, ip_block, ip_allow) {
                    // Drop the leaked records before writing the block answer, the
                    // same way the CNAME uncloak path does.
                    response.answers.clear();
                    response.metadata.response_code = ResponseCode::NoError;
                    self.write_block_answer(&query, &mut response);
                    answered = Answered::blocked(BlockStage::ResponseIp);
                    block_reason = Some("threat-ip");
                }
            }
        }

        // IPv6 companion to the response-IP filter. The filter above only reads A
        // (IPv4) records, so a threat domain that also publishes AAAA would stay
        // reachable over IPv6 (Happy Eyeballs). When this is an AAAA answer and the
        // same name's A record — already cached from its own lookup — lands on the
        // block set, refuse the AAAA too. Best-effort: it closes the common case
        // (the A is normally resolved alongside or before the AAAA); AAAA-off
        // remains the complete protection, since the threat intel is IPv4-only.
        if block_reason.is_none()
            && !unfiltered
            && !allowed
            && matches!(
                answered.source,
                AnswerSource::Upstream | AnswerSource::Cache
            )
            && !self.blocking_paused()
            && query.query_type() == RecordType::AAAA
            && !response.answers.is_empty()
        {
            if let Some(ip_block) = &self.options.ip_block {
                let ip_allow = self.options.ip_allow.as_deref();
                if !ip_block.is_empty()
                    && self
                        .sibling_a_hits_ip_block(&query, ip_block, ip_allow)
                        .await
                {
                    response.answers.clear();
                    response.metadata.response_code = ResponseCode::NoError;
                    self.write_block_answer(&query, &mut response);
                    answered = Answered::blocked(BlockStage::ResponseIp);
                    block_reason = Some("threat-ip");
                }
            }
        }

        if let Some(observer) = &self.observer {
            observer.observe(QueryRecord {
                client,
                name,
                record_type: u16::from(query.query_type()),
                response_code: u16::from(response.response_code),
                source: answered.source,
                duration: start.elapsed(),
                answers: u16::try_from(response.answers.len()).unwrap_or(u16::MAX),
                addresses: answer_addresses(&response),
                resolver: answered.resolver.as_deref().map(str::to_owned),
                dnssec: answered.dnssec,
                phishing,
                block_reason,
                block_stage: answered.block_stage,
                block_list: answered.block_list.clone(),
                paused: self.blocking_paused(),
                forward: answered.forward.clone(),
                zone: answered.zone.clone(),
            });
        }
        // Background PTR naming for the log; never waits.
        if let Some(forwarder) = &self.forwarder {
            forwarder.note_client(client);
        }

        // RRSIG/NSEC only for clients that asked for DNSSEC records (RFC 4035).
        response.maybe_strip_dnssec_records(dnssec_ok)
    }

    /// Fill `response` with the answer to `query` for `client` and report where
    /// it came from. The client decides which filtering policy applies.
    #[allow(clippy::too_many_arguments)]
    async fn answer(
        &self,
        query: &Query,
        name: &str,
        response: &mut Message,
        client: IpAddr,
        phishing: Option<&PhishingHit>,
        rule: Option<Arc<CompiledRule>>,
        allowed: bool,
    ) -> Answered {
        // A local rewrite is answered first — before the block check and any
        // lookup — and owns the name for every record type. A user's own rewrite
        // is trusted, so it is exempt from the phishing block below.
        if let Some(rewriter) = &self.rewriter {
            if let Some(ips) = rewriter.lookup(name) {
                self.answer_rewrite(query, response, &ips);
                return Answered::local(AnswerSource::Rewrite);
            }
            // JustPort SRV names (e.g. `_minecraft._tcp.mc.justdns`).
            if let Some(records) = rewriter.lookup_srv(name) {
                self.answer_srv(query, response, &records, rewriter);
                return Answered::local(AnswerSource::Rewrite);
            }
        }

        // JustZone: trusted like a rewrite, so no filter below applies.
        if let Some(found) = self.zone_lookup(name) {
            return self.answer_zone(query, response, client, found).await;
        }

        // A troubleshooting pause disables every block below (policy, phishing and
        // the uncloak check) until its deadline passes, so a name that a list would
        // refuse resolves normally while the admin hunts down a false positive.
        // Rewrites above are unaffected — a local answer is not a block.
        let blocking_paused = self.blocking_paused();
        // An unfiltered forwarding rule skips policy and phishing entirely.
        let filtered = rule.as_ref().is_none_or(|rule| rule.filter);
        let forward = |via: Option<Arc<str>>| {
            rule.as_ref().map(|rule| ForwardTrace {
                rule: rule.label.to_string(),
                via: via.map(|via| via.to_string()),
                filtered: rule.filter,
            })
        };

        // Blocked names are refused before any lookup, under the policy that
        // applies to this client (its device, its group, or the global default).
        // How depends on the block response: the null IP (so a connection to the
        // blocked host fails at once) or NXDOMAIN (the name simply does not exist).
        if !blocking_paused && filtered {
            if let Some(engine) = &self.policy_engine {
                if let Some(list) = engine.block_list(client, name) {
                    self.write_block_answer(query, response);
                    return Answered::blocked_by(BlockStage::NameBlock, list);
                }
            }
        }

        // A block-mode phishing hit refuses the name here, exactly like a policy
        // block and with the same block answer. A warn-mode hit falls through: the
        // answer is resolved normally and only the recorded marker reflects it.
        if !blocking_paused && filtered {
            if let Some(hit) = phishing {
                if hit.mode == PhishingMode::Block {
                    self.write_block_answer(query, response);
                    return Answered::blocked(BlockStage::Phishing);
                }
            }
        }

        // IPv6 off: answer AAAA with NODATA without touching cache or upstream.
        if query.query_type() == RecordType::AAAA
            && !self.options.ipv6_enabled.load(Ordering::Relaxed)
        {
            response.metadata.response_code = ResponseCode::NoError;
            return Answered::local(AnswerSource::Local);
        }

        // Safe search: force the big search engines to their filtered endpoint
        // by resolving that target and returning it under a CNAME. Checked before
        // the cache so a previously cached unfiltered answer is never served, and
        // never cached itself so flipping the flag off takes effect at once.
        if filtered && self.options.safe_search.load(Ordering::Relaxed) {
            if let Some(target) = safesearch::target(query.name(), query.query_type()) {
                return self.answer_safe_search(query, response, target).await;
            }
        }

        let key = match &rule {
            Some(rule) => {
                CacheKey::scoped(query.name(), query.query_type(), rule.cache_scope.clone())
            }
            None => CacheKey::new(query.name(), query.query_type()),
        };

        self.sync_dnssec();

        if let Some(hit) = self.cache.get(&key).await {
            let CacheHit {
                response: cached,
                needs_refresh,
            } = hit;
            apply_cached(response, cached);
            // A cached answer can still be CNAME-cloaked: check its chain, so a
            // tracker is blocked whether the answer is fresh or served from cache.
            if filtered && !allowed {
                if let Some(blocked) = self.uncloak(query, response, client) {
                    return blocked;
                }
            }
            // The answer is already served; a near-expiry or stale entry is
            // renewed behind it so the next client keeps hitting a warm cache.
            if needs_refresh {
                self.spawn_refresh(key, query.name().clone(), query.query_type(), rule.clone());
            }
            let mut cached = Answered::local(AnswerSource::Cache).with_forward(forward(None));
            if let Some(rule) = &rule {
                cached.resolver = Some(rule.log_label.clone());
            }
            return cached;
        }

        let (resolver, dnssec) = match self
            .flight(key, query.name().clone(), query.query_type(), rule.clone())
            .await
        {
            Ok(resolved) => {
                // DNSSEC: the upstream client derives the verdict from the
                // validating resolver's AD flag (Secure/Insecure) and confirms a
                // Bogus answer with a checking-disabled retry. A Bogus answer is
                // a validation failure, not a usable answer: a validating
                // resolver must withhold it (RFC 4035 §5.5), so it becomes
                // SERVFAIL with no answers and is never cached — a forged or
                // tampered answer thus never reaches the client. The client only
                // sets a verdict while validation is on, so with it off the Bogus
                // branch stays inert and no verdict is recorded.
                if resolved.dnssec == Some(DnssecStatus::Bogus) {
                    crate::limited_warn!(
                        "DNSSEC validation failed (Bogus), refusing with SERVFAIL",
                        name = %query.name(),
                        record_type = %query.query_type(),
                        resolver = resolved.resolver.as_deref().unwrap_or("?")
                    );
                    response.metadata.response_code = ResponseCode::ServFail;
                } else {
                    // Cached by the flight itself.
                    response.metadata.response_code = resolved.response.response_code;
                    for record in &resolved.response.answers {
                        response.add_answer(record.clone());
                    }
                }
                (resolved.resolver, resolved.dnssec)
            }
            Err(_) => {
                response.metadata.response_code = ResponseCode::ServFail;
                (None, None)
            }
        };

        // Uncloak a CNAME-cloaked tracker: the real upstream answer is already
        // cached above, so a later cache hit still runs this check, and lifting
        // the block restores the real answer.
        // Freigegebener Anfragename bleibt frei, auch bei geblocktem CNAME-Ziel.
        if filtered && !allowed {
            if let Some(blocked) = self.uncloak(query, response, client) {
                return blocked;
            }
        }

        match &rule {
            Some(rule) => Answered::upstream(Some(rule.log_label.clone()), dnssec)
                .with_forward(forward(resolver)),
            None => Answered::upstream(resolver, dnssec),
        }
    }

    /// Whether the IPv4 (A) answer for `query`'s name — read from the cache only,
    /// with no extra upstream lookup — lands on the response-IP block set. Used to
    /// carry an IPv4 response-IP block over to the name's AAAA answer so the block
    /// is not bypassed over IPv6. Returns `false` when the A record is not cached
    /// (nothing to decide on) or is allow-listed.
    async fn sibling_a_hits_ip_block(
        &self,
        query: &Query,
        ip_block: &IpBlocker,
        ip_allow: Option<&IpBlocker>,
    ) -> bool {
        let key = CacheKey::new(query.name(), RecordType::A);
        let Some(hit) = self.cache.get(&key).await else {
            return false;
        };
        let CachedResponse::Positive(records, _) = hit.response else {
            return false;
        };
        records.iter().any(|record| match &record.data {
            RData::A(a) => {
                let ip = a.0;
                if ip_allow.is_some_and(|allow| allow.contains(ip)) {
                    return false;
                }
                ip_block.contains(ip)
            }
            _ => false,
        })
    }

    /// Whether the troubleshooting pause is in force right now: armed (a non-zero
    /// deadline) and the deadline has not yet passed. Read once per query.
    /// Ausfallprobe läuft: Listener verwerfen Anfragen.
    pub fn draining(&self) -> bool {
        let until = self.options.drain_until.load(Ordering::Relaxed);
        until != 0 && now_ms() < until
    }

    fn blocking_paused(&self) -> bool {
        let until = self.options.pause_until.load(Ordering::Relaxed);
        until != 0 && now_ms() < until
    }

    /// Write the configured block answer for `query` into `response`: the block
    /// page redirect when it is on, else the null IP, else NXDOMAIN. The caller
    /// clears any upstream records first.
    fn write_block_answer(&self, query: &Query, response: &mut Message) {
        let ttl = self.block_ttl();
        response.authorities.clear();
        if let Some(target) = self.options.block_page.load_full() {
            self.answer_blocked_redirect(query, response, &target, ttl);
        } else if self.options.block_null_ip.load(Ordering::Relaxed) {
            self.answer_blocked_null_ip(query, response, ttl);
        } else {
            response.metadata.response_code = ResponseCode::NXDomain;
        }
        // NODATA/NXDOMAIN: SOA, damit Clients nur `ttl` lang negativ cachen.
        if response.answers.is_empty() {
            response.add_authority(block_soa(query.name(), ttl));
        }
    }

    fn block_ttl(&self) -> u32 {
        self.options
            .block_ttl
            .load(Ordering::Relaxed)
            .min(MAX_BLOCK_TTL)
    }

    /// When uncloaking is on, inspect the CNAME targets in the assembled answer
    /// and, if any is blocked under this client's policy, replace the whole answer
    /// with a block answer. A CNAME-cloaked tracker hides behind a first-party
    /// name that is itself on no list, so the block is only visible on the chain's
    /// targets. Returns `Some(blocked)` when it acted, `None` to leave the answer
    /// untouched. We never resolve further — only the records the upstream already
    /// returned are inspected — so there is no extra lookup and no loop risk.
    /// Eine offene Pause blockt hier nicht: der Name hat die Namenspruefung schon
    /// passiert, sonst waere nie aufgeloest worden.
    fn uncloak(&self, query: &Query, response: &mut Message, client: IpAddr) -> Option<Answered> {
        if !self.options.uncloak_cname.load(Ordering::Relaxed) {
            return None;
        }
        // Uncloaking is a block, so the troubleshooting pause lifts it too: a
        // cloaked tracker's real answer passes through while blocking is paused.
        if self.blocking_paused() {
            return None;
        }
        let engine = self.policy_engine.as_ref()?;
        let list = response
            .answers
            .iter()
            .find_map(|record| match &record.data {
                RData::CNAME(CNAME(target)) => {
                    engine.block_list_on_answer(client, &target.to_ascii().to_ascii_lowercase())
                }
                _ => None,
            })?;
        // Drop the leaked records before writing the block answer.
        response.answers.clear();
        response.metadata.response_code = ResponseCode::NoError;
        self.write_block_answer(query, response);
        Some(Answered::blocked_by(BlockStage::CnameUncloak, list))
    }

    /// Refresh `key` from upstream in the background and store the fresh answer,
    /// so the serving path never waits on it. Joins a lookup already in flight.
    fn spawn_refresh(
        &self,
        key: CacheKey,
        name: Name,
        record_type: RecordType,
        rule: Option<Arc<CompiledRule>>,
    ) {
        drop(self.flight(key, name, record_type, rule));
    }

    /// The upstream lookup for `key`: joins one already in flight, else starts
    /// one. The lookup runs as its own task, so it finishes, caches its answer
    /// and leaves the in-flight map even when every waiter has gone. A Bogus
    /// answer is never cached (see the miss path).
    fn flight(
        &self,
        key: CacheKey,
        name: Name,
        record_type: RecordType,
        rule: Option<Arc<CompiledRule>>,
    ) -> Flight {
        let mut inflight = self.inflight.lock().expect("in-flight map is not poisoned");
        if let Some(flight) = inflight.get(&key) {
            return flight.clone();
        }

        let cache = self.cache.clone();
        let router = self.router.clone();
        let map = self.inflight.clone();
        let task_key = key.clone();
        let task = tokio::spawn(async move {
            let result = match rule {
                Some(rule) => rule.resolve(name, record_type).await,
                None => router.resolve(name, record_type).await,
            };
            if let Ok(resolved) = &result {
                if resolved.dnssec != Some(DnssecStatus::Bogus) {
                    cache
                        .insert(task_key.clone(), entry_from_response(&resolved.response))
                        .await;
                }
            }
            map.lock()
                .expect("in-flight map is not poisoned")
                .remove(&task_key);
            result
        });
        let flight = async move {
            task.await
                .unwrap_or_else(|error| Err(ProtoError::from(error.to_string())))
        }
        .boxed()
        .shared();
        inflight.insert(key, flight.clone());
        flight
    }

    /// Answer a blocked `query` with the null IP: `0.0.0.0` for an A query, `::`
    /// for an AAAA query, and NODATA (NOERROR with no answer) for any other type.
    /// The client then fails to connect to the blocked host at once, which apps
    /// and video players handle more gracefully than a retried NXDOMAIN.
    fn answer_blocked_null_ip(&self, query: &Query, response: &mut Message, ttl: u32) {
        response.metadata.response_code = ResponseCode::NoError;
        let name = query.name().clone();
        match query.query_type() {
            RecordType::A => {
                response.add_answer(Record::from_rdata(
                    name,
                    ttl,
                    RData::A(A(Ipv4Addr::UNSPECIFIED)),
                ));
            }
            RecordType::AAAA => {
                response.add_answer(Record::from_rdata(
                    name,
                    ttl,
                    RData::AAAA(AAAA(Ipv6Addr::UNSPECIFIED)),
                ));
            }
            _ => {}
        }
    }

    /// Answer a blocked `query` by pointing it at the block-page server: an `A`
    /// query gets the configured IPv4 **only when one is set**, an `AAAA` query the
    /// configured IPv6 **only when one is set** — with none, each is NODATA (not
    /// `0.0.0.0` / `::`), and any other type is NODATA too. The browser then
    /// connects to the block page instead of the blocked host.
    ///
    /// Neither family is ever answered with the all-zeros address. A browser
    /// rejects `0.0.0.0` / `::` outright with `ERR_ADDRESS_INVALID` rather than
    /// showing an error it can explain, so when this node has no block-page IP of
    /// its own (the page is on cluster-wide but `server_ipv4` is unset here, or it
    /// was mis-typed to something that is not an IP) NODATA is the clean fallback:
    /// the name resolves to nothing and the browser reports a plain "can't reach",
    /// not the scary invalid-address page. A dual-stack browser also prefers IPv6,
    /// so a stray `::` would shadow a correct `A` — another reason to stay empty.
    fn answer_blocked_redirect(
        &self,
        query: &Query,
        response: &mut Message,
        target: &BlockPageTarget,
        ttl: u32,
    ) {
        response.metadata.response_code = ResponseCode::NoError;
        let name = query.name().clone();
        match query.query_type() {
            // Only answer A with a real configured IPv4. Without one, leave the
            // answer empty (NODATA) rather than returning 0.0.0.0.
            RecordType::A => {
                if let Some(ip) = target.v4 {
                    response.add_answer(Record::from_rdata(name, ttl, RData::A(A(ip))));
                }
            }
            // Only answer AAAA with a real configured IPv6. Without one, leave the
            // answer empty (NODATA) so the client falls back to the IPv4 block page.
            RecordType::AAAA => {
                if let Some(ip) = target.v6 {
                    response.add_answer(Record::from_rdata(name, ttl, RData::AAAA(AAAA(ip))));
                }
            }
            _ => {}
        }
    }

    /// Answer `query` from a rewrite's `ips`. An A query gets the IPv4 addresses
    /// and an AAAA query the IPv6 ones (the latter only when IPv6 is enabled);
    /// any other type, or a family with no address, is NODATA (NOERROR with no
    /// answers). Either way the name is owned locally and never forwarded.
    fn answer_rewrite(&self, query: &Query, response: &mut Message, ips: &[IpAddr]) {
        response.metadata.response_code = ResponseCode::NoError;
        let name = query.name().clone();
        match query.query_type() {
            RecordType::A => {
                for ip in ips {
                    if let IpAddr::V4(v4) = ip {
                        response.add_answer(Record::from_rdata(
                            name.clone(),
                            REWRITE_TTL,
                            RData::A(A(*v4)),
                        ));
                    }
                }
            }
            RecordType::AAAA if self.options.ipv6_enabled.load(Ordering::Relaxed) => {
                for ip in ips {
                    if let IpAddr::V6(v6) = ip {
                        response.add_answer(Record::from_rdata(
                            name.clone(),
                            REWRITE_TTL,
                            RData::AAAA(AAAA(*v6)),
                        ));
                    }
                }
            }
            _ => {}
        }
    }

    /// Address records of `ips` for `qtype` under `owner`.
    fn add_addresses(
        &self,
        response: &mut Message,
        owner: &Name,
        qtype: RecordType,
        ips: &[IpAddr],
        ttl: u32,
    ) {
        let ipv6 = self.options.ipv6_enabled.load(Ordering::Relaxed);
        for ip in ips {
            let rdata = match (qtype, ip) {
                (RecordType::A, IpAddr::V4(v4)) => RData::A(A(*v4)),
                (RecordType::AAAA, IpAddr::V6(v6)) if ipv6 => RData::AAAA(AAAA(*v6)),
                _ => continue,
            };
            response.add_answer(Record::from_rdata(owner.clone(), ttl, rdata));
        }
    }

    /// JustZone match for `name`. A pass-on entry counts as no match: the name
    /// takes the normal path, even below a wildcard of its zone.
    fn zone_lookup(&self, name: &str) -> Option<ZoneLookup> {
        let found = self.zones.as_ref()?.lookup(name)?;
        match &found {
            ZoneLookup::Entry(hit) if hit.answer == ZoneAnswer::Forward => None,
            _ => Some(found),
        }
    }

    /// Answer from a JustZone entry. Addresses: A/AAAA, other types NODATA.
    /// CNAME: the CNAME, then the target from rewrite, zone or upstream
    /// (unfiltered, cached, Conditional Forwarding applies).
    async fn answer_zone(
        &self,
        query: &Query,
        response: &mut Message,
        client: IpAddr,
        found: ZoneLookup,
    ) -> Answered {
        response.metadata.response_code = ResponseCode::NoError;
        let qtype = query.query_type();
        let mut owner = query.name().clone();
        let mut answered = Answered::local(AnswerSource::Rewrite);
        let mut detail: Option<String> = None;
        let mut next = Some(found);
        let mut depth = 0;
        while let Some(found) = next.take() {
            depth += 1;
            if depth > MAX_CHAIN + 1 {
                break;
            }
            let hit = match found {
                ZoneLookup::NoData(zone) => {
                    detail.get_or_insert_with(|| format!("JustZone: {zone}"));
                    break;
                }
                ZoneLookup::NxDomain(zone) => {
                    response.metadata.response_code = ResponseCode::NXDomain;
                    detail.get_or_insert_with(|| format!("JustZone: {zone}"));
                    break;
                }
                ZoneLookup::Entry(hit) => hit,
            };
            match &hit.answer {
                ZoneAnswer::Address { ips, aliases } => {
                    detail.get_or_insert_with(|| format!("JustZone: {}", hit.owner));
                    let mut all = ips.clone();
                    if let Some(rewriter) = &self.rewriter {
                        for alias in aliases {
                            for ip in rewriter.alias_ips(alias).unwrap_or_default() {
                                if !all.contains(&ip) {
                                    all.push(ip);
                                }
                            }
                        }
                    }
                    self.add_addresses(response, &owner, qtype, &all, hit.ttl);
                }
                // Filtered out by `zone_lookup`.
                ZoneAnswer::Forward => break,
                ZoneAnswer::Cname(target) => {
                    detail.get_or_insert_with(|| format!("JustZone: {} → {target}", hit.owner));
                    let Ok(target_name) = Name::from_ascii(format!("{target}.")) else {
                        break;
                    };
                    response.add_answer(Record::from_rdata(
                        owner.clone(),
                        hit.ttl,
                        RData::CNAME(CNAME(target_name.clone())),
                    ));
                    if qtype == RecordType::CNAME {
                        break;
                    }
                    if let Some(ips) = self.rewriter.as_ref().and_then(|r| r.lookup(target)) {
                        self.add_addresses(response, &target_name, qtype, &ips, REWRITE_TTL);
                        break;
                    }
                    if let Some(found) = self.zone_lookup(target) {
                        owner = target_name;
                        next = Some(found);
                        continue;
                    }
                    answered = self
                        .resolve_zone_target(target_name, qtype, client, response)
                        .await;
                }
            }
        }
        answered.zone = detail;
        answered
    }

    /// Answers cached under the other DNSSEC setting are dropped, so a switch
    /// to validation never serves an unvalidated cached answer.
    fn sync_dnssec(&self) {
        let validate = self.options.dnssec_validate.load(Ordering::Relaxed);
        if self.dnssec_seen.swap(validate, Ordering::Relaxed) != validate {
            self.cache.clear();
        }
    }

    /// Resolve a JustZone CNAME target outside every zone: cache, then upstream
    /// or its Conditional Forwarding rule. No block list, no response-IP check.
    async fn resolve_zone_target(
        &self,
        target: Name,
        qtype: RecordType,
        client: IpAddr,
        response: &mut Message,
    ) -> Answered {
        let mut answered = Answered::local(AnswerSource::Rewrite);
        if qtype == RecordType::AAAA && !self.options.ipv6_enabled.load(Ordering::Relaxed) {
            return answered;
        }
        let rule = self.forwarder.as_ref().and_then(|forwarder| {
            forwarder.lookup(&target.to_ascii().to_ascii_lowercase(), client)
        });
        let key = match &rule {
            Some(rule) => CacheKey::scoped(&target, qtype, rule.cache_scope.clone()),
            None => CacheKey::new(&target, qtype),
        };
        self.sync_dnssec();
        if let Some(hit) = self.cache.get(&key).await {
            apply_cached(response, hit.response);
            if hit.needs_refresh {
                self.spawn_refresh(key, target, qtype, rule.clone());
            }
            answered.resolver = rule.map(|rule| rule.log_label.clone());
            return answered;
        }
        match self.flight(key, target, qtype, rule.clone()).await {
            Ok(resolved) if resolved.dnssec == Some(DnssecStatus::Bogus) => {
                response.answers.clear();
                response.metadata.response_code = ResponseCode::ServFail;
            }
            Ok(resolved) => {
                response.metadata.response_code = resolved.response.response_code;
                for record in &resolved.response.answers {
                    response.add_answer(record.clone());
                }
                answered.resolver = match &rule {
                    Some(rule) => Some(rule.log_label.clone()),
                    None => resolved.resolver,
                };
            }
            Err(_) => {
                response.answers.clear();
                response.metadata.response_code = ResponseCode::ServFail;
            }
        }
        answered
    }

    /// Answer a module-owned SRV name: SRV records for an SRV query, the
    /// targets' local addresses as additionals, NODATA for any other type.
    fn answer_srv(
        &self,
        query: &Query,
        response: &mut Message,
        records: &[SrvRecord],
        rewriter: &Rewriter,
    ) {
        response.metadata.response_code = ResponseCode::NoError;
        if query.query_type() != RecordType::SRV {
            return;
        }
        let ipv6 = self.options.ipv6_enabled.load(Ordering::Relaxed);
        for record in records {
            let Ok(target) = Name::from_ascii(format!("{}.", record.target)) else {
                continue;
            };
            response.add_answer(Record::from_rdata(
                query.name().clone(),
                REWRITE_TTL,
                RData::SRV(SRV::new(
                    record.priority,
                    record.weight,
                    record.port,
                    target.clone(),
                )),
            ));
            for ip in rewriter.lookup(&record.target).unwrap_or_default() {
                let rdata = match ip {
                    IpAddr::V4(v4) => RData::A(A(v4)),
                    IpAddr::V6(v6) if ipv6 => RData::AAAA(AAAA(v6)),
                    IpAddr::V6(_) => continue,
                };
                response.add_additional(Record::from_rdata(target.clone(), REWRITE_TTL, rdata));
            }
        }
    }

    /// Answer `query` from its safe-search `target`: resolve the target for the
    /// same record type upstream, then return a CNAME from the queried name to
    /// the target followed by the target's address records. Not cached, so the
    /// mapping disappears the instant safe search is switched off.
    async fn answer_safe_search(
        &self,
        query: &Query,
        response: &mut Message,
        target: Name,
    ) -> Answered {
        let resolver = match self
            .router
            .resolve(target.clone(), query.query_type())
            .await
        {
            Ok(resolved) => {
                response.metadata.response_code = resolved.response.response_code;
                response.add_answer(Record::from_rdata(
                    query.name().clone(),
                    REWRITE_TTL,
                    RData::CNAME(CNAME(target)),
                ));
                for record in &resolved.response.answers {
                    response.add_answer(record.clone());
                }
                resolved.resolver
            }
            Err(_) => {
                response.metadata.response_code = ResponseCode::ServFail;
                None
            }
        };
        // A safe-search answer is a local rewrite over a resolved target, not a
        // validated answer for the queried name, so it carries no DNSSEC verdict.
        Answered::upstream(resolver, None)
    }
}

/// Wall-clock milliseconds since the Unix epoch, for the blocking-pause
/// deadline. A clock before the epoch (never, in practice) reads as 0, which
/// simply makes an armed pause look already expired — fail-safe towards blocking.
/// RFC 1918, RFC 4193, loopback and link-local ranges.
fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()          // 127.0.0.0/8
            || v4.is_private()        // 10/8, 172.16/12, 192.168/16
            || v4.is_link_local()     // 169.254/16
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()          // ::1
            || is_ula(v6)             // fc00::/7
            || is_link_local_v6(v6)   // fe80::/10
        }
    }
}

fn is_ula(v6: std::net::Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xfe00) == 0xfc00
}

fn is_link_local_v6(v6: std::net::Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xffc0) == 0xfe80
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// The IPv4/IPv6 addresses in a response's answer section, in order. Non-address
/// records (CNAME, SOA, …) are skipped, so a CNAME chain reports only the final
/// addresses. Used to record what a query actually resolved to in the query log.
fn answer_addresses(response: &Message) -> Vec<IpAddr> {
    response
        .answers
        .iter()
        .filter_map(|record| match &record.data {
            RData::A(a) => Some(IpAddr::V4(a.0)),
            RData::AAAA(aaaa) => Some(IpAddr::V6(aaaa.0)),
            _ => None,
        })
        .collect()
}

/// Whether any IPv4 address in the answer is on the response-IP block set. Only
/// A records are checked (IPv4-only for now); one match means the whole answer is
/// refused.
fn answer_hits_ip_block(
    response: &Message,
    ip_block: &IpBlocker,
    ip_allow: Option<&IpBlocker>,
) -> bool {
    response.answers.iter().any(|record| match &record.data {
        RData::A(a) => {
            let ip = a.0;
            // An allow-listed answer IP overrides the block: it is never a hit, so
            // a big CDN sharing space with a flagged host still resolves. A mixed
            // answer still blocks on its other, non-allowed IPs.
            if ip_allow.is_some_and(|allow| allow.contains(ip)) {
                return false;
            }
            ip_block.contains(ip)
        }
        _ => false,
    })
}

/// Turn an upstream response into the cache entry to store for it: a positive
/// entry at the smallest record TTL, or a negative entry at the negative TTL.
/// Shared by the synchronous miss path and the background refresh.
fn entry_from_response(upstream: &DnsResponse) -> CachedEntry {
    let answers = &upstream.answers;
    if answers.is_empty() {
        CachedEntry::negative(
            upstream.response_code,
            Duration::from_secs(negative_ttl(upstream)),
        )
    } else {
        // A zero TTL is skipped by the cache.
        let ttl = answers.iter().map(|record| record.ttl).min().unwrap_or(0);
        CachedEntry::positive_with_code(
            answers.to_vec(),
            upstream.response_code,
            Duration::from_secs(u64::from(ttl)),
        )
    }
}

fn apply_cached(response: &mut Message, hit: CachedResponse) {
    match hit {
        CachedResponse::Positive(records, code) => {
            response.metadata.response_code = code;
            for record in records {
                response.add_answer(record);
            }
        }
        CachedResponse::Negative(code) => {
            response.metadata.response_code = code;
        }
    }
}

/// SOA für leere Block-Antworten: TTL und Minimum = `ttl` (RFC 2308).
fn block_soa(name: &Name, ttl: u32) -> Record {
    let host = |s: &str| Name::from_ascii(s).expect("static name");
    let timer = i32::try_from(ttl.max(1)).unwrap_or(i32::MAX);
    Record::from_rdata(
        name.clone(),
        ttl,
        RData::SOA(SOA::new(
            host("ns.justdns.invalid."),
            host("hostmaster.justdns.invalid."),
            1,
            timer,
            timer,
            timer,
            ttl,
        )),
    )
}

/// The TTL to cache a negative answer for: the SOA minimum from the authority
/// section when present, otherwise a short default, and never above the cap.
fn negative_ttl(message: &Message) -> u64 {
    message
        .authorities
        .iter()
        .find_map(|record| match &record.data {
            RData::SOA(soa) => Some(u64::from(soa.minimum)),
            _ => None,
        })
        .unwrap_or(DEFAULT_NEGATIVE_TTL)
        .min(MAX_NEGATIVE_TTL)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use crate::observer::{AnswerSource, QueryObserver, QueryRecord};
    use crate::router::{Resolved, Router};

    const CLIENT: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 10));

    /// A policy engine whose global default blocks `ads.example` for every
    /// client, used by the block tests in place of the old global blocker.
    fn own_block_engine() -> Arc<PolicyEngine> {
        use justdns_filter::{BlockCategory, BlockSource, DomainSet, Policy};
        let engine = PolicyEngine::new();
        engine.publish(
            Policy::new(
                std::sync::Arc::new(DomainSet::new()),
                DomainSet::new(),
                vec![BlockSource {
                    category: BlockCategory::Custom,
                    label: "Eigene Blockliste".into(),
                    key: "own".into(),
                    set: std::sync::Arc::new(DomainSet::from_rules("ads.example\n")),
                }],
            ),
            vec![],
        );
        Arc::new(engine)
    }

    #[derive(Default)]
    struct Recording {
        seen: Mutex<Vec<QueryRecord>>,
    }

    impl QueryObserver for Recording {
        fn observe(&self, record: QueryRecord) {
            self.seen.lock().unwrap().push(record);
        }
    }

    use hickory_proto::ProtoError;
    use hickory_proto::op::DnsResponse;
    use hickory_proto::op::Query;
    use hickory_proto::rr::rdata::{A, AAAA, SOA};
    use hickory_proto::rr::{Name, RData, Record};
    use justdns_filter::{IpBlocker, IpSet};

    use crate::upstream::UpstreamMode;

    enum Reply {
        A(Ipv4Addr),
        Aaaa(Ipv6Addr),
        /// A CNAME from the queried name to `target`, plus an A record for
        /// `target` — a CNAME chain, as a cloaked tracker returns one.
        Cname {
            target: &'static str,
            ip: Ipv4Addr,
        },
        Empty(ResponseCode),
        /// A CNAME to `target` with NXDOMAIN: the chain ends at a missing name.
        CnameNx {
            target: &'static str,
        },
        Fail,
    }

    struct Mock {
        reply: Reply,
        ttl: u32,
        /// The DNSSEC verdict this mock reports alongside its answer, standing in
        /// for the verdict the real upstream client derives from the AD flag (and
        /// a checking-disabled retry). `None` models validation being off.
        dnssec: Option<DnssecStatus>,
        calls: Arc<AtomicUsize>,
        resolver: Option<Arc<str>>,
        delay: Option<Duration>,
    }

    impl Mock {
        fn new(reply: Reply) -> Self {
            Self {
                reply,
                ttl: 120,
                dnssec: None,
                calls: Arc::new(AtomicUsize::new(0)),
                resolver: Some(Arc::from("mock-resolver")),
                delay: None,
            }
        }

        /// Answer only after `delay`, so concurrent queries overlap.
        fn with_delay(mut self, delay: Duration) -> Self {
            self.delay = Some(delay);
            self
        }

        /// Answer with records carrying `ttl` seconds instead of the default, so
        /// a test can make an answer expire (or go stale) on demand.
        fn with_ttl(mut self, ttl: u32) -> Self {
            self.ttl = ttl;
            self
        }

        /// Report `status` as the answer's DNSSEC verdict, as the validating
        /// upstream client would.
        fn with_dnssec(mut self, status: DnssecStatus) -> Self {
            self.dnssec = Some(status);
            self
        }
    }

    impl Resolve for Mock {
        async fn resolve(
            &self,
            name: Name,
            _record_type: RecordType,
        ) -> Result<Resolved, ProtoError> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            if let Some(delay) = self.delay {
                tokio::time::sleep(delay).await;
            }
            let mut message = Message::query();
            message.metadata.message_type = MessageType::Response;
            match &self.reply {
                Reply::A(ip) => {
                    message.metadata.response_code = ResponseCode::NoError;
                    message.add_answer(Record::from_rdata(name, self.ttl, RData::A(A(*ip))));
                }
                Reply::Aaaa(ip) => {
                    message.metadata.response_code = ResponseCode::NoError;
                    message.add_answer(Record::from_rdata(name, self.ttl, RData::AAAA(AAAA(*ip))));
                }
                Reply::Cname { target, ip } => {
                    message.metadata.response_code = ResponseCode::NoError;
                    let target_name = Name::from_ascii(target).unwrap();
                    message.add_answer(Record::from_rdata(
                        name,
                        self.ttl,
                        RData::CNAME(CNAME(target_name.clone())),
                    ));
                    message.add_answer(Record::from_rdata(target_name, self.ttl, RData::A(A(*ip))));
                }
                Reply::Empty(code) => {
                    message.metadata.response_code = *code;
                }
                Reply::CnameNx { target } => {
                    message.metadata.response_code = ResponseCode::NXDomain;
                    message.add_answer(Record::from_rdata(
                        name,
                        self.ttl,
                        RData::CNAME(CNAME(Name::from_ascii(target).unwrap())),
                    ));
                }
                Reply::Fail => return Err(ProtoError::from("mock failure")),
            }
            Ok(Resolved::new(
                DnsResponse::from_message(message)?,
                self.resolver.clone(),
                self.dnssec,
            ))
        }
    }

    fn pipeline(
        reply: Reply,
        options: PipelineOptions,
    ) -> (Pipeline<Router<Mock>>, Arc<AtomicUsize>) {
        let mock = Mock::new(reply);
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        (Pipeline::new(DnsCache::new(100), router, options), calls)
    }

    fn request(name: &str, record_type: RecordType) -> Message {
        let mut message = Message::query();
        message.metadata.id = 4242;
        message.metadata.recursion_desired = true;
        message.add_query(Query::query(Name::from_ascii(name).unwrap(), record_type));
        message
    }

    #[tokio::test]
    async fn miss_forwards_and_caches() {
        let (pipe, calls) = pipeline(
            Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            PipelineOptions::default(),
        );
        let req = request("example.com.", RecordType::A);

        let first = pipe.handle(&req, CLIENT).await;
        assert_eq!(first.id, 4242);
        assert_eq!(first.response_code, ResponseCode::NoError);
        assert_eq!(
            first.answers[0].data,
            RData::A(A(Ipv4Addr::new(93, 184, 216, 34)))
        );

        let second = pipe.handle(&req, CLIENT).await;
        assert_eq!(second.answers.len(), 1);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "second query should hit the cache"
        );
    }

    /// Build default options with a response-IP block set loaded from `rules`.
    fn options_with_ip_block(rules: &str) -> PipelineOptions {
        let ip_block = Arc::new(IpBlocker::new());
        ip_block.publish(std::sync::Arc::new(IpSet::from_rules(rules)));
        PipelineOptions {
            ip_block: Some(ip_block),
            ..PipelineOptions::default()
        }
    }

    #[tokio::test]
    async fn answer_resolving_to_a_blocked_ip_is_refused() {
        let blocked = Ipv4Addr::new(45, 83, 1, 7); // inside 45.83.0.0/16
        let (pipe, calls) = pipeline(Reply::A(blocked), options_with_ip_block("45.83.0.0/16\n"));
        let req = request("malware.example.", RecordType::A);

        // The upstream answered with a blocked IP, so the whole answer is refused
        // with the configured block response (NXDOMAIN by default) and no address
        // reaches the client.
        let first = pipe.handle(&req, CLIENT).await;
        assert_eq!(first.response_code, ResponseCode::NXDomain);
        assert!(first.answers.is_empty(), "no address is delivered");

        // A cache hit for the same name is blocked the same way, with no second
        // upstream lookup: the response path checks cached answers too.
        let second = pipe.handle(&req, CLIENT).await;
        assert_eq!(second.response_code, ResponseCode::NXDomain);
        assert!(second.answers.is_empty());
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "the second answer came from the cache"
        );
    }

    #[tokio::test]
    async fn an_allow_listed_answer_ip_overrides_the_block() {
        // The same IP is on both the block set and the allow set. The allow set
        // wins, so the answer is delivered: a CDN sharing space with a flagged
        // host still resolves.
        let shared = Ipv4Addr::new(45, 83, 1, 7); // inside 45.83.0.0/16
        let ip_block = Arc::new(IpBlocker::new());
        ip_block.publish(std::sync::Arc::new(IpSet::from_rules("45.83.0.0/16\n")));
        let ip_allow = Arc::new(IpBlocker::new());
        ip_allow.publish(std::sync::Arc::new(IpSet::from_rules("45.83.1.0/24\n")));
        let options = PipelineOptions {
            ip_block: Some(ip_block),
            ip_allow: Some(ip_allow),
            ..PipelineOptions::default()
        };
        let (pipe, _calls) = pipeline(Reply::A(shared), options);
        let req = request("cdn.example.", RecordType::A);

        let answer = pipe.handle(&req, CLIENT).await;
        assert_eq!(answer.response_code, ResponseCode::NoError);
        assert_eq!(answer.answers[0].data, RData::A(A(shared)));
    }

    #[tokio::test]
    async fn answer_resolving_to_an_unlisted_ip_passes_through() {
        let clean = Ipv4Addr::new(93, 184, 216, 34);
        let (pipe, _calls) = pipeline(
            Reply::A(clean),
            options_with_ip_block("45.83.0.0/16\n203.0.113.9\n"),
        );
        let req = request("example.com.", RecordType::A);

        let answer = pipe.handle(&req, CLIENT).await;
        assert_eq!(answer.response_code, ResponseCode::NoError);
        assert_eq!(answer.answers[0].data, RData::A(A(clean)));
    }

    #[tokio::test]
    async fn an_aaaa_answer_is_blocked_when_its_sibling_a_is_on_the_block_set() {
        // Response-IP only reads A records, so without this an AAAA answer for a
        // threat domain would stay reachable over IPv6 (Happy Eyeballs). The name's
        // A record is already cached (from its own lookup) and lands on the block
        // set, so the AAAA is refused too.
        let blocked_v4 = Ipv4Addr::new(45, 83, 1, 7); // inside 45.83.0.0/16
        let options = options_with_ip_block("45.83.0.0/16\n");
        options.ipv6_enabled.store(true, Ordering::Relaxed);
        let (pipe, _calls) = pipeline(
            Reply::Aaaa(Ipv6Addr::new(0x2606, 0x2800, 0, 0, 0, 0, 0, 1)),
            options,
        );
        let name = Name::from_ascii("malware.example.").unwrap();

        // Prime the sibling A record in the cache, as its own A lookup would have.
        pipe.cache
            .insert(
                CacheKey::new(&name, RecordType::A),
                CachedEntry::positive(
                    vec![Record::from_rdata(
                        name.clone(),
                        120,
                        RData::A(A(blocked_v4)),
                    )],
                    Duration::from_secs(120),
                ),
            )
            .await;

        let aaaa = pipe
            .handle(&request("malware.example.", RecordType::AAAA), CLIENT)
            .await;
        assert_eq!(aaaa.response_code, ResponseCode::NXDomain);
        assert!(
            aaaa.answers.is_empty(),
            "the AAAA is refused because the sibling A is blocked"
        );

        // A name whose sibling A is not blocked still resolves over IPv6.
        let clean = Name::from_ascii("ok.example.").unwrap();
        pipe.cache
            .insert(
                CacheKey::new(&clean, RecordType::A),
                CachedEntry::positive(
                    vec![Record::from_rdata(
                        clean,
                        120,
                        RData::A(A(Ipv4Addr::new(93, 184, 216, 34))),
                    )],
                    Duration::from_secs(120),
                ),
            )
            .await;
        let ok = pipe
            .handle(&request("ok.example.", RecordType::AAAA), CLIENT)
            .await;
        assert_eq!(ok.response_code, ResponseCode::NoError);
        assert_eq!(ok.answers.len(), 1, "unblocked AAAA passes through");
    }

    #[tokio::test]
    async fn stale_hit_is_served_and_refreshed_in_background() {
        // A one-second answer is inside its prefetch lead at once, so the second
        // query is served from cache and kicks off exactly one background
        // refresh instead of making the client wait on upstream.
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34))).with_ttl(1);
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default());
        let req = request("example.com.", RecordType::A);

        // First query misses and forwards (call 1).
        pipe.handle(&req, CLIENT).await;
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        // Second query is answered straight from the cache, and a refresh is
        // spawned behind it.
        let stale = pipe.handle(&req, CLIENT).await;
        assert_eq!(stale.answers.len(), 1, "cached answer is served");

        // The background refresh reaches upstream once more (call 2).
        for _ in 0..200 {
            if calls.load(Ordering::Relaxed) >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            calls.load(Ordering::Relaxed),
            2,
            "a stale hit refreshes exactly once in the background"
        );
    }

    #[tokio::test]
    async fn punycode_block_rule_matches_the_ascii_name() {
        use justdns_filter::{BlockCategory, BlockSource, DomainSet, Policy};
        let engine = PolicyEngine::new();
        engine.publish(
            Policy::new(
                Arc::new(DomainSet::new()),
                DomainSet::new(),
                vec![BlockSource {
                    category: BlockCategory::Custom,
                    label: "idn".into(),
                    key: "".into(),
                    set: Arc::new(DomainSet::from_rules("xn--mnchen-3ya.example\n")),
                }],
            ),
            vec![],
        );
        let observer = Arc::new(Recording::default());
        let (pipe, calls) = pipeline(
            Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            PipelineOptions::default(),
        );
        let pipe = pipe
            .with_policy_engine(Arc::new(engine))
            .with_observer(observer.clone());

        let blocked = pipe
            .handle(
                &request("WWW.xn--MNCHEN-3ya.example.", RecordType::A),
                CLIENT,
            )
            .await;
        assert_eq!(blocked.response_code, ResponseCode::NXDomain);
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        let seen = observer.seen.lock().unwrap();
        assert_eq!(seen[0].name, "www.xn--mnchen-3ya.example.");
        assert_eq!(seen[0].source, AnswerSource::Blocked);
    }

    #[tokio::test]
    async fn punycode_lookalike_is_caught_through_the_pipeline() {
        use justdns_filter::{PhishingConfig, PhishingKind};
        let detector = Arc::new(PhishingDetector::new());
        detector.configure(PhishingConfig {
            enabled: true,
            homoglyph_mode: PhishingMode::Block,
            ..PhishingConfig::default()
        });
        let observer = Arc::new(Recording::default());
        let (pipe, calls) = pipeline(
            Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            PipelineOptions::default(),
        );
        let pipe = pipe
            .with_phishing_detector(detector)
            .with_observer(observer.clone());

        let response = pipe
            .handle(&request("xn--pypal-4ve.com.", RecordType::A), CLIENT)
            .await;
        assert_eq!(response.response_code, ResponseCode::NXDomain);
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        let seen = observer.seen.lock().unwrap();
        let hit = seen[0].phishing.as_ref().expect("phishing hit");
        assert!(
            matches!(hit.kind, PhishingKind::Punycode { .. }),
            "{:?}",
            hit.kind
        );
    }

    #[tokio::test]
    async fn concurrent_misses_share_one_upstream_query() {
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)))
            .with_delay(Duration::from_millis(50));
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let pipe = Arc::new(Pipeline::new(
            DnsCache::new(100),
            router,
            PipelineOptions::default(),
        ));
        let req = request("example.com.", RecordType::A);

        let mut tasks = Vec::new();
        for _ in 0..8 {
            let pipe = pipe.clone();
            let req = req.clone();
            tasks.push(tokio::spawn(async move { pipe.handle(&req, CLIENT).await }));
        }
        for task in tasks {
            let response = task.await.unwrap();
            assert_eq!(response.answers.len(), 1);
        }
        assert_eq!(calls.load(Ordering::Relaxed), 1, "one upstream query");
    }

    #[tokio::test]
    async fn zero_ttl_answer_is_not_cached() {
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34))).with_ttl(0);
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default());
        let req = request("example.com.", RecordType::A);

        pipe.handle(&req, CLIENT).await;
        let second = pipe.handle(&req, CLIENT).await;
        assert_eq!(second.answers[0].ttl, 0);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            2,
            "TTL 0 always goes upstream"
        );
    }

    #[tokio::test]
    async fn cached_cname_to_nxdomain_keeps_the_rcode() {
        let (pipe, calls) = pipeline(
            Reply::CnameNx {
                target: "gone.example.",
            },
            PipelineOptions::default(),
        );
        let req = request("alias.example.", RecordType::A);

        let first = pipe.handle(&req, CLIENT).await;
        assert_eq!(first.response_code, ResponseCode::NXDomain);
        let cached = pipe.handle(&req, CLIENT).await;
        assert_eq!(calls.load(Ordering::Relaxed), 1, "served from cache");
        assert_eq!(cached.response_code, ResponseCode::NXDomain);
        assert_eq!(cached.answers.len(), 1);
    }

    #[tokio::test]
    async fn edns_request_gets_an_opt_back() {
        let (pipe, _calls) = pipeline(
            Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            PipelineOptions::default(),
        );
        let mut req = request("example.com.", RecordType::A);
        let mut edns = Edns::new();
        edns.set_max_payload(4096).set_dnssec_ok(true);
        req.set_edns(edns);

        let response = pipe.handle(&req, CLIENT).await;
        let opt = response.edns.as_ref().expect("OPT in the reply");
        assert!(opt.flags().dnssec_ok, "DO echoed");
        assert_eq!(opt.max_payload(), EDNS_PAYLOAD);

        let plain = pipe
            .handle(&request("example.com.", RecordType::A), CLIENT)
            .await;
        assert!(plain.edns.is_none());
    }

    #[tokio::test]
    async fn non_query_opcode_is_notimp() {
        let (pipe, calls) = pipeline(
            Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            PipelineOptions::default(),
        );
        let mut req = request("example.com.", RecordType::A);
        req.metadata.op_code = OpCode::Update;
        let response = pipe.handle(&req, CLIENT).await;
        assert_eq!(response.response_code, ResponseCode::NotImp);
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn upstream_failure_is_servfail() {
        let (pipe, _calls) = pipeline(Reply::Fail, PipelineOptions::default());
        let response = pipe
            .handle(&request("example.com.", RecordType::A), CLIENT)
            .await;
        assert_eq!(response.response_code, ResponseCode::ServFail);
    }

    #[tokio::test]
    async fn bogus_answer_is_servfail_and_not_cached() {
        // The upstream client reports a signature failure as a Bogus verdict
        // (with a SERVFAIL response). The pipeline must refuse it with SERVFAIL,
        // drop the answers, and never cache it — so a second query forwards again
        // rather than serving a cached forgery.
        let mock =
            Mock::new(Reply::A(Ipv4Addr::new(203, 0, 113, 9))).with_dnssec(DnssecStatus::Bogus);
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default());
        let req = request("sigfail.example.", RecordType::A);

        let first = pipe.handle(&req, CLIENT).await;
        assert_eq!(first.response_code, ResponseCode::ServFail);
        assert!(first.answers.is_empty(), "a bogus answer is withheld");

        let second = pipe.handle(&req, CLIENT).await;
        assert_eq!(second.response_code, ResponseCode::ServFail);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            2,
            "a bogus answer must not be cached"
        );
    }

    #[tokio::test]
    async fn secure_and_insecure_answers_pass_through() {
        // Secure and Insecure both resolve normally — only Bogus is refused.
        for status in [
            DnssecStatus::Secure,
            DnssecStatus::Insecure,
            DnssecStatus::Indeterminate,
        ] {
            let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34))).with_dnssec(status);
            let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
            let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default());
            let response = pipe
                .handle(&request("example.com.", RecordType::A), CLIENT)
                .await;
            assert_eq!(response.response_code, ResponseCode::NoError, "{status:?}");
            assert_eq!(response.answers.len(), 1, "{status:?}");
        }
    }

    #[tokio::test]
    async fn validated_queries_record_their_verdict() {
        // The verdict the upstream client reported is carried out to the
        // observer — Secure/Insecure for a good answer, Bogus even though the
        // answer itself is refused (so the DNSSEC log still shows the failure).
        for status in [
            DnssecStatus::Secure,
            DnssecStatus::Insecure,
            DnssecStatus::Bogus,
        ] {
            let observer = Arc::new(Recording::default());
            let router = Arc::new(Router::new(
                UpstreamMode::Racing,
                vec![Mock::new(Reply::A(Ipv4Addr::new(1, 1, 1, 1))).with_dnssec(status)],
            ));
            let options = PipelineOptions::default();
            options.dnssec_validate.store(true, Ordering::Relaxed);
            let pipe =
                Pipeline::new(DnsCache::new(100), router, options).with_observer(observer.clone());

            pipe.handle(&request("example.com.", RecordType::A), CLIENT)
                .await;

            let seen = observer.seen.lock().unwrap();
            assert_eq!(seen[0].dnssec, Some(status), "{status:?}");
        }
    }

    #[tokio::test]
    async fn no_verdict_recorded_when_validation_off() {
        // Validation off: no DNSSEC verdict is recorded, so the log is not
        // flooded with Indeterminate.
        let observer = Arc::new(Recording::default());
        let router = Arc::new(Router::new(
            UpstreamMode::Racing,
            vec![Mock::new(Reply::A(Ipv4Addr::new(1, 1, 1, 1)))],
        ));
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default())
            .with_observer(observer.clone());

        pipe.handle(&request("example.com.", RecordType::A), CLIENT)
            .await;

        assert_eq!(observer.seen.lock().unwrap()[0].dnssec, None);
    }

    #[tokio::test]
    async fn phishing_warn_resolves_and_is_recorded() {
        use justdns_filter::{PhishingConfig, PhishingKind};

        let detector = Arc::new(PhishingDetector::new());
        detector.configure(PhishingConfig {
            enabled: true,
            homoglyph_mode: PhishingMode::Warn,
            ..PhishingConfig::default()
        });
        let observer = Arc::new(Recording::default());
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)));
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default())
            .with_observer(observer.clone())
            .with_phishing_detector(detector);

        // paypa1.com imitates paypal.com (the digit 1 standing in for the letter l).
        let response = pipe
            .handle(&request("paypa1.com.", RecordType::A), CLIENT)
            .await;

        // Warn leaves the answer untouched: the name still resolves upstream.
        assert_eq!(response.response_code, ResponseCode::NoError);
        assert_eq!(response.answers.len(), 1);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "a warn hit still forwards upstream"
        );

        let seen = observer.seen.lock().unwrap();
        let hit = seen[0].phishing.as_ref().expect("a warn hit is recorded");
        assert_eq!(hit.mode, PhishingMode::Warn);
        assert!(
            matches!(&hit.kind, PhishingKind::Lookalike { brand } if brand == "PayPal"),
            "{:?}",
            hit.kind
        );
    }

    #[tokio::test]
    async fn phishing_block_refuses_before_lookup() {
        use justdns_filter::{DomainSet, PhishingConfig, PhishingKind};

        let detector = Arc::new(PhishingDetector::new());
        detector.configure(PhishingConfig {
            enabled: true,
            nrd_enabled: true,
            nrd_mode: PhishingMode::Block,
            nrd: std::sync::Arc::new(DomainSet::from_rules("brand-new.example\n")),
            ..PhishingConfig::default()
        });
        let observer = Arc::new(Recording::default());
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)));
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default())
            .with_observer(observer.clone())
            .with_phishing_detector(detector);

        let response = pipe
            .handle(&request("brand-new.example.", RecordType::A), CLIENT)
            .await;

        // Block mode refuses with NXDOMAIN (the default block answer) before any
        // lookup, so the upstream is never consulted.
        assert_eq!(response.response_code, ResponseCode::NXDomain);
        assert!(response.answers.is_empty());
        assert_eq!(
            calls.load(Ordering::Relaxed),
            0,
            "a blocked name never reaches upstream"
        );

        let seen = observer.seen.lock().unwrap();
        assert_eq!(seen[0].source, AnswerSource::Blocked);
        let hit = seen[0].phishing.as_ref().expect("a block hit is recorded");
        assert_eq!(hit.mode, PhishingMode::Block);
        assert!(matches!(hit.kind, PhishingKind::Nrd), "{:?}", hit.kind);
    }

    #[tokio::test]
    async fn rewrite_is_exempt_from_a_block_mode_phishing_hit() {
        use justdns_filter::{DomainSet, PhishingConfig};
        use justdns_rewrite::{Rewrite, Rewriter};

        // The rewritten name is also on a block-mode NRD set: the user's own
        // rewrite must win, and the query must carry no phishing marker.
        let detector = Arc::new(PhishingDetector::new());
        detector.configure(PhishingConfig {
            enabled: true,
            nrd_enabled: true,
            nrd_mode: PhishingMode::Block,
            nrd: std::sync::Arc::new(DomainSet::from_rules("nas.home\n")),
            ..PhishingConfig::default()
        });
        let rewriter = Arc::new(Rewriter::new());
        rewriter.set(&[Rewrite {
            name: "nas.home".to_owned(),
            ips: vec![IpAddr::V4(Ipv4Addr::new(192, 168, 20, 5))],
            aliases: Vec::new(),
            enabled: true,
            cert: Default::default(),
        }]);
        let observer = Arc::new(Recording::default());
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)));
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default())
            .with_observer(observer.clone())
            .with_phishing_detector(detector)
            .with_rewriter(rewriter);

        let response = pipe
            .handle(&request("nas.home.", RecordType::A), CLIENT)
            .await;

        // Answered from the rewrite, never blocked and never forwarded.
        assert_eq!(response.response_code, ResponseCode::NoError);
        assert_eq!(
            response.answers[0].data,
            RData::A(A(Ipv4Addr::new(192, 168, 20, 5)))
        );
        assert_eq!(calls.load(Ordering::Relaxed), 0, "rewrite must not forward");

        let seen = observer.seen.lock().unwrap();
        assert_eq!(seen[0].source, AnswerSource::Rewrite);
        assert!(
            seen[0].phishing.is_none(),
            "a rewritten name carries no phishing marker, got {:?}",
            seen[0].phishing
        );
    }

    #[tokio::test]
    async fn negative_answer_is_cached() {
        let (pipe, calls) = pipeline(
            Reply::Empty(ResponseCode::NXDomain),
            PipelineOptions::default(),
        );
        let req = request("nope.example.", RecordType::A);

        let first = pipe.handle(&req, CLIENT).await;
        assert_eq!(first.response_code, ResponseCode::NXDomain);

        pipe.handle(&req, CLIENT).await;
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "negative answer should be cached"
        );
    }

    #[tokio::test]
    async fn aaaa_is_nodata_when_ipv6_disabled() {
        let (pipe, calls) = pipeline(
            Reply::Aaaa(Ipv6Addr::LOCALHOST),
            PipelineOptions::with_ipv6(false),
        );
        let response = pipe
            .handle(&request("example.com.", RecordType::AAAA), CLIENT)
            .await;

        assert_eq!(response.response_code, ResponseCode::NoError);
        assert!(response.answers.is_empty());
        assert_eq!(
            calls.load(Ordering::Relaxed),
            0,
            "AAAA must not reach the upstream"
        );
    }

    #[tokio::test]
    async fn aaaa_is_forwarded_when_ipv6_enabled() {
        let (pipe, calls) = pipeline(
            Reply::Aaaa(Ipv6Addr::new(0x2606, 0x2800, 0, 0, 0, 0, 0, 1)),
            PipelineOptions::with_ipv6(true),
        );
        let response = pipe
            .handle(&request("example.com.", RecordType::AAAA), CLIENT)
            .await;

        assert_eq!(response.answers.len(), 1);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn blocked_name_is_nxdomain_without_lookup() {
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)));
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default())
            .with_policy_engine(own_block_engine());

        // A blocked name (and a sub-domain of it) is refused without a lookup.
        let blocked = pipe
            .handle(&request("sub.ads.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(blocked.response_code, ResponseCode::NXDomain);
        assert!(blocked.answers.is_empty());
        assert_eq!(
            calls.load(Ordering::Relaxed),
            0,
            "blocked name must not reach upstream"
        );

        // An allowed name still resolves normally.
        let allowed = pipe
            .handle(&request("example.com.", RecordType::A), CLIENT)
            .await;
        assert_eq!(allowed.response_code, ResponseCode::NoError);
        assert_eq!(allowed.answers.len(), 1);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn pause_lets_a_blocked_name_resolve_until_the_deadline() {
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)));
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let options = PipelineOptions::default();
        // Keep a handle to the shared deadline so the test can arm and clear it.
        let pause_until = options.pause_until.clone();
        let pipe = Pipeline::new(DnsCache::new(100), router, options)
            .with_policy_engine(own_block_engine());

        // Not paused: the blocked name is refused before any lookup.
        let blocked = pipe
            .handle(&request("ads.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(blocked.response_code, ResponseCode::NXDomain);
        assert_eq!(calls.load(Ordering::Relaxed), 0);

        // Paused (deadline well in the future): the same name now resolves
        // upstream instead of being blocked.
        let future = now_ms() + 60_000;
        pause_until.store(future, Ordering::Relaxed);
        let resolved = pipe
            .handle(&request("ads.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(resolved.response_code, ResponseCode::NoError);
        assert_eq!(
            resolved.answers.len(),
            1,
            "a paused block resolves normally"
        );
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "the paused query reaches upstream"
        );

        // A deadline already in the past is treated as not paused: the name is
        // blocked again, exactly as if the pause had been cleared.
        pause_until.store(now_ms().saturating_sub(1), Ordering::Relaxed);
        let blocked_again = pipe
            .handle(&request("other-ad.ads.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(blocked_again.response_code, ResponseCode::NXDomain);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "an expired pause blocks again, no new upstream call"
        );
    }

    #[tokio::test]
    async fn block_ttl_is_live_and_empty_blocks_carry_a_soa() {
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)));
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let ttl = Arc::new(AtomicU32::new(DEFAULT_BLOCK_TTL));
        let null_ip = Arc::new(AtomicBool::new(true));
        let options = PipelineOptions {
            block_null_ip: null_ip.clone(),
            block_ttl: ttl.clone(),
            ..PipelineOptions::default()
        };
        let pipe = Pipeline::new(DnsCache::new(100), router, options)
            .with_policy_engine(own_block_engine());
        let soa_minimum = |m: &Message| {
            m.authorities.iter().find_map(|r| match &r.data {
                RData::SOA(soa) => Some((r.ttl, soa.minimum)),
                _ => None,
            })
        };

        let a = pipe
            .handle(&request("ads.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(a.answers[0].ttl, 10, "Vorgabe 10 s");
        assert!(a.authorities.is_empty(), "Antwort mit Adresse ohne SOA");

        ttl.store(60, Ordering::Relaxed);
        let a = pipe
            .handle(&request("ads.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(a.answers[0].ttl, 60, "live");

        // NODATA (TXT) und NXDOMAIN: SOA mit Minimum = TTL.
        let txt = pipe
            .handle(&request("ads.example.", RecordType::TXT), CLIENT)
            .await;
        assert!(txt.answers.is_empty());
        assert_eq!(soa_minimum(&txt), Some((60, 60)));
        null_ip.store(false, Ordering::Relaxed);
        let nx = pipe
            .handle(&request("ads.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(nx.response_code, ResponseCode::NXDomain);
        assert_eq!(soa_minimum(&nx), Some((60, 60)));

        // Obergrenze.
        ttl.store(999_999, Ordering::Relaxed);
        let nx = pipe
            .handle(&request("ads.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(soa_minimum(&nx), Some((MAX_BLOCK_TTL, MAX_BLOCK_TTL)));
    }

    #[tokio::test]
    async fn blocked_name_is_null_ip_when_configured() {
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)));
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let options = PipelineOptions {
            block_null_ip: Arc::new(AtomicBool::new(true)),
            ..PipelineOptions::default()
        };
        let pipe = Pipeline::new(DnsCache::new(100), router, options)
            .with_policy_engine(own_block_engine());

        // A blocked A query is answered with 0.0.0.0, not NXDOMAIN, and never
        // reaches upstream.
        let blocked = pipe
            .handle(&request("sub.ads.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(blocked.response_code, ResponseCode::NoError);
        assert_eq!(blocked.answers.len(), 1);
        assert_eq!(
            answer_addresses(&blocked),
            vec![IpAddr::V4(Ipv4Addr::UNSPECIFIED)],
            "A block answers 0.0.0.0"
        );

        // A blocked AAAA query is answered with :: — even with IPv6 off, since a
        // block is an explicit null answer, not a real address.
        let blocked_v6 = pipe
            .handle(&request("ads.example.", RecordType::AAAA), CLIENT)
            .await;
        assert_eq!(blocked_v6.response_code, ResponseCode::NoError);
        assert_eq!(
            answer_addresses(&blocked_v6),
            vec![IpAddr::V6(Ipv6Addr::UNSPECIFIED)],
            "AAAA block answers ::"
        );

        assert_eq!(
            calls.load(Ordering::Relaxed),
            0,
            "a blocked name never reaches upstream"
        );
    }

    #[tokio::test]
    async fn blocked_name_points_at_block_page_when_set() {
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)));
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let options = PipelineOptions::default();
        // The block page takes precedence over the null-IP/NXDOMAIN response.
        options.block_page.store(Some(Arc::new(BlockPageTarget {
            v4: Some(Ipv4Addr::new(192, 168, 20, 2)),
            v6: None,
        })));
        // Keep a handle to the shared switch so the test can flip the target after
        // the pipeline has taken ownership of `options`.
        let block_page = options.block_page.clone();
        let pipe = Pipeline::new(DnsCache::new(100), router, options)
            .with_policy_engine(own_block_engine());

        // A blocked A query is answered with the block-page IP, not 0.0.0.0.
        let blocked = pipe
            .handle(&request("ads.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(blocked.response_code, ResponseCode::NoError);
        assert_eq!(
            answer_addresses(&blocked),
            vec![IpAddr::V4(Ipv4Addr::new(192, 168, 20, 2))],
            "A block points at the block-page server"
        );

        // AAAA with no configured v6 is NODATA (NOERROR, no answer), not ::, so a
        // dual-stack browser falls back to the IPv4 block page instead of trying
        // the all-zeros address and rejecting it as ERR_ADDRESS_INVALID.
        let blocked_v6 = pipe
            .handle(&request("ads.example.", RecordType::AAAA), CLIENT)
            .await;
        assert_eq!(blocked_v6.response_code, ResponseCode::NoError);
        assert!(
            answer_addresses(&blocked_v6).is_empty(),
            "AAAA with no block-page v6 is NODATA, never ::"
        );

        // With a configured IPv6, AAAA points at it so IPv6-only clients reach the
        // block page too.
        block_page.store(Some(Arc::new(BlockPageTarget {
            v4: Some(Ipv4Addr::new(192, 168, 20, 2)),
            v6: Some(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 2)),
        })));
        let blocked_v6_set = pipe
            .handle(&request("ads.example.", RecordType::AAAA), CLIENT)
            .await;
        assert_eq!(
            answer_addresses(&blocked_v6_set),
            vec![IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 2))],
            "AAAA with a configured block-page v6 answers it"
        );

        assert_eq!(
            calls.load(Ordering::Relaxed),
            0,
            "block never reaches upstream"
        );
    }

    #[tokio::test]
    async fn blocked_a_with_no_block_page_ipv4_is_nodata_not_zeros() {
        // The block page is on cluster-wide but this node has no block-page IPv4 of
        // its own (unset, or mis-typed to a non-IP which parses to None). A blocked
        // A query must then be NODATA, never 0.0.0.0 — a browser rejects the
        // all-zeros address with ERR_ADDRESS_INVALID instead of a clean "can't
        // reach".
        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)));
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let options = PipelineOptions::default();
        options
            .block_page
            .store(Some(Arc::new(BlockPageTarget { v4: None, v6: None })));
        let pipe = Pipeline::new(DnsCache::new(100), router, options)
            .with_policy_engine(own_block_engine());
        let blocked = pipe
            .handle(&request("ads.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(blocked.response_code, ResponseCode::NoError);
        assert!(
            answer_addresses(&blocked).is_empty(),
            "A block with no block-page IPv4 is NODATA, never 0.0.0.0"
        );
    }

    #[tokio::test]
    async fn uncloaks_a_cname_cloaked_tracker() {
        // shop.example is on no list, but it is a CNAME to tracker.ads.example,
        // which the policy blocks. With uncloaking on, the whole query is blocked.
        let options = PipelineOptions {
            uncloak_cname: Arc::new(AtomicBool::new(true)),
            ..PipelineOptions::default()
        };
        let (pipe, _calls) = pipeline(
            Reply::Cname {
                target: "tracker.ads.example.",
                ip: Ipv4Addr::new(93, 184, 216, 34),
            },
            options,
        );
        let pipe = pipe.with_policy_engine(own_block_engine());

        let blocked = pipe
            .handle(&request("shop.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(blocked.response_code, ResponseCode::NXDomain);
        assert!(
            blocked.answers.is_empty(),
            "the cloaked answer and its leaked records are withheld"
        );
    }

    #[tokio::test]
    async fn name_and_cname_blocks_record_the_list_key() {
        let options = PipelineOptions {
            uncloak_cname: Arc::new(AtomicBool::new(true)),
            ..PipelineOptions::default()
        };
        let (pipe, _calls) = pipeline(
            Reply::Cname {
                target: "tracker.ads.example.",
                ip: Ipv4Addr::new(93, 184, 216, 34),
            },
            options,
        );
        let observer = Arc::new(Recording::default());
        let pipe = pipe
            .with_policy_engine(own_block_engine())
            .with_observer(observer.clone());

        pipe.handle(&request("ads.example.", RecordType::A), CLIENT)
            .await;
        pipe.handle(&request("shop.example.", RecordType::A), CLIENT)
            .await;
        let seen = observer.seen.lock().unwrap();
        assert_eq!(seen[0].block_stage, Some(BlockStage::NameBlock));
        assert_eq!(seen[0].block_list.as_deref(), Some("own"));
        assert_eq!(seen[1].block_stage, Some(BlockStage::CnameUncloak));
        assert_eq!(seen[1].block_list.as_deref(), Some("own"));
    }

    #[tokio::test]
    async fn uncloak_off_lets_the_cloaked_answer_through() {
        // Same cloaked answer, but uncloaking off (the default): it is served.
        let (pipe, _calls) = pipeline(
            Reply::Cname {
                target: "tracker.ads.example.",
                ip: Ipv4Addr::new(93, 184, 216, 34),
            },
            PipelineOptions::default(),
        );
        let pipe = pipe.with_policy_engine(own_block_engine());

        let answered = pipe
            .handle(&request("shop.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(answered.response_code, ResponseCode::NoError);
        assert!(
            !answered.answers.is_empty(),
            "with uncloaking off the cloaked answer passes through"
        );
    }

    #[tokio::test]
    async fn uncloak_on_without_lists_lets_the_cloaked_answer_through() {
        // Uncloaking an, aber keine Liste hinterlegt: die Antwort geht durch.
        let (pipe, _calls) = pipeline(
            Reply::Cname {
                target: "tracker.ads.example.",
                ip: Ipv4Addr::new(93, 184, 216, 34),
            },
            PipelineOptions {
                uncloak_cname: Arc::new(AtomicBool::new(true)),
                ..Default::default()
            },
        );
        let pipe = pipe.with_policy_engine(Arc::new(PolicyEngine::new()));

        let answered = pipe
            .handle(&request("shop.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(answered.response_code, ResponseCode::NoError);
        assert!(
            !answered.answers.is_empty(),
            "ohne Liste blockt Uncloaking nicht"
        );
    }

    #[tokio::test]
    async fn uncloak_blocks_a_cached_cloaked_answer() {
        // The real answer is cached on the first (forwarded) query, but the
        // uncloak check runs on every serve, so the cache hit is blocked too.
        let options = PipelineOptions {
            uncloak_cname: Arc::new(AtomicBool::new(true)),
            ..PipelineOptions::default()
        };
        let (pipe, calls) = pipeline(
            Reply::Cname {
                target: "tracker.ads.example.",
                ip: Ipv4Addr::new(93, 184, 216, 34),
            },
            options,
        );
        let pipe = pipe.with_policy_engine(own_block_engine());
        let req = request("shop.example.", RecordType::A);

        let first = pipe.handle(&req, CLIENT).await;
        assert_eq!(first.response_code, ResponseCode::NXDomain);

        let second = pipe.handle(&req, CLIENT).await;
        assert_eq!(second.response_code, ResponseCode::NXDomain);
        assert!(second.answers.is_empty());
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "the second serve is from cache, not a second upstream call"
        );
    }

    #[tokio::test]
    async fn managed_srv_answers_with_port_and_target_address() {
        use hickory_proto::rr::rdata::SRV;
        use justdns_rewrite::{Rewriter, SrvRecord};

        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)));
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let rewriter = Arc::new(Rewriter::new());
        let ip = Ipv4Addr::new(192, 168, 20, 30);
        rewriter.set_managed("port", [("mc.justdns".to_owned(), vec![IpAddr::V4(ip)])]);
        rewriter.set_managed_srv(
            "port",
            [(
                "_minecraft._tcp.mc.justdns".to_owned(),
                SrvRecord {
                    priority: 0,
                    weight: 5,
                    port: 25566,
                    target: "mc.justdns".to_owned(),
                },
            )],
        );
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default())
            .with_rewriter(rewriter);

        let srv = pipe
            .handle(
                &request("_minecraft._tcp.mc.justdns.", RecordType::SRV),
                CLIENT,
            )
            .await;
        assert_eq!(srv.response_code, ResponseCode::NoError);
        assert_eq!(
            srv.answers[0].data,
            RData::SRV(SRV::new(
                0,
                5,
                25566,
                Name::from_ascii("mc.justdns.").unwrap()
            ))
        );
        assert_eq!(srv.additionals[0].data, RData::A(A(ip)));

        // Other types on the SRV name: NODATA, never forwarded.
        let a = pipe
            .handle(
                &request("_minecraft._tcp.mc.justdns.", RecordType::A),
                CLIENT,
            )
            .await;
        assert_eq!(a.response_code, ResponseCode::NoError);
        assert!(a.answers.is_empty());
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn rewrite_answers_locally_without_upstream() {
        use justdns_rewrite::{Rewrite, Rewriter};

        let mock = Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)));
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let rewriter = Arc::new(Rewriter::new());
        rewriter.set(&[Rewrite {
            name: "nas.home".to_owned(),
            ips: vec![IpAddr::V4(Ipv4Addr::new(192, 168, 20, 5))],
            aliases: Vec::new(),
            enabled: true,
            cert: Default::default(),
        }]);
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default())
            .with_rewriter(rewriter);

        // The A query is answered from the rewrite, never forwarded.
        let answered = pipe
            .handle(&request("nas.home.", RecordType::A), CLIENT)
            .await;
        assert_eq!(answered.response_code, ResponseCode::NoError);
        assert_eq!(
            answered.answers[0].data,
            RData::A(A(Ipv4Addr::new(192, 168, 20, 5)))
        );
        assert_eq!(calls.load(Ordering::Relaxed), 0, "rewrite must not forward");

        // AAAA for the same name is NODATA (no IPv6 address, IPv6 off), and still
        // never forwarded.
        let aaaa = pipe
            .handle(&request("nas.home.", RecordType::AAAA), CLIENT)
            .await;
        assert_eq!(aaaa.response_code, ResponseCode::NoError);
        assert!(aaaa.answers.is_empty());
        assert_eq!(calls.load(Ordering::Relaxed), 0);

        // A name without a rewrite still forwards.
        let other = pipe
            .handle(&request("example.com.", RecordType::A), CLIENT)
            .await;
        assert_eq!(other.answers.len(), 1);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn safe_search_rewrites_to_the_filtered_endpoint() {
        let mock = Mock::new(Reply::A(Ipv4Addr::new(216, 239, 38, 120)));
        let calls = mock.calls.clone();
        let router = Arc::new(Router::new(UpstreamMode::Racing, vec![mock]));
        let options = PipelineOptions {
            safe_search: Arc::new(AtomicBool::new(true)),
            ..PipelineOptions::default()
        };
        let pipe = Pipeline::new(DnsCache::new(100), router, options);

        let response = pipe
            .handle(&request("www.google.com.", RecordType::A), CLIENT)
            .await;
        assert_eq!(response.response_code, ResponseCode::NoError);

        // The answer carries a CNAME to the safe-search host plus its address.
        let cname = response.answers.iter().find_map(|r| match &r.data {
            RData::CNAME(c) => Some(c.0.to_ascii()),
            _ => None,
        });
        assert_eq!(
            cname.as_deref(),
            Some("forcesafesearch.google.com."),
            "CNAME to the safe-search host"
        );
        assert!(
            response
                .answers
                .iter()
                .any(|r| matches!(&r.data, RData::A(_))),
            "address record included"
        );
        assert_eq!(calls.load(Ordering::Relaxed), 1, "target was resolved once");
    }

    #[tokio::test]
    async fn safe_search_off_leaves_search_engines_alone() {
        let (pipe, calls) = pipeline(
            Reply::A(Ipv4Addr::new(142, 250, 0, 0)),
            PipelineOptions::default(),
        );
        let response = pipe
            .handle(&request("google.com.", RecordType::A), CLIENT)
            .await;
        // Plain A answer, no CNAME rewrite.
        assert!(
            response
                .answers
                .iter()
                .all(|r| !matches!(&r.data, RData::CNAME(_))),
            "no safe-search CNAME when the flag is off"
        );
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn missing_question_is_formerr() {
        let (pipe, _calls) = pipeline(Reply::Fail, PipelineOptions::default());
        let mut req = Message::query();
        req.metadata.id = 7;
        let response = pipe.handle(&req, CLIENT).await;
        assert_eq!(response.response_code, ResponseCode::FormErr);
    }

    #[tokio::test]
    async fn observer_sees_the_handled_query() {
        let observer = Arc::new(Recording::default());
        let router = Arc::new(Router::new(
            UpstreamMode::Racing,
            vec![Mock::new(Reply::A(Ipv4Addr::new(93, 184, 216, 34)))],
        ));
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default())
            .with_observer(observer.clone());

        pipe.handle(&request("example.com.", RecordType::A), CLIENT)
            .await;

        let seen = observer.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].client, CLIENT);
        assert_eq!(seen[0].name, "example.com.");
        assert_eq!(seen[0].source, AnswerSource::Upstream);
        assert_eq!(seen[0].answers, 1);
        assert_eq!(
            seen[0].addresses,
            vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))],
            "records what the query resolved to"
        );
        assert_eq!(
            seen[0].resolver.as_deref(),
            Some("mock-resolver"),
            "an upstream answer records the resolver that gave it"
        );
    }

    #[tokio::test]
    async fn observer_reports_rewrite_source_and_addresses() {
        use justdns_rewrite::Rewrite;

        let observer = Arc::new(Recording::default());
        // The rewrite short-circuits before upstream, so this mock is never hit.
        let router = Arc::new(Router::new(
            UpstreamMode::Racing,
            vec![Mock::new(Reply::Fail)],
        ));
        let rewriter = Arc::new(Rewriter::new());
        rewriter.set(&[Rewrite {
            name: "nas.home".to_owned(),
            ips: vec![IpAddr::V4(Ipv4Addr::new(192, 168, 20, 5))],
            aliases: Vec::new(),
            enabled: true,
            cert: Default::default(),
        }]);
        let pipe = Pipeline::new(DnsCache::new(100), router, PipelineOptions::default())
            .with_observer(observer.clone())
            .with_rewriter(rewriter);

        pipe.handle(&request("nas.home.", RecordType::A), CLIENT)
            .await;

        let seen = observer.seen.lock().unwrap();
        assert_eq!(seen[0].source, AnswerSource::Rewrite);
        assert_eq!(
            seen[0].addresses,
            vec![IpAddr::V4(Ipv4Addr::new(192, 168, 20, 5))]
        );
        assert_eq!(
            seen[0].resolver, None,
            "a locally answered query has no upstream resolver"
        );
    }

    #[test]
    fn negative_ttl_prefers_soa_minimum() {
        let mut with_soa = Message::query();
        with_soa.add_authority(Record::from_rdata(
            Name::from_ascii("example.").unwrap(),
            300,
            RData::SOA(SOA::new(
                Name::from_ascii("ns.example.").unwrap(),
                Name::from_ascii("hostmaster.example.").unwrap(),
                1,
                3600,
                600,
                86400,
                30,
            )),
        ));
        assert_eq!(negative_ttl(&with_soa), 30);
        assert_eq!(negative_ttl(&Message::query()), DEFAULT_NEGATIVE_TTL);
    }

    mod forwarding {
        use super::*;

        use futures_util::future::BoxFuture;
        use justdns_clients::Device;
        use justdns_config::{ForwardProtocol, ForwardRule, ForwardTarget};

        use crate::forward::{ForwardResolve, ForwardTable, TargetSpec};

        /// Always answers A 10.9.9.9 and counts its calls.
        struct Lan {
            calls: Arc<AtomicUsize>,
        }

        impl ForwardResolve for Lan {
            fn lookup(
                &self,
                name: Name,
                _record_type: RecordType,
            ) -> BoxFuture<'_, Result<(DnsResponse, Option<DnssecStatus>), ProtoError>>
            {
                self.calls.fetch_add(1, Ordering::Relaxed);
                Box::pin(async move {
                    let mut message = Message::query();
                    message.metadata.message_type = MessageType::Response;
                    message.add_answer(Record::from_rdata(
                        name,
                        300,
                        RData::A(A(Ipv4Addr::new(10, 9, 9, 9))),
                    ));
                    Ok((DnsResponse::from_message(message)?, None))
                })
            }
        }

        fn rule(zone: &str) -> ForwardRule {
            ForwardRule {
                id: "r1".into(),
                name: "Fritz".into(),
                zone: zone.into(),
                targets: vec![ForwardTarget {
                    protocol: ForwardProtocol::Plain,
                    address: "192.168.178.1".into(),
                    server_name: None,
                    path: None,
                }],
                ..ForwardRule::default()
            }
        }

        fn forwarder(
            rules: &[ForwardRule],
            devices: Vec<Device>,
        ) -> (Arc<Forwarder>, Arc<AtomicUsize>) {
            let calls = Arc::new(AtomicUsize::new(0));
            let sink = calls.clone();
            let make = move |_: &TargetSpec, _: bool| -> Arc<dyn ForwardResolve> {
                Arc::new(Lan {
                    calls: sink.clone(),
                })
            };
            let forwarder = Arc::new(Forwarder::new());
            forwarder.store(ForwardTable::compile_with(rules, true, devices, &make));
            (forwarder, calls)
        }

        fn first_a(response: &Message) -> Option<Ipv4Addr> {
            response.answers.iter().find_map(|r| match &r.data {
                RData::A(a) => Some(a.0),
                _ => None,
            })
        }

        #[tokio::test]
        async fn a_query_from_the_rule_target_is_not_sent_back_to_it() {
            let (fwd, lan_calls) = forwarder(&[rule("fritz.box")], vec![]);
            let (pipe, router_calls) = pipeline(
                Reply::A(Ipv4Addr::new(1, 1, 1, 1)),
                PipelineOptions::default(),
            );
            let pipe = pipe.with_forwarder(fwd);
            let router: IpAddr = "192.168.178.1".parse().unwrap();
            pipe.handle(&request("nas.fritz.box.", RecordType::A), router)
                .await;
            assert_eq!(
                lan_calls.load(Ordering::Relaxed),
                0,
                "no loop back to the router"
            );
            assert_eq!(
                router_calls.load(Ordering::Relaxed),
                1,
                "normal upstream instead"
            );
        }

        #[tokio::test]
        async fn matching_zone_goes_to_the_rule_targets_and_is_logged_as_forward() {
            let (fwd, lan_calls) = forwarder(&[rule("fritz.box")], vec![]);
            let observer = Arc::new(Recording::default());
            let (pipe, router_calls) = pipeline(
                Reply::A(Ipv4Addr::new(1, 1, 1, 1)),
                PipelineOptions::default(),
            );
            let pipe = pipe.with_forwarder(fwd).with_observer(observer.clone());

            let response = pipe
                .handle(&request("nas.fritz.box.", RecordType::A), CLIENT)
                .await;
            assert_eq!(first_a(&response), Some(Ipv4Addr::new(10, 9, 9, 9)));
            assert_eq!(lan_calls.load(Ordering::Relaxed), 1);
            assert_eq!(router_calls.load(Ordering::Relaxed), 0);

            let other = pipe
                .handle(&request("example.com.", RecordType::A), CLIENT)
                .await;
            assert_eq!(first_a(&other), Some(Ipv4Addr::new(1, 1, 1, 1)));

            let seen = observer.seen.lock().unwrap();
            assert_eq!(seen[0].source, AnswerSource::Upstream);
            assert_eq!(seen[0].resolver.as_deref(), Some("forward:Fritz"));
            let trace = seen[0].forward.as_ref().unwrap();
            assert_eq!(trace.via.as_deref(), Some("192.168.178.1"));
            assert!(trace.filtered);
            assert!(seen[1].forward.is_none());
        }

        #[tokio::test]
        async fn filter_true_keeps_blocking_filter_false_skips_it() {
            let (fwd, lan_calls) = forwarder(&[rule("ads.example")], vec![]);
            let (pipe, _) = pipeline(
                Reply::A(Ipv4Addr::new(1, 1, 1, 1)),
                PipelineOptions::default(),
            );
            let pipe = pipe
                .with_policy_engine(own_block_engine())
                .with_forwarder(fwd);
            let response = pipe
                .handle(&request("ads.example.", RecordType::A), CLIENT)
                .await;
            assert_eq!(
                response.response_code,
                ResponseCode::NXDomain,
                "still blocked"
            );
            assert_eq!(lan_calls.load(Ordering::Relaxed), 0);

            let unfiltered = ForwardRule {
                filter: false,
                ..rule("ads.example")
            };
            let (fwd, lan_calls) = forwarder(&[unfiltered], vec![]);
            let (pipe, _) = pipeline(
                Reply::A(Ipv4Addr::new(1, 1, 1, 1)),
                PipelineOptions::default(),
            );
            let pipe = pipe
                .with_policy_engine(own_block_engine())
                .with_forwarder(fwd);
            let response = pipe
                .handle(&request("ads.example.", RecordType::A), CLIENT)
                .await;
            assert_eq!(first_a(&response), Some(Ipv4Addr::new(10, 9, 9, 9)));
            assert_eq!(lan_calls.load(Ordering::Relaxed), 1);
        }

        #[tokio::test]
        async fn rewrite_still_wins_over_a_forwarding_rule() {
            let rewriter = Arc::new(Rewriter::new());
            rewriter.set(&[justdns_rewrite::Rewrite {
                name: "nas.fritz.box".to_owned(),
                ips: vec![IpAddr::V4(Ipv4Addr::new(192, 168, 178, 5))],
                aliases: Vec::new(),
                enabled: true,
                cert: Default::default(),
            }]);
            let (fwd, lan_calls) = forwarder(&[rule("fritz.box")], vec![]);
            let (pipe, _) = pipeline(
                Reply::A(Ipv4Addr::new(1, 1, 1, 1)),
                PipelineOptions::default(),
            );
            let pipe = pipe.with_rewriter(rewriter).with_forwarder(fwd);
            let response = pipe
                .handle(&request("nas.fritz.box.", RecordType::A), CLIENT)
                .await;
            assert_eq!(first_a(&response), Some(Ipv4Addr::new(192, 168, 178, 5)));
            assert_eq!(lan_calls.load(Ordering::Relaxed), 0);
        }

        #[tokio::test]
        async fn device_scoped_answers_are_cached_apart_from_other_clients() {
            let scoped = ForwardRule {
                devices: vec!["192.168.20.10".into()],
                ..rule("example.com")
            };
            let device = Device {
                target: "192.168.20.10".into(),
                name: "Laptop".into(),
                ..Device::default()
            };
            let (fwd, lan_calls) = forwarder(&[scoped], vec![device]);
            let (pipe, router_calls) = pipeline(
                Reply::A(Ipv4Addr::new(1, 1, 1, 1)),
                PipelineOptions::default(),
            );
            let pipe = pipe.with_forwarder(fwd);
            let other = IpAddr::V4(Ipv4Addr::new(192, 168, 20, 99));

            let first = pipe
                .handle(&request("example.com.", RecordType::A), CLIENT)
                .await;
            assert_eq!(first_a(&first), Some(Ipv4Addr::new(10, 9, 9, 9)));
            // Cached for the device; another client must not see it.
            let second = pipe
                .handle(&request("example.com.", RecordType::A), other)
                .await;
            assert_eq!(first_a(&second), Some(Ipv4Addr::new(1, 1, 1, 1)));
            let again = pipe
                .handle(&request("example.com.", RecordType::A), CLIENT)
                .await;
            assert_eq!(first_a(&again), Some(Ipv4Addr::new(10, 9, 9, 9)));
            assert_eq!(
                lan_calls.load(Ordering::Relaxed),
                1,
                "device hit its own cache"
            );
            let other_again = pipe
                .handle(&request("example.com.", RecordType::A), other)
                .await;
            assert_eq!(first_a(&other_again), Some(Ipv4Addr::new(1, 1, 1, 1)));
            assert_eq!(router_calls.load(Ordering::Relaxed), 1);
        }
    }

    fn zones_for_test() -> Arc<Zones> {
        use justdns_zone::{RecordKind, Unknown, Zone, ZoneRecord};
        let rec = |label: &str, kind: RecordKind, ip: Option<Ipv4Addr>, target: &str| ZoneRecord {
            label: label.to_owned(),
            kind,
            ips: ip.map(IpAddr::V4).into_iter().collect(),
            aliases: Vec::new(),
            target: target.to_owned(),
            ttl: None,
            enabled: true,
            note: String::new(),
            cert: Default::default(),
        };
        let zones = Arc::new(Zones::new());
        zones.set(&[
            Zone {
                name: "home.example".to_owned(),
                enabled: true,
                default_ttl: 60,
                unknown: Unknown::Forward,
                note: String::new(),
                records: vec![
                    rec(
                        "nas",
                        RecordKind::Address,
                        Some(Ipv4Addr::new(192, 168, 20, 5)),
                        "",
                    ),
                    rec(
                        "*.apps",
                        RecordKind::Address,
                        Some(Ipv4Addr::new(192, 168, 20, 7)),
                        "",
                    ),
                    rec("www", RecordKind::Cname, None, "example.com"),
                    rec("box", RecordKind::Cname, None, "nas.home.example"),
                ],
            },
            Zone {
                name: "lan".to_owned(),
                enabled: true,
                default_ttl: 30,
                unknown: Unknown::Nxdomain,
                note: String::new(),
                records: vec![],
            },
            Zone {
                name: "work.example".to_owned(),
                enabled: true,
                default_ttl: 30,
                unknown: Unknown::Nxdomain,
                note: String::new(),
                records: vec![
                    rec(
                        "*",
                        RecordKind::Address,
                        Some(Ipv4Addr::new(192, 168, 20, 9)),
                        "",
                    ),
                    rec("mail", RecordKind::Forward, None, ""),
                    rec("relay", RecordKind::Cname, None, "mail.work.example"),
                ],
            },
        ]);
        zones
    }

    #[tokio::test]
    async fn zone_forward_entry_goes_upstream_despite_wildcard() {
        let (pipe, calls) = pipeline(
            Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            PipelineOptions::default(),
        );
        let pipe = pipe.with_zones(zones_for_test());

        let web = pipe
            .handle(&request("web.work.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(
            web.answers[0].data,
            RData::A(A(Ipv4Addr::new(192, 168, 20, 9)))
        );
        assert_eq!(calls.load(Ordering::Relaxed), 0);

        let mail = pipe
            .handle(&request("mail.work.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(mail.response_code, ResponseCode::NoError);
        assert_eq!(
            mail.answers[0].data,
            RData::A(A(Ipv4Addr::new(93, 184, 216, 34)))
        );
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        // CNAME onto a pass-on name: the target comes from upstream.
        let relay = pipe
            .handle(&request("relay.work.example.", RecordType::A), CLIENT)
            .await;
        assert!(matches!(relay.answers[0].data, RData::CNAME(_)));
        assert_eq!(
            relay.answers.last().unwrap().data,
            RData::A(A(Ipv4Addr::new(93, 184, 216, 34)))
        );
    }

    #[tokio::test]
    async fn zone_answers_address_wildcard_and_nxdomain_locally() {
        let observer = Arc::new(Recording::default());
        let (pipe, calls) = pipeline(
            Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            PipelineOptions::default(),
        );
        let pipe = pipe
            .with_zones(zones_for_test())
            .with_observer(observer.clone());

        let nas = pipe
            .handle(&request("nas.home.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(
            nas.answers[0].data,
            RData::A(A(Ipv4Addr::new(192, 168, 20, 5)))
        );
        assert_eq!(nas.answers[0].ttl, 60);

        let app = pipe
            .handle(
                &request("grafana.apps.home.example.", RecordType::A),
                CLIENT,
            )
            .await;
        assert_eq!(
            app.answers[0].data,
            RData::A(A(Ipv4Addr::new(192, 168, 20, 7)))
        );

        // Owned name, missing type: NODATA.
        let txt = pipe
            .handle(&request("nas.home.example.", RecordType::TXT), CLIENT)
            .await;
        assert_eq!(txt.response_code, ResponseCode::NoError);
        assert!(txt.answers.is_empty());

        let nx = pipe
            .handle(&request("tv.lan.", RecordType::A), CLIENT)
            .await;
        assert_eq!(nx.response_code, ResponseCode::NXDomain);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            0,
            "zone answers never forward"
        );

        // Unknown name in a forwarding zone goes upstream.
        pipe.handle(&request("tv.home.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        let seen = observer.seen.lock().unwrap();
        assert_eq!(seen[0].source, AnswerSource::Rewrite);
        assert_eq!(seen[0].zone.as_deref(), Some("JustZone: nas.home.example"));
        assert_eq!(
            seen[1].zone.as_deref(),
            Some("JustZone: *.apps.home.example")
        );
        assert_eq!(seen[3].zone.as_deref(), Some("JustZone: lan"));
        assert!(seen[4].zone.is_none());
    }

    #[tokio::test]
    async fn zone_cname_resolves_target_unfiltered_and_locally() {
        let (pipe, calls) = pipeline(
            Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            options_with_ip_block("93.184.216.34\n"),
        );
        let pipe = pipe.with_zones(zones_for_test());

        // External target: CNAME plus the upstream answer, response-IP block skipped.
        let www = pipe
            .handle(&request("www.home.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(www.response_code, ResponseCode::NoError);
        assert_eq!(
            www.answers[0].data,
            RData::CNAME(CNAME(Name::from_ascii("example.com.").unwrap()))
        );
        assert_eq!(
            www.answers[1].data,
            RData::A(A(Ipv4Addr::new(93, 184, 216, 34)))
        );
        // Second time from the cache.
        pipe.handle(&request("www.home.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        // Target in a zone: resolved locally.
        let boxed = pipe
            .handle(&request("box.home.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(boxed.answers.len(), 2);
        assert_eq!(
            boxed.answers[1].data,
            RData::A(A(Ipv4Addr::new(192, 168, 20, 5)))
        );

        // CNAME query: only the CNAME.
        let only = pipe
            .handle(&request("www.home.example.", RecordType::CNAME), CLIENT)
            .await;
        assert_eq!(only.answers.len(), 1);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn rewrite_wins_over_zone() {
        use justdns_rewrite::Rewrite;
        let rewriter = Arc::new(Rewriter::new());
        rewriter.set(&[Rewrite {
            name: "nas.home.example".to_owned(),
            ips: vec![IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9))],
            aliases: Vec::new(),
            enabled: true,
            cert: Default::default(),
        }]);
        let (pipe, _) = pipeline(Reply::Fail, PipelineOptions::default());
        let pipe = pipe.with_rewriter(rewriter).with_zones(zones_for_test());
        let nas = pipe
            .handle(&request("nas.home.example.", RecordType::A), CLIENT)
            .await;
        assert_eq!(nas.answers[0].data, RData::A(A(Ipv4Addr::new(10, 0, 0, 9))));
    }

    /// Freigabe schlaegt jede Blockquelle, in jedem Geltungsbereich, bei
    /// Cache-Miss und Cache-Treffer; ausserhalb des Bereichs blockt es weiter.
    mod allow_always_wins {
        use super::*;
        use justdns_filter::{BlockCategory, BlockSource, DomainSet, PhishingConfig, Policy};

        const NAME: &str = "allowed.example.";
        const THREAT_V4: Ipv4Addr = Ipv4Addr::new(45, 83, 1, 7);
        const OUTSIDER: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 9, 9, 9));

        #[derive(Clone, Copy, Debug)]
        enum Source {
            NameList,
            Pause,
            PhishingNrd,
            CnameUncloak,
            ResponseIp,
            ResponseIpSiblingAaaa,
        }

        #[derive(Clone, Copy, Debug)]
        enum Scope {
            Global,
            Device,
            DeviceViaMappedV6,
            Range,
            V6Device,
        }

        const SOURCES: [Source; 6] = [
            Source::NameList,
            Source::Pause,
            Source::PhishingNrd,
            Source::CnameUncloak,
            Source::ResponseIp,
            Source::ResponseIpSiblingAaaa,
        ];
        const SCOPES: [Scope; 5] = [
            Scope::Global,
            Scope::Device,
            Scope::DeviceViaMappedV6,
            Scope::Range,
            Scope::V6Device,
        ];

        fn client(scope: Scope) -> IpAddr {
            match scope {
                Scope::Global | Scope::Device => "192.168.20.10".parse().unwrap(),
                Scope::DeviceViaMappedV6 => "::ffff:192.168.20.10".parse().unwrap(),
                Scope::Range => "192.168.30.77".parse().unwrap(),
                Scope::V6Device => "2001:db8::10".parse().unwrap(),
            }
        }

        fn engine(scope: Scope, source: Source) -> Arc<PolicyEngine> {
            let rules = match source {
                Source::NameList => "allowed.example\n",
                Source::CnameUncloak => "tracker.example\n",
                _ => "other.example\n",
            };
            let sources = || {
                vec![BlockSource {
                    category: BlockCategory::Custom,
                    label: "Liste".into(),
                    key: "list".into(),
                    set: std::sync::Arc::new(DomainSet::from_rules(rules)),
                }]
            };
            let pause = |policy: Policy| match source {
                Source::Pause => policy.into_paused("Pause".to_owned()),
                _ => policy,
            };
            let base = match scope {
                Scope::Global => DomainSet::from_rules("allowed.example\n"),
                _ => DomainSet::new(),
            };
            let base = std::sync::Arc::new(base);
            let global = pause(Policy::new(base.clone(), DomainSet::new(), sources()));
            let device = |target: &str| {
                (
                    justdns_clients::parse_target(target).unwrap(),
                    pause(Policy::new(
                        base.clone(),
                        DomainSet::from_rules("allowed.example\n"),
                        sources(),
                    )),
                )
            };
            let devices = match scope {
                Scope::Global => vec![],
                Scope::Device | Scope::DeviceViaMappedV6 => vec![device("192.168.20.10")],
                Scope::Range => vec![device("192.168.30.0/24")],
                Scope::V6Device => vec![device("2001:db8::/64")],
            };
            let engine = PolicyEngine::new();
            engine.publish(global, devices);
            Arc::new(engine)
        }

        fn reply(source: Source) -> Reply {
            match source {
                Source::CnameUncloak => Reply::Cname {
                    target: "cdn.tracker.example.",
                    ip: Ipv4Addr::new(93, 184, 216, 34),
                },
                Source::ResponseIp => Reply::A(THREAT_V4),
                Source::ResponseIpSiblingAaaa => {
                    Reply::Aaaa(Ipv6Addr::new(0x2606, 0x2800, 0, 0, 0, 0, 0, 1))
                }
                _ => Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            }
        }

        fn qtype(source: Source) -> RecordType {
            match source {
                Source::ResponseIpSiblingAaaa => RecordType::AAAA,
                _ => RecordType::A,
            }
        }

        async fn build(scope: Scope, source: Source) -> (Pipeline<Router<Mock>>, Arc<Recording>) {
            let options = options_with_ip_block("45.83.0.0/16\n");
            options.uncloak_cname.store(true, Ordering::Relaxed);
            options.ipv6_enabled.store(true, Ordering::Relaxed);
            let detector = Arc::new(PhishingDetector::new());
            detector.configure(PhishingConfig {
                enabled: true,
                nrd_enabled: true,
                nrd_mode: PhishingMode::Block,
                nrd: std::sync::Arc::new(DomainSet::from_rules(match source {
                    Source::PhishingNrd => "allowed.example\n",
                    _ => "",
                })),
                ..PhishingConfig::default()
            });
            let observer = Arc::new(Recording::default());
            let (pipe, _calls) = pipeline(reply(source), options);
            let pipe = pipe
                .with_policy_engine(engine(scope, source))
                .with_phishing_detector(detector)
                .with_observer(observer.clone());
            if let Source::ResponseIpSiblingAaaa = source {
                let name = Name::from_ascii(NAME).unwrap();
                pipe.cache
                    .insert(
                        CacheKey::new(&name, RecordType::A),
                        CachedEntry::positive(
                            vec![Record::from_rdata(name, 120, RData::A(A(THREAT_V4)))],
                            Duration::from_secs(120),
                        ),
                    )
                    .await;
            }
            (pipe, observer)
        }

        #[tokio::test]
        async fn allow_beats_every_block_source_in_every_scope() {
            for scope in SCOPES {
                for source in SOURCES {
                    let (pipe, observer) = build(scope, source).await;
                    let req = request(NAME, qtype(source));
                    // Zweimal: Cache-Miss, dann Cache-Treffer.
                    for round in 0..2 {
                        let answer = pipe.handle(&req, client(scope)).await;
                        let ctx = format!("{scope:?} x {source:?}, Runde {round}");
                        assert_eq!(answer.response_code, ResponseCode::NoError, "{ctx}");
                        assert!(!answer.answers.is_empty(), "{ctx}: Antwort fehlt");
                        let seen = observer.seen.lock().unwrap();
                        let last = seen.last().unwrap();
                        assert_ne!(last.source, AnswerSource::Blocked, "{ctx}");
                        assert!(last.phishing.is_none(), "{ctx}: Phishing-Marker");
                        assert!(last.block_reason.is_none(), "{ctx}");
                    }
                }
            }
        }

        #[tokio::test]
        async fn outside_the_scope_the_block_still_applies() {
            for scope in SCOPES {
                if let Scope::Global = scope {
                    continue;
                }
                for source in SOURCES {
                    let (pipe, observer) = build(scope, source).await;
                    let req = request(NAME, qtype(source));
                    for round in 0..2 {
                        let answer = pipe.handle(&req, OUTSIDER).await;
                        let ctx = format!("{scope:?} x {source:?}, Runde {round}");
                        assert_eq!(answer.response_code, ResponseCode::NXDomain, "{ctx}");
                        assert!(answer.answers.is_empty(), "{ctx}");
                        let seen = observer.seen.lock().unwrap();
                        assert_eq!(seen.last().unwrap().source, AnswerSource::Blocked, "{ctx}");
                    }
                }
            }
        }

        #[tokio::test]
        async fn allow_written_in_any_form_matches() {
            for (rule, query) in [
                ("@@||allowed.example^", "allowed.example."),
                ("@@||allowed.example^$important", "www.allowed.example."),
                ("https://allowed.example/pfad", "allowed.example."),
                ("*.allowed.example", "a.b.allowed.example."),
                ("ALLOWED.Example.", "allowed.example."),
                ("allowed.example", "ALLOWED.EXAMPLE."),
                ("bücher.example", "xn--bcher-kva.example."),
            ] {
                let mut allow = DomainSet::new();
                allow.add_allow_rule(rule);
                let engine = PolicyEngine::new();
                engine.publish(
                    Policy::new(
                        std::sync::Arc::new(allow),
                        DomainSet::new(),
                        vec![BlockSource {
                            category: BlockCategory::Custom,
                            label: "Liste".into(),
                            key: "list".into(),
                            set: std::sync::Arc::new(DomainSet::from_rules(
                                "allowed.example\nxn--bcher-kva.example\n",
                            )),
                        }],
                    ),
                    vec![],
                );
                let (pipe, _calls) = pipeline(
                    Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
                    PipelineOptions::default(),
                );
                let pipe = pipe.with_policy_engine(Arc::new(engine));
                let answer = pipe.handle(&request(query, RecordType::A), CLIENT).await;
                assert_eq!(
                    answer.response_code,
                    ResponseCode::NoError,
                    "{rule} / {query}"
                );
                assert_eq!(answer.answers.len(), 1, "{rule} / {query}");
            }
        }

        #[tokio::test]
        async fn a_cache_filled_by_an_allowed_client_does_not_open_it_for_others() {
            for source in [Source::CnameUncloak, Source::ResponseIp] {
                let (pipe, _observer) = build(Scope::Device, source).await;
                let req = request(NAME, RecordType::A);
                let inside = pipe.handle(&req, client(Scope::Device)).await;
                assert!(!inside.answers.is_empty(), "{source:?}");
                let outside = pipe.handle(&req, OUTSIDER).await;
                assert_eq!(outside.response_code, ResponseCode::NXDomain, "{source:?}");
                assert!(outside.answers.is_empty(), "{source:?}");
            }
        }

        #[tokio::test]
        async fn a_feed_allow_does_not_lift_the_security_layers() {
            for source in [
                Source::PhishingNrd,
                Source::CnameUncloak,
                Source::ResponseIp,
            ] {
                let (pipe, _observer) = build(Scope::Global, source).await;
                // Basis enthaelt die Freigabe nur ueber ein Abo.
                let feed_only = PolicyEngine::new();
                let rules = match source {
                    Source::CnameUncloak => "tracker.example\n",
                    _ => "other.example\n",
                };
                feed_only.publish(
                    Policy::new(
                        std::sync::Arc::new(DomainSet::from_rules("allowed.example\n")),
                        DomainSet::new(),
                        vec![BlockSource {
                            category: BlockCategory::Custom,
                            label: "Liste".into(),
                            key: "list".into(),
                            set: std::sync::Arc::new(DomainSet::from_rules(rules)),
                        }],
                    )
                    .with_own_allow(std::sync::Arc::new(DomainSet::new())),
                    vec![],
                );
                let pipe = pipe.with_policy_engine(Arc::new(feed_only));
                let answer = pipe.handle(&request(NAME, RecordType::A), CLIENT).await;
                assert_eq!(answer.response_code, ResponseCode::NXDomain, "{source:?}");
            }
        }
    }

    #[test]
    fn is_private_ip_covers_all_ranges() {
        use super::is_private_ip;
        // Private IPv4
        assert!(is_private_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))));
        assert!(is_private_ip(IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1))));
        assert!(is_private_ip(IpAddr::V4(Ipv4Addr::new(172, 31, 255, 254))));
        assert!(is_private_ip(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1))));
        assert!(is_private_ip(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(is_private_ip(IpAddr::V4(Ipv4Addr::new(169, 254, 1, 1))));
        // Public IPv4
        assert!(!is_private_ip(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))));
        assert!(!is_private_ip(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
        // IPv6
        assert!(is_private_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(is_private_ip("fd12::1".parse().unwrap()));
        assert!(is_private_ip("fe80::1".parse().unwrap()));
        assert!(!is_private_ip("2001:db8::1".parse().unwrap()));
    }

    #[tokio::test]
    async fn private_clients_only_refuses_public_ip() {
        let options = PipelineOptions::default();
        options.private_clients_only.store(true, Ordering::Relaxed);
        let (pipe, calls) = pipeline(
            Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            options,
        );
        let public_client = IpAddr::V4(Ipv4Addr::new(85, 10, 20, 30));
        let answer = pipe.handle(&request("example.com.", RecordType::A), public_client).await;
        assert_eq!(answer.response_code, ResponseCode::Refused);
        assert_eq!(calls.load(Ordering::Relaxed), 0, "no upstream lookup");
    }

    #[tokio::test]
    async fn private_clients_only_allows_lan_ip() {
        let options = PipelineOptions::default();
        options.private_clients_only.store(true, Ordering::Relaxed);
        let (pipe, _calls) = pipeline(
            Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            options,
        );
        let answer = pipe.handle(&request("example.com.", RecordType::A), CLIENT).await;
        assert_ne!(answer.response_code, ResponseCode::Refused);
    }

    #[tokio::test]
    async fn private_clients_only_off_allows_public() {
        let (pipe, _calls) = pipeline(
            Reply::A(Ipv4Addr::new(93, 184, 216, 34)),
            PipelineOptions::default(),
        );
        let public_client = IpAddr::V4(Ipv4Addr::new(85, 10, 20, 30));
        let answer = pipe.handle(&request("example.com.", RecordType::A), public_client).await;
        assert_ne!(answer.response_code, ResponseCode::Refused);
    }
}
