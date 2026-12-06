// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chooses which upstream answers a query and runs the configured strategy.
//!
//! Where [`crate::client`] speaks to one resolver, this layer picks between
//! several. The selection is written against the [`Resolve`] trait so it can be
//! exercised without a network.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use arc_swap::ArcSwap;
use hickory_proto::ProtoError;
use hickory_proto::op::{DnsResponse, ResponseCode};
use hickory_proto::rr::{Name, RData, RecordType};

use crate::client::UpstreamClient;
use crate::observer::DnssecStatus;
use crate::recursive::RecursiveClient;
use crate::upstream::{UpstreamConfig, UpstreamMode};

/// A resolved answer together with which resolver produced it and its DNSSEC
/// verdict.
///
/// The [`Resolve`] layer reports this so the query log can attribute an upstream
/// answer to the resolver that gave it — the basis of the per-resolver
/// response-time statistics. `resolver` is a short, human-readable label (the
/// DoT/DoH certificate name, or the plain IP) and is `None` when the answer did
/// not come from a tracked upstream (a test double, say). `dnssec` is the
/// validation verdict the upstream client derived (from the AD flag, with a
/// checking-disabled retry to confirm Bogus); it is `None` when validation is
/// off or the answer did not come from a validating lookup.
#[derive(Clone, Debug)]
pub struct Resolved {
    pub response: DnsResponse,
    pub resolver: Option<Arc<str>>,
    pub dnssec: Option<DnssecStatus>,
}

impl Resolved {
    /// An answer attributed to `resolver` (or to nothing, with `None`), carrying
    /// the DNSSEC `verdict`.
    pub fn new(
        response: DnsResponse,
        resolver: Option<Arc<str>>,
        dnssec: Option<DnssecStatus>,
    ) -> Self {
        Self {
            response,
            resolver,
            dnssec,
        }
    }

    /// An answer whose resolver is not tracked and which carries no verdict.
    pub fn anonymous(response: DnsResponse) -> Self {
        Self {
            response,
            resolver: None,
            dnssec: None,
        }
    }
}

/// Anything that can answer a single query. Implemented by
/// [`UpstreamClient`] for real traffic and by test doubles. The answer carries
/// the resolver that produced it (see [`Resolved`]).
pub trait Resolve {
    fn resolve(
        &self,
        name: Name,
        record_type: RecordType,
    ) -> impl Future<Output = Result<Resolved, ProtoError>> + Send;

    /// Whether this resolver is believed reachable. Fallback mode tries
    /// unhealthy resolvers last.
    fn is_healthy(&self) -> bool {
        true
    }
}

impl Resolve for UpstreamClient {
    async fn resolve(&self, name: Name, record_type: RecordType) -> Result<Resolved, ProtoError> {
        let (response, dnssec) = self.query(name, record_type).await?;
        Ok(Resolved::new(response, Some(self.label()), dnssec))
    }

    fn is_healthy(&self) -> bool {
        UpstreamClient::is_healthy(self)
    }
}

impl Resolve for RecursiveClient {
    async fn resolve(&self, name: Name, record_type: RecordType) -> Result<Resolved, ProtoError> {
        let (response, dnssec) = self.query(name, record_type).await?;
        Ok(Resolved::new(response, Some(self.label()), dnssec))
    }

    fn is_healthy(&self) -> bool {
        RecursiveClient::is_healthy(self)
    }
}

/// Ein Resolver im Live-Router: Upstream oder rekursiv ab den Roots.
pub enum Backend {
    Upstream(UpstreamClient),
    Recursive(Arc<RecursiveClient>),
}

impl Resolve for Backend {
    async fn resolve(&self, name: Name, record_type: RecordType) -> Result<Resolved, ProtoError> {
        match self {
            Backend::Upstream(client) => Resolve::resolve(client, name, record_type).await,
            Backend::Recursive(client) => {
                Resolve::resolve(client.as_ref(), name, record_type).await
            }
        }
    }

    fn is_healthy(&self) -> bool {
        match self {
            Backend::Upstream(client) => client.is_healthy(),
            Backend::Recursive(client) => client.is_healthy(),
        }
    }
}

impl Backend {
    /// Vorwaermen; rekursiv mit Zufallsname, der zugleich die Erreichbarkeit setzt.
    async fn warm(&self) -> bool {
        match self {
            Backend::Upstream(client) => matches!(
                Resolve::resolve(client, Name::root(), RecordType::NS).await,
                Ok(ref resolved) if upstream_answered(resolved.response.response_code)
            ),
            Backend::Recursive(client) => client.probe().await,
        }
    }
}

