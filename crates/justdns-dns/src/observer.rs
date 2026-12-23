// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A hook for recording each handled query. The resolver reports what it did
//! through this trait so it stays independent of where the log is kept; the
//! binary wires an implementation to the query store.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use justdns_filter::{GeoBlockHit, PhishingHit};

/// The DNSSEC validation verdict for a query's answer, as the four states of
/// RFC 4035 §4.3. Recorded only when validation was on and the answer came from
/// an upstream; a cache, local, blocked or rewritten answer carries none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DnssecStatus {
    /// A chain of trust back to the root was built and the signatures verified.
    Secure,
    /// The zone is provably unsigned, so there is nothing to verify.
    Insecure,
    /// The answer should have validated but did not — a failed or missing
    /// signature. Treated as an attack signal: such answers are refused.
    Bogus,
    /// Validation could not reach a verdict (the upstream returned no DNSSEC
    /// data, or the chain could not be fetched).
    Indeterminate,
}

/// Which decision stage refused a blocked answer. Set only when the answer was
/// blocked (source [`AnswerSource::Blocked`]); it names the stage for the query
/// log's decision trace and reason tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockStage {
    /// A name block from the filtering policy, before any lookup.
    NameBlock,
    /// A block-mode phishing hit on the queried name.
    Phishing,
    /// A CNAME-cloaked tracker uncovered in the resolved answer.
    CnameUncloak,
    /// The resolved answer carried an IP on a response-IP block list.
    ResponseIp,
    /// JustGeo: Antwort-IP gehoert zu einem geblockten Land oder ASN.
    GeoBlock,
}

/// Where a query's answer came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerSource {
    /// Served from the response cache.
    Cache,
    /// Forwarded to an upstream resolver.
    Upstream,
    /// Answered locally without a lookup (for example a suppressed AAAA).
    Local,
    /// Answered from a user-defined local rewrite (name → fixed IPs).
    Rewrite,
    /// Refused by the blocking engine without a lookup.
    Blocked,
}

/// How the client's query reached JustDNS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientTransport {
    /// Unencrypted DNS on port 53, over UDP or TCP.
    Plain,
    /// DNS-over-TLS (RFC 7858).
    Dot,
    /// DNS-over-HTTPS (RFC 8484).
    Doh,
}

/// One handled query, as the resolver saw it. Record and response codes are the
/// numeric wire values; naming them is left to whoever records the query.
#[derive(Clone, Debug)]
pub struct QueryRecord {
    /// Address of the client that asked.
    pub client: IpAddr,
    /// How the query reached JustDNS: plain port 53, DoT or DoH.
    pub transport: ClientTransport,
    /// The queried name in its textual form (for example `example.com.`).
    pub name: String,
    /// The requested record type, by its numeric wire value.
    pub record_type: u16,
    /// The response code returned, by its numeric wire value.
    pub response_code: u16,
    /// Where the answer came from.
    pub source: AnswerSource,
    /// How long handling took.
    pub duration: Duration,
    /// Number of answer records returned.
    pub answers: u16,
    /// The IPv4/IPv6 addresses the query resolved to, in answer order. Empty for
    /// a block, a NODATA answer, or a non-address record type.
    pub addresses: Vec<IpAddr>,
    /// A short label for the upstream resolver that answered — the DoT/DoH
    /// certificate name or the plain IP — when the answer came from one (source
    /// [`AnswerSource::Upstream`]); `None` for a cache, block, rewrite or other
    /// local answer.
    pub resolver: Option<String>,
    /// The DNSSEC validation verdict, when validation was on and the answer came
    /// from an upstream; `None` for a cache, local, blocked or rewritten answer,
    /// or when validation is off.
    pub dnssec: Option<DnssecStatus>,
    /// The phishing detector's verdict for this query's name, when it fired;
    /// `None` otherwise. A warn-mode hit leaves the answer unchanged and is only
    /// recorded; a block-mode hit is recorded on the answer the block produced.
    pub phishing: Option<PhishingHit>,
    /// Why the answer was blocked by a response-level check rather than a name
    /// block, as a short stable label; `None` otherwise. Currently only
    /// `"threat-ip"`: the resolved answer carried an IP on an IP block list.
    pub block_reason: Option<&'static str>,
    /// Which stage refused a blocked answer, for the query log's decision trace;
    /// `None` when the answer was not blocked.
    pub block_stage: Option<BlockStage>,
    /// Key of the list behind a name or CNAME block (empty when the source has
    /// no list row); `None` otherwise.
    pub block_list: Option<Arc<str>>,
    /// Whether the troubleshooting pause was in effect, so the protective stages
    /// were skipped for this query. Recorded so the trace can show it.
    pub paused: bool,
    /// Set when a Conditional Forwarding rule handled the query.
    pub forward: Option<ForwardTrace>,
    /// JustZone entry that answered (`JustZone: *.home.example`).
    pub zone: Option<String>,
    /// JustGeo-Treffer: Land/ASN das den Block ausgeloest hat.
    pub geo_block: Option<GeoBlockHit>,
}

/// Which forwarding rule answered, for the decision trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardTrace {
    /// Rule name, or its zone/network.
    pub rule: String,
    /// The target that answered; `None` for a cache hit or a failure.
    pub via: Option<String>,
    /// Whether blocklists and phishing still applied.
    pub filtered: bool,
}

/// Something that records handled queries. Implementations must not block for
/// long: they are called inline on the query path.
pub trait QueryObserver: Send + Sync {
    /// Record one handled query.
    fn observe(&self, record: QueryRecord);
}
