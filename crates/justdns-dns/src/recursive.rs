// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Rekursive Aufloesung ab den Root-Servern, ohne Upstream-Resolver.
//!
//! Huelle um hickorys `Recursor`. Je DNSSEC-Zustand ein eigener Recursor, erst
//! bei Bedarf gebaut (der validierende braucht mehr Abfragen und Speicher).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use hickory_proto::ProtoError;
use hickory_proto::dnssec::Proof;
use hickory_proto::op::{DnsResponse, Message, MessageType, Query, ResponseCode};
use hickory_proto::rr::{Name, RData, Record, RecordType};
use hickory_resolver::TtlConfig;
use hickory_resolver::config::ResolverOpts;
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::net::{DnsError, NetError, NoRecords};
use hickory_resolver::recursor::{
    DnssecConfig, DnssecPolicy, Recursor, RecursorError, RecursorOptions,
};
use ipnet::IpNet;
use tokio::sync::Semaphore;

use crate::observer::DnssecStatus;

/// Label im Query-Log.
pub const RECURSIVE_LABEL: &str = "recursive";

/// Grenze je rekursiver Abfrage ohne Fallback; laenger als hickorys 5 s je Nameserver,
/// damit ein toter Nameserver nicht die ganze Abfrage kostet.
pub const RECURSIVE_TIMEOUT: Duration = Duration::from_secs(10);

/// Mit Fallback kuerzer, damit die Upstreams noch Zeit haben.
pub const RECURSIVE_TIMEOUT_FALLBACK: Duration = Duration::from_secs(4);

/// Gescheiterte Testabfragen in Folge bis "nicht erreichbar".
const UNHEALTHY_AFTER: usize = 2;

const BUSY: &str = "recursive resolver busy";

/// Wartezeit auf einen freien Platz; danach "busy", kein Ausfall.
const SLOT_WAIT: Duration = Duration::from_secs(1);

/// Hoechstens so viele CNAME-Schritte selbst verfolgen.
const MAX_CNAME_HOPS: usize = 8;

/// Caches des Recursors klein, der Pipeline-Cache sitzt davor. Eintraege, nicht Bytes,
/// daher zusaetzlich TTL-Obergrenzen.
const RESPONSE_CACHE_SIZE: u64 = 256;
const POSITIVE_MAX_TTL: Duration = Duration::from_secs(3_600);
const NEGATIVE_MAX_TTL: Duration = Duration::from_secs(900);
const NS_CACHE_SIZE: usize = 512;
const VALIDATION_CACHE_SIZE: usize = 2_048;

/// Gleichzeitige rekursive Aufloesungen (Schutz gegen Zufalls-Subdomain-Fluten).
const MAX_CONCURRENT: usize = 128;

/// Gleichzeitige Aufloesungen je Zone (letzte zwei Labels); darueber sofort "busy".
const MAX_PER_ZONE: usize = 16;

/// Laengere Namen nicht rekursiv (eine NS-Abfrage je Label).
const MAX_LABELS: u8 = 40;

/// Testabfrage entfaellt, wenn kuerzlich eine echte Abfrage geklappt hat.
const PASSIVE_HEALTH: Duration = Duration::from_secs(120);

/// Lokale und reservierte Zonen: nie an die Roots (RFC 6761, 6303, 8375).
const LOCAL_ZONES: &[&str] = &[
    "localhost.",
    "local.",
    "invalid.",
    "test.",
    "onion.",
    "home.arpa.",
    "lan.",
    "home.",
    "internal.",
    "intranet.",
    "corp.",
    "private.",
    "localdomain.",
    "fritz.box.",
    "10.in-addr.arpa.",
    "127.in-addr.arpa.",
    "0.in-addr.arpa.",
    "254.169.in-addr.arpa.",
    "168.192.in-addr.arpa.",
    "16.172.in-addr.arpa.",
    "17.172.in-addr.arpa.",
    "18.172.in-addr.arpa.",
    "19.172.in-addr.arpa.",
    "20.172.in-addr.arpa.",
    "21.172.in-addr.arpa.",
    "22.172.in-addr.arpa.",
    "23.172.in-addr.arpa.",
    "24.172.in-addr.arpa.",
    "25.172.in-addr.arpa.",
    "26.172.in-addr.arpa.",
    "27.172.in-addr.arpa.",
    "28.172.in-addr.arpa.",
    "29.172.in-addr.arpa.",
    "30.172.in-addr.arpa.",
    "31.172.in-addr.arpa.",
    "c.f.ip6.arpa.",
    "d.f.ip6.arpa.",
    "8.e.f.ip6.arpa.",
    "9.e.f.ip6.arpa.",
    "a.e.f.ip6.arpa.",
    "b.e.f.ip6.arpa.",
    "1.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.ip6.arpa.",
    "0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.ip6.arpa.",
];

/// Typen, die auch ein Einzel-Label (TLD) an die Roots schicken duerfen.
const ZONE_TYPES: &[RecordType] = &[
    RecordType::NS,
    RecordType::SOA,
    RecordType::DS,
    RecordType::DNSKEY,
    RecordType::CDS,
    RecordType::CDNSKEY,
    RecordType::NSEC,
    RecordType::NSEC3PARAM,
];