/// Upper bound on one routed lookup across every upstream tried; past it the
/// query fails (SERVFAIL) instead of hanging the client.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(4);

/// Rekursiv: kalte Ketten brauchen mehrere Runden, plus Zeit fuer den Fallback.
/// Rekursiv ohne Fallback: 1 s Platz + 10 s Aufloesung + Reserve.
const RECURSIVE_RESOLVE_TIMEOUT: Duration = Duration::from_secs(12);
/// Mit Fallback: 1 s Platz + 4 s Aufloesung + Zeit fuer die Upstreams.
const RECURSIVE_FALLBACK_TIMEOUT: Duration = Duration::from_secs(9);

/// Zeitgrenze je Upstream beim Vorwaermen (Platz fuer TLS-Handshake).
const WARM_TIMEOUT: Duration = Duration::from_secs(10);

/// A rule routing a domain (and its subdomains) to a specific resolver.
struct Route<R> {
    suffix: Name,
    resolver: R,
}

/// Dispatches queries to a pool of resolvers using the configured
/// [`UpstreamMode`].
pub struct Router<R> {
    mode: UpstreamMode,
    pool: Vec<R>,
    routes: Vec<Route<R>>,
    next: AtomicUsize,
    timeout: Duration,
}

impl<R> Router<R> {
    pub fn new(mode: UpstreamMode, pool: Vec<R>) -> Self {
        Self {
            mode,
            pool,
            routes: Vec::new(),
            next: AtomicUsize::new(0),
            timeout: RESOLVE_TIMEOUT,
        }
    }

    /// Add a rule routing `suffix` and its subdomains to `resolver`. Only
    /// consulted in [`UpstreamMode::RuleBased`].
    pub fn with_route(mut self, suffix: Name, resolver: R) -> Self {
        self.routes.push(Route { suffix, resolver });
        self
    }

    /// The resolver routing `name`, longest matching suffix first.
    fn route_for(&self, name: &Name) -> Option<&R> {
        self.routes
            .iter()
            .filter(|route| route.suffix.zone_of(name))
            .max_by_key(|route| route.suffix.num_labels())
            .map(|route| &route.resolver)
    }
}

impl Router<Backend> {
    /// Build a router whose resolvers are real upstream clients. `validate` is
    /// the shared DNSSEC switch handed to every client, so flipping it toggles
    /// validation across the whole pool at once; the same handle survives a
    /// router rebuild, so an upstream change does not reset the setting.
    ///
    /// Rekursiv: Recursor zuerst, Upstreams nur mit Fallback, der Reihe nach.
    pub fn from_config(config: &UpstreamConfig, validate: Arc<AtomicBool>) -> Self {
        let recursive = Arc::new(RecursiveClient::new(validate.clone()));
        Self::from_config_shared(config, validate, &recursive)
    }

    /// Wie `from_config`, mit langlebigem Recursor (Caches ueberleben den Umbau).
    pub fn from_config_shared(
        config: &UpstreamConfig,
        validate: Arc<AtomicBool>,
        recursive: &Arc<RecursiveClient>,
    ) -> Self {
        let upstreams = config
            .upstreams
            .iter()
            .map(|upstream| Backend::Upstream(UpstreamClient::new(upstream, validate.clone())));
        let routes = config
            .rules
            .iter()
            .map(|rule| Route {
                suffix: rule.suffix.clone(),
                resolver: Backend::Upstream(UpstreamClient::new(&rule.upstream, validate.clone())),
            })
            .collect();

        let (mode, pool, timeout) = match &config.recursive {
            Some(mode) => {
                recursive.set_fallback(mode.fallback);
                let mut pool = vec![Backend::Recursive(recursive.clone())];
                let timeout = if mode.fallback {
                    pool.extend(upstreams);
                    RECURSIVE_FALLBACK_TIMEOUT
                } else {
                    RECURSIVE_RESOLVE_TIMEOUT
                };
                (UpstreamMode::Fallback, pool, timeout)
            }
            None => (config.mode, upstreams.collect(), RESOLVE_TIMEOUT),
        };

        Self {
            mode,
            pool,
            routes,
            next: AtomicUsize::new(0),
            timeout,
        }
    }