/// Root-Hints (IANA, a bis m).
const ROOTS_V4: [Ipv4Addr; 13] = [
    Ipv4Addr::new(198, 41, 0, 4),
    Ipv4Addr::new(170, 247, 170, 2),
    Ipv4Addr::new(192, 33, 4, 12),
    Ipv4Addr::new(199, 7, 91, 13),
    Ipv4Addr::new(192, 203, 230, 10),
    Ipv4Addr::new(192, 5, 5, 241),
    Ipv4Addr::new(192, 112, 36, 4),
    Ipv4Addr::new(198, 97, 190, 53),
    Ipv4Addr::new(192, 36, 148, 17),
    Ipv4Addr::new(192, 58, 128, 30),
    Ipv4Addr::new(193, 0, 14, 129),
    Ipv4Addr::new(199, 7, 83, 42),
    Ipv4Addr::new(202, 12, 27, 33),
];

const ROOTS_V6: [Ipv6Addr; 13] = [
    Ipv6Addr::new(0x2001, 0x503, 0xba3e, 0, 0, 0, 0x2, 0x30),
    Ipv6Addr::new(0x2801, 0x1b8, 0x10, 0, 0, 0, 0, 0xb),
    Ipv6Addr::new(0x2001, 0x500, 0x2, 0, 0, 0, 0, 0xc),
    Ipv6Addr::new(0x2001, 0x500, 0x2d, 0, 0, 0, 0, 0xd),
    Ipv6Addr::new(0x2001, 0x500, 0xa8, 0, 0, 0, 0, 0xe),
    Ipv6Addr::new(0x2001, 0x500, 0x2f, 0, 0, 0, 0, 0xf),
    Ipv6Addr::new(0x2001, 0x500, 0x12, 0, 0, 0, 0, 0xd0d),
    Ipv6Addr::new(0x2001, 0x500, 0x1, 0, 0, 0, 0, 0x53),
    Ipv6Addr::new(0x2001, 0x7fe, 0, 0, 0, 0, 0, 0x53),
    Ipv6Addr::new(0x2001, 0x503, 0xc27, 0, 0, 0, 0x2, 0x30),
    Ipv6Addr::new(0x2001, 0x7fd, 0, 0, 0, 0, 0, 0x1),
    Ipv6Addr::new(0x2001, 0x500, 0x9f, 0, 0, 0, 0, 0x42),
    Ipv6Addr::new(0x2001, 0xdc3, 0, 0, 0, 0, 0, 0x35),
];

type Rec = Recursor<TokioRuntimeProvider>;

/// Ergebnis einer einzelnen Recursor-Abfrage.
enum Outcome {
    Positive(Message),
    Negative {
        asked: Query,
        code: ResponseCode,
        authorities: Vec<Record>,
        bogus: bool,
    },
    Bogus,
}

pub struct RecursiveClient {
    validate: Arc<AtomicBool>,
    ipv6: bool,
    plain: OnceLock<Rec>,
    validating: OnceLock<Rec>,
    fallback: AtomicBool,
    healthy: AtomicBool,
    failures: AtomicUsize,
    reported: AtomicBool,
    probes: AtomicU64,
    slots: Semaphore,
    zones: Mutex<HashMap<Name, usize>>,
    born: Instant,
    /// Millisekunden seit `born` + 1 beim letzten Erfolg, 0 = nie.
    last_success: AtomicU64,
}

/// Platz je Zone, gibt ihn beim Drop frei.
struct ZoneSlot<'a> {
    zones: &'a Mutex<HashMap<Name, usize>>,
    zone: Name,
}

impl Drop for ZoneSlot<'_> {
    fn drop(&mut self) {
        let mut zones = self
            .zones
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(count) = zones.get_mut(&self.zone) {
            *count -= 1;
            if *count == 0 {
                zones.remove(&self.zone);
            }
        }
    }
}

impl RecursiveClient {
    /// IPv6-Roots nur bei globaler IPv6-Route (einmal beim Anlegen geprueft).
    pub fn new(validate: Arc<AtomicBool>) -> Self {
        Self::with_ipv6(validate, has_global_ipv6())
    }

    pub fn with_ipv6(validate: Arc<AtomicBool>, ipv6: bool) -> Self {
        Self {
            validate,
            ipv6,
            plain: OnceLock::new(),
            validating: OnceLock::new(),
            fallback: AtomicBool::new(false),
            healthy: AtomicBool::new(true),
            failures: AtomicUsize::new(0),
            reported: AtomicBool::new(false),
            probes: AtomicU64::new(0),
            slots: Semaphore::new(MAX_CONCURRENT),
            zones: Mutex::new(HashMap::new()),
            born: Instant::now(),
            last_success: AtomicU64::new(0),
        }
    }

    /// Erreichbarkeit zuruecksetzen und offenes Problem schliessen (Modus abgeschaltet).
    pub fn reset(&self) {
        self.failures.store(0, Ordering::Relaxed);
        self.healthy.store(true, Ordering::Relaxed);
        if self.reported.swap(false, Ordering::Relaxed) {
            justdns_journal::resolve_keys(
                justdns_journal::Area::Upstream,
                |key| key == RECURSIVE_LABEL,
                "recursive resolution switched off",
            );
        }
    }