    /// Rekursiver Modus aktiv?
    pub fn is_recursive(&self) -> bool {
        self.pool
            .iter()
            .any(|backend| matches!(backend, Backend::Recursive(_)))
    }

    /// Prime every upstream by sending one throwaway query, so its connection
    /// (for DoT/DoH, the TLS session) is established and held open before real
    /// traffic arrives. Called at startup and periodically, it turns the first
    /// real lookup after an idle stretch from a cold handshake into a warm
    /// round-trip. Errors are ignored — this is best-effort warming, not a query
    /// anyone is waiting on.
    ///
    /// Ergebnis: `Some(true)` sobald ein Upstream antwortet, `None` ohne Upstreams.
    pub async fn warm(&self) -> Option<bool> {
        let mut answered = None;
        for route in &self.routes {
            // Routen nur vorwaermen, zaehlen nicht (LAN-Weiterleitung != Internet).
            let _ = tokio::time::timeout(WARM_TIMEOUT, route.resolver.warm()).await;
        }
        for resolver in &self.pool {
            // Je Upstream begrenzt, ein haengender stoppt die Runde nicht.
            let ok = tokio::time::timeout(WARM_TIMEOUT, resolver.warm())
                .await
                .unwrap_or(false);
            answered = Some(answered.unwrap_or(false) || ok);
        }
        answered
    }
}

/// Upstream hat geantwortet (NoError oder NXDomain, nicht SERVFAIL/REFUSED).
fn upstream_answered(code: ResponseCode) -> bool {
    matches!(code, ResponseCode::NoError | ResponseCode::NXDomain)
}

/// A router is itself a resolver: it answers a query by running its configured
/// strategy over the pool. This lets a router be used wherever a single
/// [`Resolve`] is expected — the pipeline holds one directly, and a
/// [`SharedRouter`] wraps one for live reconfiguration.
impl<R: Resolve + Sync> Resolve for Router<R> {
    async fn resolve(&self, name: Name, record_type: RecordType) -> Result<Resolved, ProtoError> {
        let lookup = async {
            match self.mode {
                UpstreamMode::Racing => self.race(&self.pool, name, record_type).await,
                UpstreamMode::Fallback => self.sequential(&self.pool, name, record_type).await,
                UpstreamMode::LoadBalanced => self.balanced(name, record_type).await,
                UpstreamMode::RuleBased => match self.route_for(&name) {
                    Some(resolver) => resolver.resolve(name, record_type).await,
                    None => self.race(&self.pool, name, record_type).await,
                },
            }
        };
        tokio::time::timeout(self.timeout, lookup)
            .await
            .unwrap_or_else(|_| Err(ProtoError::from("upstream lookup timed out")))
    }
}

impl<R: Resolve + Sync> Router<R> {
    /// Query every resolver at once and take the first success; the last error
    /// stands in once every resolver has failed.
    async fn race(
        &self,
        pool: &[R],
        name: Name,
        record_type: RecordType,
    ) -> Result<Resolved, ProtoError> {
        if pool.is_empty() {
            return Err(ProtoError::from("no upstreams configured"));
        }

        let futures = pool.iter().map(|resolver| {
            Box::pin(resolver.resolve(name.clone(), record_type))
                as Pin<Box<dyn Future<Output = Result<Resolved, ProtoError>> + Send + '_>>
        });

        futures_util::future::select_ok(futures)
            .await
            .map(|(resolved, _)| resolved)
    }

    /// Query resolvers in order, moving on only when one fails. Healthy
    /// resolvers go first, unhealthy ones last, each group in configured order.
    async fn sequential(
        &self,
        pool: &[R],
        name: Name,
        record_type: RecordType,
    ) -> Result<Resolved, ProtoError> {
        let mut last_error = ProtoError::from("no upstreams configured");
        let healthy = pool.iter().filter(|resolver| resolver.is_healthy());
        let unhealthy = pool.iter().filter(|resolver| !resolver.is_healthy());
        for resolver in healthy.chain(unhealthy) {
            match resolver.resolve(name.clone(), record_type).await {
                Ok(resolved) => return Ok(resolved),
                Err(error) => last_error = error,
            }
        }
        Err(last_error)
    }

    /// Pick the next resolver round-robin so load spreads across the pool.
    async fn balanced(&self, name: Name, record_type: RecordType) -> Result<Resolved, ProtoError> {
        if self.pool.is_empty() {
            return Err(ProtoError::from("no upstreams configured"));
        }

        let index = self.next.fetch_add(1, Ordering::Relaxed) % self.pool.len();
        self.pool[index].resolve(name, record_type).await
    }
}

/// A live-swappable handle to the upstream router.
///
/// The pipeline holds one of these (through `Arc`) and so always resolves
/// against the current router; the config layer swaps in a freshly built one
/// when the upstream settings change, so a profile, mode or encryption change
/// takes effect on the next query without a restart. The keepalive task holds
/// the same handle and warms whichever router is current.
#[derive(Clone)]
pub struct SharedRouter {
    inner: Arc<ArcSwap<Router<Backend>>>,
}

impl SharedRouter {
    pub fn new(router: Router<Backend>) -> Self {
        Self {
            inner: Arc::new(ArcSwap::from_pointee(router)),
        }
    }

    /// Replace the live router, e.g. after the upstream settings changed. The
    /// next query (and the next keepalive tick) sees the new one.
    pub fn store(&self, router: Router<Backend>) {
        self.inner.store(Arc::new(router));
    }

    /// The router currently in force — a cheap `Arc` clone, safe to hold across
    /// an await point (unlike an `ArcSwap` guard).
    pub fn current(&self) -> Arc<Router<Backend>> {
        self.inner.load_full()
    }

    /// Resolve a plain hostname over the live upstreams, for background traffic
    /// that has no `Name` of its own to pass (such as the privacy module's decoy
    /// lookups). Goes through the same pool as real queries but bypasses the
    /// pipeline, so it is never logged or counted. Returns whether the upstream
    /// answered; an unparseable host answers `false` without sending anything.
    pub async fn resolve_host(&self, host: &str, want_aaaa: bool) -> bool {
        let Ok(name) = Name::from_ascii(host) else {
            return false;
        };
        let record_type = if want_aaaa {
            RecordType::AAAA
        } else {
            RecordType::A
        };
        self.resolve(name, record_type).await.is_ok()
    }
}

/// A-/AAAA-Adressen eines Hostnamens ueber `resolver` (Bootstrap).
/// Leer bei Fehler oder ungueltigem Namen.
pub async fn lookup_ips<R: Resolve>(
    resolver: &R,
    host: &str,
    want_v6: bool,
) -> Vec<std::net::IpAddr> {
    let host = host.trim().trim_end_matches('.');
    let Ok(name) = Name::from_ascii(format!("{host}.")) else {
        return Vec::new();
    };
    let mut types = vec![RecordType::A];
    if want_v6 {
        types.push(RecordType::AAAA);
    }
    let mut out = Vec::new();
    for record_type in types {
        if let Ok(resolved) = resolver.resolve(name.clone(), record_type).await {
            out.extend(
                resolved
                    .response
                    .answers
                    .iter()
                    .filter_map(|r| match &r.data {
                        RData::A(a) => Some(std::net::IpAddr::V4(a.0)),
                        RData::AAAA(a) => Some(std::net::IpAddr::V6(a.0)),
                        _ => None,
                    }),
            );
        }
    }
    out
}