    /// Vom Router beim Umbau gesetzt: lokale Namen und Zeitgrenze haengen davon ab.
    pub fn set_fallback(&self, fallback: bool) {
        self.fallback.store(fallback, Ordering::Relaxed);
    }

    fn timeout(&self) -> Duration {
        if self.fallback.load(Ordering::Relaxed) {
            RECURSIVE_TIMEOUT_FALLBACK
        } else {
            RECURSIVE_TIMEOUT
        }
    }

    pub fn uses_ipv6(&self) -> bool {
        self.ipv6
    }

    pub fn is_healthy(&self) -> bool {
        self.healthy.load(Ordering::Relaxed)
    }

    pub(crate) fn label(&self) -> Arc<str> {
        Arc::from(RECURSIVE_LABEL)
    }

    /// Probe-Name, den kein Cache beantwortet: zufaelliges Label unter `arpa`.
    pub fn probe_name(&self) -> Name {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos() as u64)
            .unwrap_or_default();
        let count = self.probes.fetch_add(1, Ordering::Relaxed);
        let label = format!("p{:x}.arpa.", nanos ^ count.rotate_left(32));
        Name::from_ascii(&label).unwrap_or_else(|_| Name::root())
    }

    /// Bau-Fehler nicht merken, naechste Abfrage versucht es erneut.
    fn recursor(&self, validating: bool) -> Result<&Rec, String> {
        let slot = if validating {
            &self.validating
        } else {
            &self.plain
        };
        if let Some(recursor) = slot.get() {
            return Ok(recursor);
        }
        let built = build_recursor(self.ipv6, validating)?;
        let _ = slot.set(built);
        slot.get()
            .ok_or_else(|| "recursive resolver could not start".to_owned())
    }

    /// Eine Abfrage rekursiv aufloesen, mit DNSSEC-Urteil wenn Validierung an.
    /// Aendert die Erreichbarkeit nicht, die setzt nur [`Self::probe`].
    pub async fn query(
        &self,
        mut name: Name,
        record_type: RecordType,
    ) -> Result<(DnsResponse, Option<DnssecStatus>), ProtoError> {
        name.set_fqdn(true);
        if let Some(answer) = localhost_answer(&name, record_type) {
            return answer.map(|r| (r, None));
        }
        if is_local_name(&name, record_type) {
            // Mit Fallback beantworten die Upstreams (etwa der Router) lokale Namen.
            if self.fallback.load(Ordering::Relaxed) {
                return Err(ProtoError::from("local name, left to the upstreams"));
            }
            // Lokal bleibt lokal, ohne Netzverkehr. Einzel-Label: NODATA statt NXDOMAIN,
            // sonst verneint die Antwort eine ganze TLD (RFC 8020).
            let code = if name.num_labels() == 1 {
                ResponseCode::NoError
            } else {
                ResponseCode::NXDomain
            };
            return negative_response(name, record_type, code, Vec::new()).map(|r| (r, None));
        }
        if name.num_labels() > MAX_LABELS {
            return Err(ProtoError::from("name too long for recursive resolution"));
        }
        let validating = self.validate.load(Ordering::Relaxed);
        let answer = self
            .bounded(validating, &name, record_type)
            .await
            .map_err(ProtoError::from)?;
        let millis = u64::try_from(self.born.elapsed().as_millis()).unwrap_or(u64::MAX - 1);
        self.last_success.store(millis + 1, Ordering::Relaxed);
        Ok(answer)
    }

    /// Echte Abfrage hat vor kurzem geklappt.
    fn recently_answered(&self) -> bool {
        let last = self.last_success.load(Ordering::Relaxed);
        last != 0
            && self
                .born
                .elapsed()
                .saturating_sub(Duration::from_millis(last - 1))
                < PASSIVE_HEALTH
    }

    /// Platz je Zone holen, `None` wenn die Zone schon zu viele offen hat.
    fn zone_slot(&self, name: &Name) -> Option<ZoneSlot<'_>> {
        let zone = name.trim_to(2).to_lowercase();
        let mut zones = self
            .zones
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = zones.entry(zone.clone()).or_insert(0);
        if *count >= MAX_PER_ZONE {
            return None;
        }
        *count += 1;
        Some(ZoneSlot {
            zones: &self.zones,
            zone,
        })
    }

    /// Testabfrage an die Roots; setzt die Erreichbarkeit. Ueberlast aendert nichts.
    pub async fn probe(&self) -> bool {
        if self.is_healthy() && self.recently_answered() {
            self.note_reachable();
            return true;
        }
        let validating = self.validate.load(Ordering::Relaxed);
        match self
            .bounded(validating, &self.probe_name(), RecordType::A)
            .await
        {
            Ok(_) => self.note_reachable(),
            Err(error) if error == BUSY => {}
            Err(error) => self.note_failed(&error),
        }
        self.is_healthy()
    }

    /// Platz holen, dann alles unter einer Zeitgrenze.
    async fn bounded(
        &self,
        validating: bool,
        name: &Name,
        record_type: RecordType,
    ) -> Result<(DnsResponse, Option<DnssecStatus>), String> {
        let Some(_zone) = self.zone_slot(name) else {
            return Err(BUSY.to_owned());
        };
        let Ok(Ok(_slot)) = tokio::time::timeout(SLOT_WAIT, self.slots.acquire()).await else {
            return Err(BUSY.to_owned());
        };
        let recursor = self.recursor(validating)?;
        tokio::time::timeout(
            self.timeout(),
            self.attempt(recursor, validating, name, record_type),
        )
        .await
        .unwrap_or_else(|_| Err("recursive lookup timed out".to_owned()))
    }

    async fn attempt(
        &self,
        recursor: &Rec,
        validating: bool,
        name: &Name,
        record_type: RecordType,
    ) -> Result<(DnsResponse, Option<DnssecStatus>), String> {
        match lookup(recursor, validating, name, record_type).await? {
            Outcome::Positive(message) => {
                let verdict = validating.then(|| verdict_of(&message.answers));
                self.finish(
                    into_response(message, name, record_type),
                    name,
                    record_type,
                    verdict,
                )
            }
            Outcome::Bogus => self.bogus(name, record_type),
            Outcome::Negative {
                asked,
                code,
                authorities,
                bogus,
            } => {
                let ours = asked.name() == name && asked.query_type() == record_type;
                // NXDOMAIN gilt auch fuer einen Elternnamen (RFC 8020).
                let ancestor_nx = code == ResponseCode::NXDomain && asked.name().zone_of(name);
                if code == ResponseCode::NXDomain && (ours || ancestor_nx) {
                    return self.negative(name, record_type, code, authorities, bogus);
                }
                // NODATA oder fremde Frage: evtl. Ende einer CNAME-Kette.
                let chain = cname_chain(recursor, validating, name, record_type).await?;
                if !chain.is_empty() {
                    return self
                        .through_chain(recursor, validating, name, record_type, chain)
                        .await;
                }
                if ours {
                    return self.negative(name, record_type, code, authorities, bogus);
                }
                Err(format!(
                    "no records for {} {}",
                    asked.name(),
                    asked.query_type()
                ))
            }
        }
    }

    /// Ziel der Kette direkt aufloesen, Kette voranstellen.
    async fn through_chain(
        &self,
        recursor: &Rec,
        validating: bool,
        name: &Name,
        record_type: RecordType,
        chain: Vec<Record>,
    ) -> Result<(DnsResponse, Option<DnssecStatus>), String> {
        let chain_bogus = chain.iter().any(|record| record.proof == Proof::Bogus);
        let target =
            cname_target(chain.last().expect("chain not empty")).expect("chain holds CNAMEs");
        match lookup(recursor, validating, &target, record_type).await? {
            Outcome::Positive(mut message) => {
                let mut answers = chain;
                answers.append(&mut message.answers);
                let verdict = validating.then(|| verdict_of(&answers));
                message.answers = answers;
                message.queries.clear();
                self.finish(
                    into_response(message, name, record_type),
                    name,
                    record_type,
                    verdict,
                )
            }
            Outcome::Bogus => self.bogus(name, record_type),
            Outcome::Negative {
                code,
                authorities,
                bogus,
                ..
            } => {
                let bogus = validating && (bogus || chain_bogus);
                let mut response = negative_response(name.clone(), record_type, code, authorities)
                    .map_err(|error| error.to_string())?;
                let mut message = response.into_message();
                message.answers = chain;
                response = DnsResponse::from_message(message).map_err(|error| error.to_string())?;
                if bogus {
                    warn_bogus(name, record_type);
                }
                Ok((response, bogus.then_some(DnssecStatus::Bogus)))
            }
        }
    }

    fn finish(
        &self,
        response: Result<DnsResponse, ProtoError>,
        name: &Name,
        record_type: RecordType,
        verdict: Option<DnssecStatus>,
    ) -> Result<(DnsResponse, Option<DnssecStatus>), String> {
        if verdict == Some(DnssecStatus::Bogus) {
            warn_bogus(name, record_type);
        }
        response
            .map(|r| (r, verdict))
            .map_err(|error| error.to_string())
    }

    fn bogus(
        &self,
        name: &Name,
        record_type: RecordType,
    ) -> Result<(DnsResponse, Option<DnssecStatus>), String> {
        warn_bogus(name, record_type);
        negative_response(
            name.clone(),
            record_type,
            ResponseCode::ServFail,
            Vec::new(),
        )
        .map(|r| (r, Some(DnssecStatus::Bogus)))
        .map_err(|error| error.to_string())
    }

    /// Negativ: Urteil nur bei Bogus (wie im Weiterleitungsmodus).
    fn negative(
        &self,
        name: &Name,
        record_type: RecordType,
        code: ResponseCode,
        authorities: Vec<Record>,
        bogus: bool,
    ) -> Result<(DnsResponse, Option<DnssecStatus>), String> {
        let bogus = self.validate.load(Ordering::Relaxed) && bogus;
        if bogus {
            warn_bogus(name, record_type);
        }
        negative_response(name.clone(), record_type, code, authorities)
            .map(|r| (r, bogus.then_some(DnssecStatus::Bogus)))
            .map_err(|error| error.to_string())
    }

    fn note_reachable(&self) {
        self.failures.store(0, Ordering::Relaxed);
        let recovered = !self.healthy.swap(true, Ordering::Relaxed);
        if recovered {
            tracing::info!(upstream = RECURSIVE_LABEL, "recursive resolution recovered");
        }
        if recovered || !self.reported.swap(true, Ordering::Relaxed) {
            justdns_journal::transition(
                justdns_journal::Area::Upstream,
                RECURSIVE_LABEL,
                true,
                "health",
                "recursive resolution recovered".to_owned(),
            );
        }
    }

    fn note_failed(&self, error: &str) {
        let streak = self.failures.fetch_add(1, Ordering::Relaxed) + 1;
        if streak < UNHEALTHY_AFTER {
            return;
        }
        let was_healthy = self.healthy.swap(false, Ordering::Relaxed);
        if was_healthy || !self.reported.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                upstream = RECURSIVE_LABEL,
                error,
                "recursive resolution failing; root servers unreachable?"
            );
            justdns_journal::transition(
                justdns_journal::Area::Upstream,
                RECURSIVE_LABEL,
                false,
                "health",
                format!("recursive resolution failing: {error}"),
            );
        }
    }
}