impl Resolve for SharedRouter {
    async fn resolve(&self, name: Name, record_type: RecordType) -> Result<Resolved, ProtoError> {
        self.current().resolve(name, record_type).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::Ipv4Addr;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    use hickory_proto::op::{Message, MessageType, ResponseCode};
    use hickory_proto::rr::rdata::A;
    use hickory_proto::rr::{RData, Record};

    struct Mock {
        marker: Ipv4Addr,
        fail: bool,
        delay: Option<Duration>,
        calls: Arc<AtomicUsize>,
        healthy: bool,
    }

    impl Mock {
        fn ok(marker: Ipv4Addr) -> Self {
            Self {
                marker,
                fail: false,
                delay: None,
                calls: Arc::new(AtomicUsize::new(0)),
                healthy: true,
            }
        }

        fn failing() -> Self {
            Self {
                marker: Ipv4Addr::UNSPECIFIED,
                fail: true,
                delay: None,
                calls: Arc::new(AtomicUsize::new(0)),
                healthy: true,
            }
        }

        fn slow(mut self, delay: Duration) -> Self {
            self.delay = Some(delay);
            self
        }

        fn unhealthy(mut self) -> Self {
            self.healthy = false;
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
            if self.fail {
                return Err(ProtoError::from("mock failure"));
            }

            let mut message = Message::query();
            message.metadata.message_type = MessageType::Response;
            message.metadata.response_code = ResponseCode::NoError;
            message.add_answer(Record::from_rdata(name, 60, RData::A(A(self.marker))));
            let label: Arc<str> = Arc::from(self.marker.to_string());
            Ok(Resolved::new(
                DnsResponse::from_message(message)?,
                Some(label),
                None,
            ))
        }

        fn is_healthy(&self) -> bool {
            self.healthy
        }
    }

    #[tokio::test]
    async fn lookup_ips_reads_the_answer_addresses() {
        let ok = Mock::ok(Ipv4Addr::new(9, 9, 9, 9));
        assert_eq!(
            lookup_ips(&ok, "dns.example.net.", false).await,
            vec![std::net::IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9))]
        );
        assert!(
            lookup_ips(&Mock::failing(), "dns.example.net", false)
                .await
                .is_empty()
        );
    }

    fn marker_of(resolved: &Resolved) -> Ipv4Addr {
        let RData::A(a) = &resolved.response.answers[0].data else {
            panic!("expected an A record");
        };
        a.0
    }

    fn query(name: &str) -> Name {
        Name::from_ascii(name).unwrap()
    }

    #[tokio::test]
    async fn racing_takes_a_success_over_a_failure() {
        let router = Router::new(
            UpstreamMode::Racing,
            vec![Mock::failing(), Mock::ok(Ipv4Addr::new(2, 2, 2, 2))],
        );

        let response = router
            .resolve(query("example.com."), RecordType::A)
            .await
            .unwrap();
        assert_eq!(marker_of(&response), Ipv4Addr::new(2, 2, 2, 2));
    }

    #[tokio::test]
    async fn racing_prefers_the_faster_upstream() {
        let router = Router::new(
            UpstreamMode::Racing,
            vec![
                Mock::ok(Ipv4Addr::new(1, 1, 1, 1)).slow(Duration::from_millis(50)),
                Mock::ok(Ipv4Addr::new(2, 2, 2, 2)),
            ],
        );

        let response = router
            .resolve(query("example.com."), RecordType::A)
            .await
            .unwrap();
        assert_eq!(marker_of(&response), Ipv4Addr::new(2, 2, 2, 2));
    }

    #[tokio::test]
    async fn fallback_stops_at_the_first_success() {
        let second = Mock::ok(Ipv4Addr::new(2, 2, 2, 2));
        let second_calls = second.calls.clone();
        let router = Router::new(
            UpstreamMode::Fallback,
            vec![Mock::ok(Ipv4Addr::new(1, 1, 1, 1)), second],
        );

        let response = router
            .resolve(query("example.com."), RecordType::A)
            .await
            .unwrap();
        assert_eq!(marker_of(&response), Ipv4Addr::new(1, 1, 1, 1));
        assert_eq!(second_calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn fallback_skips_a_failed_upstream() {
        let router = Router::new(
            UpstreamMode::Fallback,
            vec![Mock::failing(), Mock::ok(Ipv4Addr::new(2, 2, 2, 2))],
        );

        let response = router
            .resolve(query("example.com."), RecordType::A)
            .await
            .unwrap();
        assert_eq!(marker_of(&response), Ipv4Addr::new(2, 2, 2, 2));
    }

    #[tokio::test]
    async fn fallback_tries_an_unhealthy_upstream_last() {
        let down = Mock::ok(Ipv4Addr::new(1, 1, 1, 1)).unhealthy();
        let down_calls = down.calls.clone();
        let router = Router::new(
            UpstreamMode::Fallback,
            vec![down, Mock::ok(Ipv4Addr::new(2, 2, 2, 2))],
        );

        let response = router
            .resolve(query("example.com."), RecordType::A)
            .await
            .unwrap();
        assert_eq!(marker_of(&response), Ipv4Addr::new(2, 2, 2, 2));
        assert_eq!(down_calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_hanging_lookup_times_out() {
        let router = Router::new(
            UpstreamMode::Fallback,
            vec![Mock::ok(Ipv4Addr::new(1, 1, 1, 1)).slow(Duration::from_secs(60))],
        );
        assert!(
            router
                .resolve(query("example.com."), RecordType::A)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn load_balancing_rotates_through_the_pool() {
        let router = Router::new(
            UpstreamMode::LoadBalanced,
            vec![
                Mock::ok(Ipv4Addr::new(1, 1, 1, 1)),
                Mock::ok(Ipv4Addr::new(2, 2, 2, 2)),
                Mock::ok(Ipv4Addr::new(3, 3, 3, 3)),
            ],
        );

        let mut seen = Vec::new();
        for _ in 0..3 {
            let response = router
                .resolve(query("example.com."), RecordType::A)
                .await
                .unwrap();
            seen.push(marker_of(&response));
        }

        assert_eq!(
            seen,
            vec![
                Ipv4Addr::new(1, 1, 1, 1),
                Ipv4Addr::new(2, 2, 2, 2),
                Ipv4Addr::new(3, 3, 3, 3),
            ]
        );
    }

    #[tokio::test]
    async fn rule_based_routes_matching_suffix_and_falls_back_to_the_pool() {
        let router = Router::new(
            UpstreamMode::RuleBased,
            vec![Mock::ok(Ipv4Addr::new(1, 1, 1, 1))],
        )
        .with_route(query("example.com."), Mock::ok(Ipv4Addr::new(9, 9, 9, 9)));

        let routed = router
            .resolve(query("host.example.com."), RecordType::A)
            .await
            .unwrap();
        assert_eq!(marker_of(&routed), Ipv4Addr::new(9, 9, 9, 9));

        let pooled = router
            .resolve(query("example.org."), RecordType::A)
            .await
            .unwrap();
        assert_eq!(marker_of(&pooled), Ipv4Addr::new(1, 1, 1, 1));
    }

    #[tokio::test]
    async fn an_empty_pool_is_an_error() {
        let router: Router<Mock> = Router::new(UpstreamMode::Racing, Vec::new());
        assert!(
            router
                .resolve(query("example.com."), RecordType::A)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn reports_which_resolver_answered() {
        // Racing: the faster upstream wins and its label rides out with the
        // answer. Each mock labels itself with its marker address.
        let racing = Router::new(
            UpstreamMode::Racing,
            vec![
                Mock::ok(Ipv4Addr::new(1, 1, 1, 1)).slow(Duration::from_millis(50)),
                Mock::ok(Ipv4Addr::new(2, 2, 2, 2)),
            ],
        );
        let resolved = racing
            .resolve(query("example.com."), RecordType::A)
            .await
            .unwrap();
        assert_eq!(resolved.resolver.as_deref(), Some("2.2.2.2"));

        // Rule-based: the routed resolver's label is the one reported.
        let routed = Router::new(
            UpstreamMode::RuleBased,
            vec![Mock::ok(Ipv4Addr::new(1, 1, 1, 1))],
        )
        .with_route(query("example.com."), Mock::ok(Ipv4Addr::new(9, 9, 9, 9)));
        let resolved = routed
            .resolve(query("host.example.com."), RecordType::A)
            .await
            .unwrap();
        assert_eq!(resolved.resolver.as_deref(), Some("9.9.9.9"));
    }

    fn recursive_config(recursive: Option<crate::upstream::RecursiveMode>) -> UpstreamConfig {
        let mut config = UpstreamConfig::eu_defaults();
        config.recursive = recursive;
        config
    }

    #[test]
    fn forwarding_pool_has_no_recursor() {
        let router = Router::from_config(&recursive_config(None), Arc::new(AtomicBool::new(false)));
        assert!(!router.is_recursive());
        assert_eq!(router.mode, UpstreamMode::Racing);
        assert_eq!(router.pool.len(), 2);
        assert_eq!(router.timeout, RESOLVE_TIMEOUT);
    }

    #[test]
    fn recursive_without_fallback_is_recursor_only() {
        let router = Router::from_config(
            &recursive_config(Some(crate::upstream::RecursiveMode { fallback: false })),
            Arc::new(AtomicBool::new(false)),
        );
        assert!(router.is_recursive());
        assert_eq!(router.pool.len(), 1);
        assert!(matches!(router.pool[0], Backend::Recursive(_)));
        assert_eq!(router.timeout, RECURSIVE_RESOLVE_TIMEOUT);
    }

    #[test]
    fn recursive_with_fallback_tries_recursor_first() {
        let router = Router::from_config(
            &recursive_config(Some(crate::upstream::RecursiveMode { fallback: true })),
            Arc::new(AtomicBool::new(false)),
        );
        assert_eq!(router.mode, UpstreamMode::Fallback);
        assert_eq!(router.pool.len(), 3);
        assert!(matches!(router.pool[0], Backend::Recursive(_)));
        assert!(matches!(router.pool[1], Backend::Upstream(_)));
        assert_eq!(router.timeout, RECURSIVE_FALLBACK_TIMEOUT);
    }
}