/// Eine Recursor-Abfrage; Fehler als Text.
async fn lookup(
    recursor: &Rec,
    validating: bool,
    name: &Name,
    record_type: RecordType,
) -> Result<Outcome, String> {
    let query = Query::query(name.clone(), record_type);
    let error = match recursor.resolve(query, Instant::now(), validating).await {
        Ok(message) => return Ok(Outcome::Positive(message)),
        Err(error) => error,
    };
    // RecursorError direkt auswerten: `NetError::from` macht fast alles zu Text.
    let no_records = match error {
        RecursorError::Negative(data) => NoRecords::from(data),
        RecursorError::Net(NetError::Dns(DnsError::NoRecordsFound(no_records))) => no_records,
        RecursorError::Net(NetError::Dns(DnsError::Nsec {
            query,
            response,
            proof,
            ..
        })) => {
            let response = (*response).into_message();
            // Nachweis kann fuer ein CNAME-Ziel gegen die Ausgangsfrage geprueft sein.
            let asked = response
                .queries
                .first()
                .cloned()
                .unwrap_or_else(|| (*query).clone());
            let own_proof =
                asked.name() == query.name() && asked.query_type() == query.query_type();
            // Nicht-Bogus mit Antwort (Wildcard, Opt-out): positive Antwort behalten.
            if proof != Proof::Bogus
                && response.answers.iter().any(|record| {
                    record.name == *query.name()
                        && (record.record_type() == query.query_type()
                            || record.record_type() == RecordType::CNAME)
                })
            {
                return Ok(Outcome::Positive(response));
            }
            return negative_outcome(
                asked,
                response.metadata.response_code,
                response.authorities,
                own_proof && proof == Proof::Bogus,
            );
        }
        RecursorError::Net(NetError::Dns(DnsError::DnssecBogus)) => return Ok(Outcome::Bogus),
        other => return Err(other.to_string()),
    };
    let mut authorities: Vec<Record> = no_records
        .authorities
        .as_deref()
        .map(<[Record]>::to_vec)
        .unwrap_or_default();
    if let Some(soa) = no_records.soa {
        let soa = soa.into_record_of_rdata();
        if !authorities.contains(&soa) {
            authorities.push(soa);
        }
    }
    let bogus = authorities
        .iter()
        .any(|record| record.proof == Proof::Bogus);
    negative_outcome(
        (*no_records.query).clone(),
        no_records.response_code,
        authorities,
        bogus,
    )
}

fn negative_outcome(
    asked: Query,
    code: ResponseCode,
    authorities: Vec<Record>,
    bogus: bool,
) -> Result<Outcome, String> {
    if !matches!(code, ResponseCode::NXDomain | ResponseCode::NoError) {
        return Err(format!("negative answer with {code}"));
    }
    Ok(Outcome::Negative {
        asked,
        code,
        authorities,
        bogus,
    })
}

/// CNAME-Kette ab `name` einzeln abfragen (hickory verliert sie bei Negativ-Antworten).
async fn cname_chain(
    recursor: &Rec,
    validating: bool,
    name: &Name,
    record_type: RecordType,
) -> Result<Vec<Record>, String> {
    let mut chain: Vec<Record> = Vec::new();
    if record_type == RecordType::CNAME {
        return Ok(chain);
    }
    let mut current = name.clone();
    for _ in 0..=MAX_CNAME_HOPS {
        let Outcome::Positive(message) =
            lookup(recursor, validating, &current, RecordType::CNAME).await?
        else {
            return Ok(chain);
        };
        // Per DNAME erzeugter CNAME ist unsigniert: Urteil der DNAME uebernehmen.
        let dname_proof = message
            .answers
            .iter()
            .find(|record| {
                record.record_type() == RecordType::DNAME
                    && record.name != current
                    && record.name.zone_of(&current)
            })
            .map(|record| record.proof);
        let Some(mut record) = message
            .answers
            .into_iter()
            .find(|record| record.name == current && cname_target(record).is_some())
        else {
            return Ok(chain);
        };
        if let Some(proof) = dname_proof {
            record.proof = proof;
        }
        if chain.len() == MAX_CNAME_HOPS {
            return Err(format!("CNAME chain for {name} too long"));
        }
        let target = cname_target(&record).expect("checked");
        if target == *name || target == current || chain.iter().any(|seen| seen.name == target) {
            return Err(format!("CNAME loop at {target}"));
        }
        chain.push(record);
        current = target;
    }
    Err(format!("CNAME chain for {name} too long"))
}

/// A/AAAA unter `localhost.` mit Loopback (RFC 6761), sonst `None`.
fn localhost_answer(
    name: &Name,
    record_type: RecordType,
) -> Option<Result<DnsResponse, ProtoError>> {
    let localhost = Name::from_ascii("localhost.").expect("valid name");
    if !localhost.zone_of(name) {
        return None;
    }
    let data = match record_type {
        RecordType::A => RData::A(Ipv4Addr::LOCALHOST.into()),
        RecordType::AAAA => RData::AAAA(Ipv6Addr::LOCALHOST.into()),
        _ => return None,
    };
    let mut message = Message::query();
    message.metadata.message_type = MessageType::Response;
    message.add_query(Query::query(name.clone(), record_type));
    message.add_answer(Record::from_rdata(name.clone(), 0, data));
    Some(DnsResponse::from_message(message))
}

fn cname_target(record: &Record) -> Option<Name> {
    match &record.data {
        RData::CNAME(cname) => Some(cname.0.clone()),
        _ => None,
    }
}

fn warn_bogus(name: &Name, record_type: RecordType) {
    crate::limited_warn!(
        "DNSSEC validation failed (bogus); answer refused",
        name = %name,
        record = %record_type,
        upstream = RECURSIVE_LABEL
    );
}

fn build_recursor(ipv6: bool, validating: bool) -> Result<Rec, String> {
    let mut roots: Vec<IpAddr> = ROOTS_V4.iter().copied().map(IpAddr::V4).collect();
    let mut ttl = ResolverOpts::default();
    ttl.positive_max_ttl = Some(POSITIVE_MAX_TTL);
    ttl.negative_max_ttl = Some(NEGATIVE_MAX_TTL);
    let mut options = RecursorOptions {
        ns_cache_size: NS_CACHE_SIZE,
        response_cache_size: RESPONSE_CACHE_SIZE,
        cache_policy: TtlConfig::from_opts(&ttl),
        // 0x20: Gross/Klein zufaellig, bei Abweichung faellt hickory auf TCP zurueck.
        case_randomization: true,
        ..RecursorOptions::default()
    };
    // Multicast und Benchmark-Netz nie als Nameserver.
    for net in ["224.0.0.0/4", "198.18.0.0/15"] {
        options.deny_server.push(net.parse().expect("valid prefix"));
    }
    if ipv6 {
        roots.extend(ROOTS_V6.iter().copied().map(IpAddr::V6));
    } else {
        // Ohne IPv6-Route keine Nameserver ueber IPv6 (sonst Timeouts).
        options
            .deny_server
            .push(IpNet::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0).expect("prefix 0 is valid"));
    }
    let policy = if validating {
        let mut config = DnssecConfig::default();
        config.validation_cache_size = Some(VALIDATION_CACHE_SIZE);
        DnssecPolicy::ValidateWithStaticKey(config)
    } else {
        DnssecPolicy::SecurityUnaware
    };
    Recursor::new(&roots, policy, None, options, TokioRuntimeProvider::new())
        .map_err(|error| format!("recursive resolver could not start: {error}"))
}

/// Lokale/reservierte Zone, oder Einzel-Label bei Host-Typen (Root und TLD-Daten nicht).
fn is_local_name(name: &Name, record_type: RecordType) -> bool {
    if name.is_root() {
        return false;
    }
    if name.num_labels() == 1 && !ZONE_TYPES.contains(&record_type) {
        return true;
    }
    local_zones().iter().any(|zone| zone.zone_of(name))
}

/// Einmal geparst; 100.64.0.0/10 als 64 bis 127.100.in-addr.arpa (RFC 6598).
fn local_zones() -> &'static [Name] {
    static ZONES: OnceLock<Vec<Name>> = OnceLock::new();
    ZONES.get_or_init(|| {
        LOCAL_ZONES
            .iter()
            .map(|zone| (*zone).to_owned())
            .chain((64..=127).map(|octet| format!("{octet}.100.in-addr.arpa.")))
            .filter_map(|zone| Name::from_ascii(&zone).ok())
            .collect()
    })
}

/// Globale IPv6-Route vorhanden? `connect` auf UDP sendet nichts.
pub fn has_global_ipv6() -> bool {
    let Ok(socket) = UdpSocket::bind(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))) else {
        return false;
    };
    if socket.connect(SocketAddr::from((ROOTS_V6[0], 53))).is_err() {
        return false;
    }
    match socket.local_addr() {
        Ok(SocketAddr::V6(local)) => is_global_v6(local.ip()),
        _ => false,
    }
}

fn is_global_v6(ip: &Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    !(ip.is_unspecified()
        || ip.is_loopback()
        || (first & 0xfe00) == 0xfc00 // ULA
        || (first & 0xffc0) == 0xfe80 // link-local
        || ip.to_ipv4_mapped().is_some())
}

/// Urteil ueber die Datensaetze (RRSIG ausgenommen).
fn verdict_of(records: &[Record]) -> DnssecStatus {
    let mut all_secure = true;
    let mut any = false;
    let mut insecure = false;
    // Unter einer DNAME erzeugte CNAMEs tragen keine Signatur (RFC 6672).
    let dnames: Vec<&Name> = records
        .iter()
        .filter(|record| record.record_type() == RecordType::DNAME)
        .map(|record| &record.name)
        .collect();
    for record in records.iter().filter(|record| {
        record.record_type() != RecordType::RRSIG
            && !(record.record_type() == RecordType::CNAME
                && dnames
                    .iter()
                    .any(|dname| *dname != &record.name && dname.zone_of(&record.name)))
    }) {
        any = true;
        match record.proof {
            Proof::Bogus => return DnssecStatus::Bogus,
            Proof::Secure => {}
            Proof::Insecure => {
                insecure = true;
                all_secure = false;
            }
            Proof::Indeterminate => all_secure = false,
        }
    }
    if any && all_secure {
        DnssecStatus::Secure
    } else if insecure {
        DnssecStatus::Insecure
    } else {
        DnssecStatus::Indeterminate
    }
}

fn into_response(
    mut message: Message,
    name: &Name,
    record_type: RecordType,
) -> Result<DnsResponse, ProtoError> {
    message.metadata.message_type = MessageType::Response;
    if message.queries.is_empty() {
        message.add_query(Query::query(name.clone(), record_type));
    }
    DnsResponse::from_message(message)
}

fn negative_response(
    name: Name,
    record_type: RecordType,
    response_code: ResponseCode,
    authorities: Vec<Record>,
) -> Result<DnsResponse, ProtoError> {
    let mut message = Message::query();
    message.metadata.message_type = MessageType::Response;
    message.metadata.response_code = response_code;
    message.add_query(Query::query(name, record_type));
    message.add_authorities(authorities);
    DnsResponse::from_message(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    use hickory_proto::rr::RData;
    use hickory_proto::rr::rdata::A;

    fn record(proof: Proof) -> Record {
        let mut record = Record::from_rdata(
            Name::from_ascii("example.com.").unwrap(),
            60,
            RData::A(A(Ipv4Addr::new(192, 0, 2, 1))),
        );
        record.proof = proof;
        record
    }

    #[test]
    fn verdict_secure_only_when_all_secure() {
        assert_eq!(
            verdict_of(&[record(Proof::Secure), record(Proof::Secure)]),
            DnssecStatus::Secure
        );
        assert_eq!(
            verdict_of(&[record(Proof::Secure), record(Proof::Insecure)]),
            DnssecStatus::Insecure
        );
    }

    #[test]
    fn verdict_bogus_wins() {
        assert_eq!(
            verdict_of(&[record(Proof::Secure), record(Proof::Bogus)]),
            DnssecStatus::Bogus
        );
    }

    #[test]
    fn verdict_empty_is_indeterminate() {
        assert_eq!(verdict_of(&[]), DnssecStatus::Indeterminate);
        assert_eq!(
            verdict_of(&[record(Proof::Indeterminate)]),
            DnssecStatus::Indeterminate
        );
    }

    #[test]
    fn global_v6_detection() {
        assert!(is_global_v6(&ROOTS_V6[0]));
        assert!(!is_global_v6(&Ipv6Addr::LOCALHOST));
        assert!(!is_global_v6(&"fd00::1".parse().unwrap()));
        assert!(!is_global_v6(&"fe80::1".parse().unwrap()));
    }

    #[test]
    fn local_names_stay_local() {
        for local in [
            "nas",
            "nas.local",
            "fritz.box",
            "router.home.arpa",
            "pc.lan",
            "1.1.168.192.in-addr.arpa",
            "5.0.20.172.in-addr.arpa",
        ] {
            assert!(
                is_local_name(&Name::from_ascii(local).unwrap(), RecordType::A),
                "{local}"
            );
        }
        for public in ["ietf.org", "example.com", "1.1.1.1.in-addr.arpa", "box"] {
            let name = Name::from_ascii(public).unwrap();
            assert_eq!(
                is_local_name(&name, RecordType::A),
                public == "box",
                "{public}"
            );
        }
        for public in ["1.0.32.172.in-addr.arpa", "1.0.128.100.in-addr.arpa"] {
            let name = Name::from_ascii(public).unwrap();
            assert!(!is_local_name(&name, RecordType::PTR), "{public}");
        }
        for cgnat in [
            "1.0.64.100.in-addr.arpa",
            "1.0.101.100.in-addr.arpa",
            "9.127.100.in-addr.arpa",
        ] {
            let name = Name::from_ascii(cgnat).unwrap();
            assert!(is_local_name(&name, RecordType::PTR), "{cgnat}");
        }
    }

    #[test]
    fn root_and_tld_data_go_to_the_roots() {
        assert!(!is_local_name(&Name::root(), RecordType::NS));
        assert!(!is_local_name(&Name::root(), RecordType::DNSKEY));
        for record_type in [RecordType::NS, RecordType::DS, RecordType::SOA] {
            assert!(!is_local_name(
                &Name::from_ascii("com.").unwrap(),
                record_type
            ));
        }
        assert!(is_local_name(
            &Name::from_ascii("nas.").unwrap(),
            RecordType::AAAA
        ));
        // Lokale Zonen bleiben fuer jeden Typ lokal.
        assert!(is_local_name(
            &Name::from_ascii("local.").unwrap(),
            RecordType::SOA
        ));
    }

    #[tokio::test]
    async fn local_name_answers_nxdomain_without_network() {
        let client = RecursiveClient::with_ipv6(Arc::new(AtomicBool::new(true)), false);
        let (response, verdict) = client
            .query(Name::from_ascii("printer.local").unwrap(), RecordType::A)
            .await
            .unwrap();
        assert_eq!(response.response_code, ResponseCode::NXDomain);
        assert_eq!(verdict, None);
        assert!(client.plain.get().is_none() && client.validating.get().is_none());
    }

    #[tokio::test]
    async fn localhost_and_single_labels() {
        let client = RecursiveClient::with_ipv6(Arc::new(AtomicBool::new(false)), false);
        let (response, _) = client
            .query(Name::from_ascii("localhost").unwrap(), RecordType::AAAA)
            .await
            .unwrap();
        assert_eq!(response.answers.len(), 1);
        let (response, _) = client
            .query(Name::from_ascii("nas").unwrap(), RecordType::A)
            .await
            .unwrap();
        assert_eq!(response.response_code, ResponseCode::NoError);
        assert!(response.answers.is_empty());
    }

    #[test]
    fn dname_synthesized_cname_is_not_bogus() {
        let mut dname = Record::from_rdata(
            Name::from_ascii("old.example.").unwrap(),
            60,
            RData::Unknown {
                code: RecordType::DNAME,
                rdata: hickory_proto::rr::rdata::NULL::with(vec![0]),
            },
        );
        dname.proof = Proof::Secure;
        let mut cname = Record::from_rdata(
            Name::from_ascii("www.old.example.").unwrap(),
            60,
            RData::CNAME(hickory_proto::rr::rdata::CNAME(
                Name::from_ascii("www.new.example.").unwrap(),
            )),
        );
        cname.proof = Proof::Bogus;
        assert_eq!(verdict_of(&[dname, cname]), DnssecStatus::Secure);
    }

    #[tokio::test]
    async fn local_name_goes_to_fallback_upstreams() {
        let client = RecursiveClient::with_ipv6(Arc::new(AtomicBool::new(false)), false);
        client.set_fallback(true);
        assert!(
            client
                .query(Name::from_ascii("nas.fritz.box").unwrap(), RecordType::A)
                .await
                .is_err()
        );
        assert!(client.plain.get().is_none());
    }

    #[test]
    fn probe_names_differ() {
        let client = RecursiveClient::with_ipv6(Arc::new(AtomicBool::new(false)), false);
        let a = client.probe_name();
        let b = client.probe_name();
        assert_ne!(a, b);
        assert_eq!(a.num_labels(), 2);
        assert!(!is_local_name(&a, RecordType::A));
    }

    #[test]
    fn root_hints_complete() {
        assert_eq!(ROOTS_V4.len(), 13);
        assert_eq!(ROOTS_V6.len(), 13);
    }

    #[test]
    fn recursor_builds_both_policies() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            assert!(build_recursor(false, false).is_ok());
            assert!(build_recursor(true, true).is_ok());
        });
    }

    /// Echter Lauf ueber die Root-Server, braucht Internet.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn resolves_from_roots() {
        let client = RecursiveClient::new(Arc::new(AtomicBool::new(true)));
        let (response, verdict) = client
            .query(Name::from_ascii("ietf.org").unwrap(), RecordType::A)
            .await
            .expect("resolves");
        assert_eq!(response.response_code, ResponseCode::NoError);
        assert!(!response.answers.is_empty());
        assert_eq!(verdict, Some(DnssecStatus::Secure));

        let (negative, _) = client
            .query(
                Name::from_ascii("does-not-exist-justdns.example").unwrap(),
                RecordType::A,
            )
            .await
            .expect("negative answer");
        assert_eq!(negative.response_code, ResponseCode::NXDomain);

        let (bogus, verdict) = client
            .query(
                Name::from_ascii("dnssec-failed.org").unwrap(),
                RecordType::A,
            )
            .await
            .expect("answer");
        assert_eq!(bogus.response_code, ResponseCode::NoError);
        assert_eq!(verdict, Some(DnssecStatus::Bogus));

        for validate in [false, true] {
            let client = RecursiveClient::new(Arc::new(AtomicBool::new(validate)));
            // CNAME auf ein Ziel ohne AAAA: NODATA samt Kette, kein Fehler.
            let (nodata, verdict) = client
                .query(
                    Name::from_ascii("www.github.com").unwrap(),
                    RecordType::AAAA,
                )
                .await
                .expect("nodata through cname");
            assert_eq!(nodata.response_code, ResponseCode::NoError, "{validate}");
            assert!(
                nodata
                    .answers
                    .iter()
                    .any(|record| record.record_type() == RecordType::CNAME),
                "{validate}"
            );
            assert_ne!(verdict, Some(DnssecStatus::Bogus));

            let (root, _) = client
                .query(Name::root(), RecordType::NS)
                .await
                .expect("root ns");
            assert_eq!(root.response_code, ResponseCode::NoError);
            assert!(!root.answers.is_empty());

            let (tld, _) = client
                .query(Name::from_ascii("com").unwrap(), RecordType::DS)
                .await
                .expect("com ds");
            assert_eq!(tld.response_code, ResponseCode::NoError);

            assert!(client.probe().await, "{validate}");
            assert!(client.is_healthy());
        }
    }
}
