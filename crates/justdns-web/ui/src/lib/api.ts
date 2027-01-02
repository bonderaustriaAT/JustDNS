// Typed client for the JustDNS JSON API. The Rust web crate serves these
// under the same origin as the UI, so the paths are relative.

import { reportApiFailure } from "./clientErrors";

export interface Stats {
  total: number;
  cache_hits: number;
  upstream: number;
  local: number;
  nxdomain: number;
  servfail: number;
  blocked: number;
  active_clients: number;
}

export interface ActivityBucket {
  hour_ms: number;
  count: number;
}

/** The troubleshooting blocking-pause state. `pausedUntilMs` is the Unix-ms
 *  deadline while all blocking is paused, or null when protection is active. */
export interface BlockingState {
  pausedUntilMs: number | null;
}

/** One client and how many queries it made over the last 24 hours, with its
 *  device name resolved when one is set. */
export interface ClientCount {
  client: string;
  count: number;
  /** The device name for this address, when a device matches it. */
  name?: string;
}

/** Last-24h figures for the overview's statistics. The live query rate is
 *  derived on the client from successive `stats` polls, not part of this. */
/** One slot of the day clock. */
export interface ClockSlot {
  slotMs: number;
  total: number;
  blocked: number;
  cached: number;
  upstream: number;
  clients: number;
  medianMs: number | null;
}

export interface ClockStats {
  nodeScope: string;
  fromMs: number;
  toMs: number;
  slotMinutes: number;
  firstDataMs: number | null;
  generatedMs: number;
  slots: ClockSlot[];
}

export interface RangeStats {
  nodeScope: string;
  fromMs: number;
  toMs: number;
  total: number;
  blocked: number;
  cached: number;
  upstream: number;
  medianMs: number | null;
  activeClients: number;
  topClients: { client: string; name?: string; count: number; blocked: number }[];
  topBlocked: { name: string; count: number }[];
}

/** Geraete und Median ueber das ganze Fenster, serverseitig genaehert. */
export interface WindowFigures {
  nodeScope: string;
  fromMs: number;
  toMs: number;
  activeClients: number;
  medianMs: number | null;
}

export interface TypeCountEntry {
  type: number;
  count: number;
}

export interface ReasonCountEntry {
  reason: string;
  count: number;
}

export interface ClusterNodeStats {
  nodeId: string;
  name: string;
  url?: string;
  version?: string;
  role?: "primary" | "follower";
  isSelf: boolean;
  lastSyncMs?: number;
  total: number;
  blocked: number;
  cached: number;
  upstream: number;
  medianMs: number | null;
  activeClients: number;
  share: number;
  lastRowMs: number | null;
  hourly: { hourMs: number; total: number; blocked: number; cached: number }[];
}

export interface ClusterStats {
  haEnabled: boolean;
  fromMs: number;
  toMs: number;
  generatedMs: number;
  total: number;
  nodes: ClusterNodeStats[];
}

export interface DayStats {
  total: number;
  blocked: number;
  /** Handling time across every query (cache hits included, so a cache-heavy day
   *  reads fast); median and p95 keep one slow outlier from skewing it. */
  avg_duration_ms: number;
  median_duration_ms: number;
  p95_duration_ms: number;
  top_clients: ClientCount[];
}

/** One domain a client looked up and how often, over the last 24 hours. The
 *  `domain` is fully qualified as the query log stores it (trailing dot); the UI
 *  trims it for display. */
export interface DomainCount {
  domain: string;
  count: number;
}

/** One upstream resolver's performance over the last 24 hours: how many answers
 *  it gave and its handling-time figures. Only forwarded queries count — cache
 *  hits, blocks and local answers never reach a resolver. */
export interface ResolverStat {
  /** The resolver's label — its DoT/DoH certificate name, or plain IP. */
  resolver: string;
  count: number;
  avg_duration_ms: number;
  median_duration_ms: number;
  p95_duration_ms: number;
}

export type UpstreamMode = "racing" | "fallback" | "balanced" | "rules";

/// The speed/privacy profile: a single switch that picks the resolvers and how
/// eagerly answers are cached. Matches the Rust `SpeedProfile`.
export type SpeedProfile = "privacy" | "balanced" | "speed";

/// How a user-defined resolver is reached. Matches the Rust `CustomTransport`.
export type CustomTransport = "plain" | "dot" | "doh";

/// What a blocked name is answered with. Matches the Rust `BlockResponse`.
/// "null-ip" hands back 0.0.0.0 / :: (default); "nx-domain" says the name does
/// not exist.
export type BlockResponse = "null-ip" | "nx-domain";

/// A resolver the user entered by hand. Matches the Rust `CustomUpstream`;
/// stored as typed so a half-finished entry survives editing.
export interface CustomUpstream {
  address: string;
  port: number | null;
  transport: CustomTransport;
  serverName: string | null;
  /** DoH-Pfad, null = /dns-query. */
  path: string | null;
}

/// The settings the server persists. Field names match the Rust `Settings`
/// type (camelCase on the wire), so this is sent and received as-is.
export interface ServerSettings {
  safeSearch: boolean;
  /** Uncloak CNAME-cloaked trackers: block when a CNAME target in the answer is
   *  on a configured block list, even if the queried first-party name is not. */
  uncloakCname: boolean;
  upstreamMode: UpstreamMode;
  encryptUpstream: boolean;
  speedProfile: SpeedProfile;
  customUpstreamsEnabled: boolean;
  customUpstreams: CustomUpstream[];
  /** Rekursiv ab den Root-Servern statt Weiterleitung. */
  recursiveEnabled: boolean;
  /** Rekursiv: bei Fehlern auf die Upstreams ausweichen. */
  recursiveFallback: boolean;
  ipv6: boolean;
  queryLog: boolean;
  logRetentionDays: number;
  /// A display name for this instance, shown in the header.
  instanceName: string;
  /// What a blocked name is answered with: the null IP (default) or NXDOMAIN.
  blockResponse: BlockResponse;
  /// TTL in seconds on every block answer (default 10, max 3600).
  blockTtlSecs: number;
  /// How many seconds since a client's last query still counts it as "active"
  /// on the devices view.
  activeWindowSecs: number;
  /// The IANA time zone schedules are evaluated in (e.g. "Europe/Vienna"), so a
  /// window like "22:00–07:00" means local time across daylight saving.
  timezone: string;
  /// When on, every account must enrol a second factor — the global counterpart
  /// to a user's own `mfaRequired` flag. Enforced server-side as the OR of the
  /// two, so turning this on requires two-factor for everyone at once.
  requireMfa: boolean;
  /// Scheduled-report cadence. Both off by default; see `ReportSettings`.
  reports: ReportSettings;
  /// The module web server on ports 80 and 443 (JustHome, JustPort).
  portal: PortalSettings;
  /// Active notifications (webhook alerts). Off by default; see
  /// `NotificationSettings`.
  notifications: NotificationSettings;
  /// Bearer token that guards the Prometheus `GET /metrics` endpoint. Empty leaves
  /// the endpoint off. A write-only secret: blanked for non-admin readers.
  metricsToken: string;
  /// Globally watched countries and networks (Privacy "where do my devices phone
  /// home" map). Empty by default. Optional on the wire (an older server omits it).
  geoWatch?: GeoWatch;
  /// Phishing protection (homoglyph/Punycode brand imitation + newly registered
  /// domains). Off by default. Optional on the wire (an older server omits it).
  phishing?: Phishing;
  /// The opt-in module set (Privacy module). Off by default. Optional on the
  /// wire (an older server omits it).
  modules?: ModulesSettings;
  /// Only answer queries from private/internal IPs. Public sources get REFUSED.
  privateClientsOnly?: boolean;
  /// Bind listeners on [::] (dual-stack) instead of 0.0.0.0. Restart needed.
  listenIpv6?: boolean;
  /// DNS-Cache-Groesse in MB (8..1024). Neustart noetig.
  cacheSizeMb?: number;
}

/** Warn only (mark the query) or block it outright, chosen per category. Matches
 *  the Rust `PhishingMode`. */
export type PhishingMode = "warn" | "block";

/** How old a domain may be and still count as newly registered for the online
 *  (RDAP) check. Matches the Rust `NrdWindow`. */
export type NrdWindow = "days14" | "days30";

/** When the opt-in online (RDAP) check fires. Matches the Rust `OnlineTrigger`. */
export type OnlineTrigger = "on-suspicion" | "manual" | "every-unknown";

/** Phishing-protection settings. Lookalike/Punycode detection against a shipped
 *  brand catalogue (plus the user's own), and a newly-registered-domain warn set
 *  from the warn feeds, each able to warn or block. Matches the Rust `Phishing`
 *  (camelCase on the wire). */
export interface Phishing {
  /** Master switch: nothing is checked when off. */
  enabled: boolean;
  /** Warn or block on a lookalike/Punycode brand imitation. */
  homoglyphMode: PhishingMode;
  /** The user's own protected brands, by canonical domain (e.g. `meine-firma.at`). */
  brands: string[];
  /** Shipped brand ids the user switched off. */
  disabledBuiltinBrands: string[];
  /** Whether newly-registered-domain warning is on. */
  nrdEnabled: boolean;
  /** Warn or block on a newly-registered-domain hit. */
  nrdMode: PhishingMode;
  /** The age window for the online (RDAP) NRD check. */
  nrdWindow: NrdWindow;
  /** Whether the opt-in online (RDAP) age check is on. Off by default. */
  onlineCheck: boolean;
  /** When the online check fires (only consulted when `onlineCheck` is on). */
  onlineTrigger: OnlineTrigger;
}

/** Default phishing settings, mirroring the Rust `Phishing::default`: everything
 *  off, warn modes, 30-day window, on-suspicion trigger. Backfills an older
 *  server that does not send the field. */
export const DEFAULT_PHISHING: Phishing = {
  enabled: false,
  homoglyphMode: "warn",
  brands: [],
  disabledBuiltinBrands: [],
  nrdEnabled: false,
  nrdMode: "warn",
  nrdWindow: "days30",
  onlineCheck: false,
  onlineTrigger: "on-suspicion",
};

/** One shipped phishing brand, grouped for the dashboard. From
 *  `GET /api/phishing/brands`. */
export interface PhishingBrand {
  id: string;
  name: string;
  /** `tech-mail`, `banks-at` or `banks-de`. */
  group: string;
}

/** The kind of phishing signal recorded on a query. Matches the Rust
 *  `PhishingKind` (snake_case on the wire). */
export type PhishingKind = "lookalike" | "punycode" | "nrd";

/** The phishing verdict recorded on a query, when the detector fired: which
 *  signal, whether it was blocked (vs only warned), and the imitated brand for a
 *  lookalike/Punycode hit. Matches the Rust `PhishingFlag`. */
export interface PhishingFlag {
  kind: PhishingKind;
  blocked: boolean;
  brand?: string;
}

/** The Privacy module's settings: a surveillance graph of cross-device tracking
 *  plus a DNS chaff generator. Off by default; the module starts no background
 *  work and needs no extra resources until it is switched on. Matches the Rust
 *  `PrivacyModule`. */
export interface PrivacyModuleSettings {
  enabled: boolean;
  /** Decoy lookups per minute while chaff is on (0 pauses the trickle). */
  chaffIntensity: number;
}

/** The opt-in module set. Matches the Rust `Modules`. */
export interface ModulesSettings {
  privacy: PrivacyModuleSettings;
  /** Absent on an older server: treat as off. */
  conditionalForwarding?: ConditionalForwardingModuleSettings;
  /** JustHome portals. Absent on an older server: treat as off. */
  justHome?: JustHomeModuleSettings;
  /** JustPort short names. Absent on an older server: treat as off. */
  justPort?: JustPortModuleSettings;
  /** JustZone local zones. Absent on an older server: treat as off. */
  justZone?: JustZoneModuleSettings;
  /** JustConnect SSH sessions. Absent on an older server: treat as off. */
  justConnect?: JustConnectModuleSettings;
  /** JustACME certificates. Absent on an older server: treat as off. */
  justAcme?: JustAcmeModuleSettings;
  justDhcp?: JustDhcpModuleSettings;
  justSpeed?: JustSpeedModuleSettings;
  justGeo?: JustGeoModuleSettings;
}

export interface JustGeoModuleSettings {
  enabled: boolean;
  blockedCountries: string[];
  allowCountries: string[];
  allowAsns: number[];
}

export interface GeoDbStatus {
  available: boolean;
  countryPath?: string;
  asnPath?: string;
  lastCheckedMs?: number;
  lastError?: string;
  fileAgeDays?: number;
  stale: boolean;
}

export interface JustDhcpModuleSettings {
  enabled: boolean;
}

export interface JustSpeedModuleSettings {
  enabled: boolean;
  consentGiven: boolean;
  consentTs?: string | null;
}

export interface SpeedSchedule {
  mon: boolean;
  tue: boolean;
  wed: boolean;
  thu: boolean;
  fri: boolean;
  sat: boolean;
  sun: boolean;
  times: string[];
}

export interface SpeedExpected {
  downloadMbps: number;
  uploadMbps: number;
}

export interface SpeedConfig {
  serverMode: "auto" | "custom";
  customServer: string | null;
  fallbackUrl: string;
  schedule: SpeedSchedule;
  expected: SpeedExpected;
  thresholdPct: number;
  notify: boolean;
}

export interface SpeedResult {
  id: number;
  timestamp: string;
  serverName: string;
  serverLocation: string;
  downloadMbps: number;
  uploadMbps: number;
  latencyMs: number;
  jitterMs: number;
  packetLossPct: number;
}

export type SpeedPhase = "idle" | "server" | "latency" | "download" | "upload" | "done";

/** Live values while a speed test is running. */
export interface SpeedProgress {
  running: boolean;
  phase: SpeedPhase;
  serverName: string;
  downloadMbps: number;
  uploadMbps: number;
  latencyMs: number;
  jitterMs: number;
  phasePct: number;
  error: string | null;
}

export interface SpeedStats {
  count: number;
  avgDownload: number;
  avgUpload: number;
  avgLatency: number;
  minDownload: number;
  maxDownload: number;
  minUpload: number;
  maxUpload: number;
  minLatency: number;
  maxLatency: number;
}

/** The JustACME module switch. */
export interface JustAcmeModuleSettings {
  enabled: boolean;
}

/** Certificate authority. Matches the Rust `Ca`. */
export type AcmeCa = "letsEncrypt" | "letsEncryptStaging" | "zeroSsl";

/** Pfad-Schluessel je CA, wie `Ca::key` in Rust. */
const ACME_CA_KEY: Record<AcmeCa, string> = {
  letsEncrypt: "letsencrypt",
  letsEncryptStaging: "letsencrypt-staging",
  zeroSsl: "zerossl",
};

/** DNS provider type. Matches the Rust `ProviderKind`. */
export type AcmeProviderKind = "cloudflare" | "desec" | "hetzner" | "rfc2136";

/** TSIG algorithm. Matches the Rust `TsigAlg`. */
export type AcmeTsigAlg = "hmac-sha256" | "hmac-sha384" | "hmac-sha512";

/** RFC 2136 details; empty for the API providers. */
export interface AcmeProviderSettings {
  server: string;
  zone: string;
  keyName: string;
  algorithm: AcmeTsigAlg;
}

export interface AcmeProvider {
  id: string;
  name: string;
  kind: AcmeProviderKind;
  settings: AcmeProviderSettings;
  secretSet: boolean;
  usedBy: number;
}

/** Order step while running, or `queued`. */
export type AcmeStep =
  | "queued"
  | "account"
  | "order"
  | "dns"
  | "propagation"
  | "validate"
  | "finalize"
  | "download";

export interface AcmeOrder {
  id: string;
  name: string;
  domains: string[];
  ca: AcmeCa;
  providerId: string;
  autoRenew: boolean;
  cert: { id: string; notAfterMs: number; sans: string[]; expired: boolean } | null;
  step: AcmeStep | null;
  lastAttemptMs: number;
  lastSuccessMs: number;
  lastError: string | null;
  failures: number;
  nextTryMs: number;
}

/** `GET /api/acme`. */
export interface AcmeView {
  enabled: boolean;
  isPrimary: boolean;
  /** Cluster without a primary: nobody orders. */
  needsPrimary: boolean;
  certsAvailable: boolean;
  renewDays: number;
  maxDomains: number;
  email: string;
  zerosslKid: string;
  zerosslHmacSet: boolean;
  /** Konto je CA (Let's Encrypt, ZeroSSL, Staging nur wenn benutzt). */
  accounts: AcmeAccount[];
  providers: AcmeProvider[];
  orders: AcmeOrder[];
}

/** Konto bei einer CA; Status node-lokal auf dem Hauptnode. */
export interface AcmeAccount {
  ca: AcmeCa;
  keySet: boolean;
  /** ZeroSSL: EAB gespeichert; sonst immer true. */
  credentialsSet: boolean;
  certs: number;
  orders: number;
  url: string;
  registeredMs: number;
  checkedMs: number;
  lastError?: string | null;
}

export interface AcmeOrderBody {
  name: string;
  domains: string[];
  ca: AcmeCa;
  providerId: string;
  autoRenew?: boolean;
}

export interface AcmeProviderBody {
  name: string;
  kind: AcmeProviderKind;
  settings: AcmeProviderSettings;
  /** Absent = keep. */
  secret?: string;
}

export interface AcmeSettingsBody {
  email: string;
  zerosslKid: string;
  /** Absent = keep, empty = clear. */
  zerosslHmac?: string;
}

/** The JustZone module switch. */
export interface JustZoneModuleSettings {
  enabled: boolean;
}

/** Entry type. Matches the Rust `RecordKind`. */
export type ZoneRecordKind = "address" | "cname" | "forward";

/** One JustZone entry. Matches the Rust `ZoneRecord`. */
export interface ZoneRecord {
  /** `@`, `nas`, `*`, `*.apps`, relative to the zone. */
  label: string;
  kind: ZoneRecordKind;
  ips: string[];
  aliases: string[];
  target: string;
  /** Empty = zone default. */
  ttl: number | null;
  enabled: boolean;
  note: string;
  certId?: string;
  acmeOrderId?: string;
  /** Unix-ms when a query last matched this entry; absent = never. */
  lastSeen?: number;
}

/** Certificate link of a rewrite or zone entry, at most one id. Empty = none. */
export interface CertLink {
  certId?: string;
  acmeOrderId?: string;
}

/** `GET /api/cert-options`: what the certificate picker offers. */
export interface CertOptions {
  /** Stored certificates not managed by an order. */
  certs: {
    id: string;
    name: string;
    kind: "auto" | "uploaded" | "acme";
    sans: string[];
    notAfterMs: number;
    expired: boolean;
  }[];
  orders: {
    id: string;
    name: string;
    domains: string[];
    cert: { id: string; notAfterMs: number; sans: string[]; expired: boolean } | null;
    step: string | null;
    lastError: string | null;
  }[];
  canRequest: boolean;
  providers: { id: string; name: string; kind: string }[];
}

/** One JustZone zone. Matches the Rust `Zone`. */
export interface Zone {
  name: string;
  enabled: boolean;
  defaultTtl: number;
  unknown: "forward" | "nxdomain";
  note: string;
  records: ZoneRecord[];
}

/** `GET /api/justzone`. */
export interface ZoneView {
  enabled: boolean;
  maxZones: number;
  maxRecords: number;
  maxTtl: number;
  defaultTtl: number;
  zones: Zone[];
  /** Address object names. */
  aliases: string[];
  /** Full names a DNS rewrite answers first. */
  shadowed: string[];
  /** Full names of CNAME entries whose target goes upstream unfiltered. */
  unfiltered: string[];
}

/** `GET /api/justzone/test`. */
export interface ZoneTestView {
  name: string;
  verdict: "rewrite" | "zone" | "pass" | "nodata" | "nxdomain" | "forward" | "off";
  zone?: string;
  entry?: string;
  kind?: ZoneRecordKind;
  answer: string[];
  ttl?: number;
}

/** Rights on a JustConnect host or folder. Matches the Rust `Rights`. */
export interface ConnectRights {
  connect: boolean;
  useCredential: boolean;
  manage: boolean;
}

/** One JustDNS user's grant. Matches the Rust `Grant`. */
export interface ConnectGrant {
  user: string;
  connect?: boolean;
  useCredential?: boolean;
  manage?: boolean;
}

export type ConnectCredentialKind = "key" | "password";

export interface ConnectFolder {
  id: string;
  name: string;
  rights: ConnectRights;
  /** Admins only. */
  grants?: ConnectGrant[];
}

export interface ConnectHost {
  id: string;
  name: string;
  address: string;
  port: number;
  username: string;
  folder: string | null;
  private: boolean;
  credential: { id: string; name: string; kind: ConnectCredentialKind } | null;
  /** `"<alg> SHA256:<fp>"` once trusted. */
  hostKey: string | null;
  agentForwarding: boolean;
  recordSession: boolean;
  rights: ConnectRights;
  grants?: ConnectGrant[] | null;
  tags?: string[];
}

export interface ConnectCredential {
  id: string;
  name: string;
  kind: ConnectCredentialKind;
  private: boolean;
  publicKey: string | null;
  usedBy: number;
}

/** `GET /api/connect`, filtered to what the caller may see. */
export interface ConnectView {
  enabled: boolean;
  requireTotp: boolean;
  /** TOTP given for this sign-in, or not required. */
  unlocked: boolean;
  me: { isAdmin: boolean; canOwnPrivate: boolean; mfa: boolean };
  folders: ConnectFolder[];
  hosts: ConnectHost[];
  credentials: ConnectCredential[];
}

/** TCP reachability of a port. No SSH, no login. */
export type ConnectReach = "open" | "closed" | "notAllowed" | "unresolved";

/** A known device or JustPort target, without port state. */
export interface ConnectSuggestion {
  name: string;
  address: string;
  source: "device" | "justport";
}

/** Body for creating or changing a host. */
export interface ConnectHostInput {
  name: string;
  address: string;
  port: number;
  username: string;
  folder?: string | null;
  private?: boolean;
  credential?: string | null;
  agentForwarding?: boolean;
  recordSession?: boolean;
  grants?: ConnectGrant[] | null;
  tags?: string[];
}

/** A new secret: import, generate or password. Never sent back. */
export type ConnectSecretInput =
  | { mode: "importKey"; privateKey: string; passphrase?: string }
  | { mode: "generateKey" }
  | { mode: "password"; password: string };

/** Shell type for script execution. */
export type ConnectScriptShell = "bash" | "sh";

/** A user-defined parameter for a script. */
export interface ConnectScriptParam {
  key: string;
  label: string;
  defaultValue?: string;
  required?: boolean;
}

/** Recurring schedule for a script. */
export interface ConnectCronSchedule {
  expression: string;
  enabled: boolean;
  targetHosts: string[];
}

/** A reusable script stored in JustConnect. */
export interface ConnectScript {
  id: string;
  name: string;
  description: string;
  content: string;
  shell: ConnectScriptShell;
  timeoutSecs: number;
  parameters: ConnectScriptParam[];
  schedule?: ConnectCronSchedule | null;
}

/** Body for creating or updating a script. */
export interface ConnectScriptInput {
  name: string;
  description?: string;
  content: string;
  shell?: ConnectScriptShell;
  timeoutSecs?: number;
  parameters?: ConnectScriptParam[];
  schedule?: ConnectCronSchedule | null;
}

export type ConnectRunStatus = "success" | "error" | "timeout" | "unreachable" | "running";

/** Live-streamed event from script execution. */
export type ConnectStreamEvent =
  | { type: "output"; hostId: string; stream: "stdout" | "stderr"; data: string }
  | { type: "done"; hostId: string; status: ConnectRunStatus; exitCode: number | null; durationMs: number };

/** Result of running a script on one host. */
export interface ConnectScriptHostResult {
  hostId: string;
  hostname: string;
  address: string;
  status: ConnectRunStatus;
  exitCode: number | null;
  stdout: string;
  stderr: string;
  durationMs: number;
}

/** A completed or running script execution. */
export interface ConnectRunHostResult {
  hostId: string;
  hostname: string;
  address: string;
  status: ConnectRunStatus;
  exitCode: number | null;
  stdoutExcerpt: string;
  stderrExcerpt: string;
  durationMs: number;
}

export interface ConnectScriptRun {
  runId: string;
  scriptId: string;
  scriptName: string;
  startedAt: string;
  finishedAt?: string | null;
  trigger: "manual" | "scheduled";
  results: ConnectRunHostResult[];
}

/** The JustConnect module switch. Matches the Rust `JustConnectModule`. */
export interface JustConnectModuleSettings {
  enabled: boolean;
  /** Second factor before every session. */
  requireTotp?: boolean;
}

/** The JustPort module switch. */
export interface JustPortModuleSettings {
  enabled: boolean;
}

/** What a JustPort name is for. Matches the Rust `PortKind`. */
export type PortKind = "web" | "minecraft" | "other";

/** One JustPort short name. Matches the Rust `PortEntry`. */
export interface PortEntry {
  /** Single label, the address is `<name>.<domain>`. */
  name: string;
  kind: PortKind;
  /** URL for web, `ip[:port]` otherwise (normalised by the server). */
  target: string;
  enabled: boolean;
  /** Own domain for HTTPS, web only, only together with a certificate. */
  publicName?: string;
  certId?: string;
  acmeOrderId?: string;
  /** Reverse-proxy settings for the own domain or local HTTPS. Absent = defaults. */
  proxy?: ProxySettings | null;
  /** HTTPS on the short name with the JustDNS CA, web only, not with an own domain. */
  localTls?: boolean;
}

/** `GET /api/justport/local-ca`: the CA for `.justdns` names and its leaves. */
export interface LocalCaView {
  /** False without a store on this node. */
  available: boolean;
  /** Root files unreadable: only a new CA by hand replaces them. */
  broken: boolean;
  ca: { subject: string; fingerprint: string; notBeforeMs: number; notAfterMs: number } | null;
  leaves: { host: string; notBeforeMs: number; notAfterMs: number }[];
  /** Leaf lifetime today. */
  maxLeafDays: number;
}

/** Set (value) or remove one header. */
export interface HeaderSetting {
  name: string;
  value?: string;
  remove?: boolean;
}

/** Uebernahme aus Pi-hole und AdGuard Home ------------------------------- */

/** Art der Quelle, wie der Server sie meldet. */
export type ImportSourceKind = "piHole5" | "piHole6" | "adGuardHome";

/** Quelle samt erkannter Version. Haelt nie Zugangsdaten. */
export interface ImportSourceInfo {
  kind: ImportSourceKind;
  version?: string;
  /** Host ohne Zugangsdaten oder der Dateiname. */
  origin?: string;
}

/** Die vier uebernehmbaren Bereiche. */
export type ImportArea = "subscriptions" | "block" | "allow" | "devices";

/** Haken je Bereich; abgewaehlt wird nichts davon geschrieben. */
export type ImportSelection = Record<ImportArea, boolean>;

/** Zahlen eines Bereichs. `created` und `failed` fuellt nur die Uebernahme. */
export interface ImportAreaReport {
  new: number;
  duplicate: number;
  rejected: number;
  created: number;
  /** Davon abgeschaltet uebernommen, weil die Quelle sie abgeschaltet fuehrt. */
  disabled: number;
  failed: number;
  samples: string[];
}

/** Ein nicht uebernommener Posten mit Grund. */
export interface ImportSkipped {
  item: string;
  raw: string;
  reason: string;
  /** Kurztext des Servers, Rueckfall wenn die Oberflaeche den Grund nicht kennt. */
  reasonText: string;
  detail?: string;
}

/** Ein nur gezaehlter Bereich zum Nachtragen von Hand. */
export interface ImportNote {
  topic: string;
  count: number;
  items?: string[];
}

/** Ein Posten, den das Anlegen zurueckgewiesen hat. */
export interface ImportFailure {
  item: string;
  /** Grund als Schluessel, damit der Text der Sprachwahl folgt. */
  kind: string;
  value: string;
  error: string;
}

/** Vorschau- oder Ergebnisbericht eines Laufs. */
export interface ImportReport {
  id: string;
  phase: string;
  source: ImportSourceInfo;
  atMs: number;
  selected: ImportSelection;
  areas: Record<ImportArea, ImportAreaReport>;
  skipped: ImportSkipped[];
  notes: ImportNote[];
  failures: ImportFailure[];
  /** Posten ueber der Obergrenze, nicht einzeln aufgefuehrt. */
  skippedOverLimit: number;
  /** Falsch, wenn der Lauf nicht alle Bereiche abschliessen konnte. */
  complete: boolean;
}

/** Quelle und Zugang. Die Zugangsdaten gehen nur fuer diesen Lauf mit und
 *  werden nirgends gespeichert. */
export interface ImportRequest {
  kind?: ImportSourceKind;
  url?: string;
  username?: string;
  password?: string;
  /** Hochgeladene Datei in base64. */
  file?: string;
  fileName?: string;
  selected?: ImportSelection;
}

/** Preset response headers. */
export type SecurityHeader = "hsts" | "frame" | "referrer" | "nosniff" | "csp";

export type ProxyAuthMode = "off" | "justdns" | "basic";

/** Matches the Rust `ProxySettings`. */
export interface ProxySettings {
  hostTarget: boolean;
  verifyTls: boolean;
  websocket: boolean;
  requestHeaders: HeaderSetting[];
  responseHeaders: HeaderSetting[];
  securityHeaders: SecurityHeader[];
  responseTimeoutSecs: number;
  idleTimeoutSecs: number;
  /** 0 = no limit. */
  maxBodyMb: number;
  /** Both empty = everyone. */
  access: { networks: string[]; groups: string[] };
  auth: {
    mode: ProxyAuthMode;
    /** Allowed JustDNS accounts, empty = all. */
    users?: string[];
    basicUser?: string;
    /** Write-only; empty keeps the stored password. */
    basicPassword?: string;
    /** Read-only: a Basic-Auth password is stored. */
    basicPasswordSet?: boolean;
  };
  /** Additional backends for load balancing. */
  backends?: { target: string; weight: number }[];
  /** Load-balancing strategy. */
  lbStrategy?: "round_robin" | "weighted" | "least_connections" | "ip_hash";
  /** Max requests/min per client IP (0 = no limit). */
  rateLimitPerIp?: number;
  /** Max requests/min total (0 = no limit). */
  rateLimitTotal?: number;
  /** Path-based routing rules. */
  pathRoutes?: { matchType: "prefix" | "exact"; path: string; target: string }[];
  /** HTTP→HTTPS redirect (301). */
  forceHttps?: boolean;
  /** Domain redirects: old domains that 301 to this entry's public domain. */
  redirectDomains?: string[];
  /** Response cache enabled. */
  cacheEnabled?: boolean;
  /** Cache max TTL override in seconds (0 = use Cache-Control). */
  cacheMaxTtlSecs?: number;
  /** Max cached body size in KiB (0 = default 512 KiB). */
  cacheMaxBodyKb?: number;
}

/** One access log entry from `/api/justport/access-log`. */
export interface AccessLogEntry {
  timestamp: number;
  client: string;
  host: string;
  method: string;
  path: string;
  status: number;
  latency_ms: number;
  bytes_sent: number;
}

/** `GET /api/justport`. */
export interface PortView {
  enabled: boolean;
  domain: string;
  serverIpv4: string;
  serverIpv6: string;
  /** The shared port-80 listener is up. */
  listening: boolean;
  maxEntries: number;
  entries: PortEntry[];
  /** Names a DNS rewrite or JustHome portal shadows. */
  conflicts: string[];
}

/** Reachability of one entry; `reachable` null = nothing to probe. */
export interface PortReach {
  reachable: boolean | null;
  latencyMs?: number;
}

/** `GET /api/justport/status`. */
export interface PortStatusView {
  reach: Record<string, PortReach>;
  /** Absent without a cluster. */
  cluster?: { nodes: number; same: number };
}

/** The JustHome module switch. */
export interface JustHomeModuleSettings {
  enabled: boolean;
}

export type HomeIconKind = "symbol" | "brand" | "emoji" | "letter" | "image";
export type HomeColor = "green" | "blue" | "violet" | "amber" | "rose" | "slate";

/** Tile icon. symbol: name = id from /api/home/icons. brand: name = simple-icons
 *  slug, value = path data. emoji/letter: value. image: value = PNG data URL. */
export interface HomeIcon {
  kind: HomeIconKind;
  name: string;
  value: string;
  color: HomeColor;
}

export interface HomeEntry {
  id: string;
  title: string;
  url: string;
  description: string;
  icon: HomeIcon;
  check: boolean;
  /** Tile size on the glass page. */
  size?: "s" | "m" | "l";
}

export interface HomeSection {
  id: string;
  title: string;
  entries: HomeEntry[];
}

export type HomeAccess = "public" | "login";

export interface HomePortal {
  id: string;
  name: string;
  host: string;
  access: HomeAccess;
  /** Empty with access "login": every JustDNS user may open it. */
  users: string[];
  sections: HomeSection[];
  /** Entry ids in the dock, at most 6. */
  dock?: string[];
  style?: HomeStyle;
  /** HTTPS with a certificate from the JustDNS CA. */
  localTls?: boolean;
  /** Own domain with a public certificate (JustACME). */
  customDomain?: string;
  certId?: string;
  acmeOrderId?: string;
}

export interface HomeStyle {
  background: string;
  photo: string;
  blur: number;
  opacity: number;
  theme: string;
  /** Reachability checks for the whole page. */
  checks?: boolean;
}

/** `GET /api/home`. */
export interface HomeView {
  available: boolean;
  enabled: boolean;
  serverIpv4: string;
  serverIpv6: string;
  /** The shared port 80 listener of the module web server is up. */
  listening: boolean;
  portals: HomePortal[];
  /** Portal hosts shadowed by a manual DNS rewrite. */
  hostConflicts: string[];
}

export type HomeCheckState = "up" | "down" | "unknown";

export interface HomeEntryStatus {
  state: HomeCheckState;
  latencyMs?: number;
  checkedAt?: number;
}

/** `GET /api/home/status`. */
export interface HomeStatusView {
  entries: Record<string, HomeEntryStatus>;
}

/** One built-in symbol: trusted inner SVG markup for viewBox 0 0 24 24. */
export interface HomeSymbol {
  id: string;
  label: string;
  svg: string;
}

/** An enabled DNS rewrite not yet used in any portal. */
export interface HomeSuggestion {
  name: string;
  url: string;
}

/** The Conditional Forwarding module switch. Matches the Rust module struct. */
export interface ConditionalForwardingModuleSettings {
  enabled: boolean;
}

/** How a forwarding target is reached. */
export type ForwardProtocol = "plain" | "dot" | "doh";

/** One DNS server a forwarding rule sends to. Port defaults: 53 plain, 853 dot,
 *  443 doh. `serverName` is required for dot/doh, `path` is doh only. */
export interface ForwardTarget {
  protocol: ForwardProtocol;
  address: string;
  serverName?: string;
  path?: string;
}

/** A conditional forwarding rule: a domain zone or a network (reverse zones)
 *  sent to its own servers, tried in order. Empty devices+groups = all clients. */
export interface ForwardRule {
  id: string;
  name: string;
  enabled: boolean;
  kind: "domain" | "network";
  zone: string;
  network: string;
  targets: ForwardTarget[];
  devices: string[];
  groups: string[];
  filter: boolean;
  dnssec: boolean;
  namesInLog: boolean;
  note: string;
}

/** A rule as sent on create (and inside a template): no id yet. */
export type ForwardRuleDraft = Omit<ForwardRule, "id">;

/** `GET /api/forwarding`. */
export interface ForwardingView {
  enabled: boolean;
  rules: ForwardRule[];
}

/** A ready-made rule set for a common router or network. */
export interface ForwardTemplate {
  key: string;
  label: { de: string; en: string };
  description: { de: string; en: string };
  rules: ForwardRuleDraft[];
}

export type ForwardTestType = "A" | "AAAA" | "PTR" | "SOA" | "TXT" | "SRV";

/** Result of `POST /api/forwarding/test`. */
export interface ForwardTestResult {
  targets: { target: string; ok: boolean; latencyMs: number | null; error: string | null }[];
  answer: {
    name: string;
    rcode: string;
    records: { type: string; data: string; ttl: number }[];
    via: string | null;
    dnssecChecked: boolean;
  } | null;
  reverse: { ip: string; name: string | null } | null;
}

/** The `{error}` text of a 422 (or any JSON error body), else the raw message. */
export function apiErrorText(error: unknown): string | null {
  if (!(error instanceof ApiError)) return null;
  try {
    const body = JSON.parse(error.message) as { error?: unknown };
    if (typeof body.error === "string" && body.error) return body.error;
  } catch {
    // Plain-text body.
  }
  return error.message || null;
}

/** Default module set, mirroring the Rust `Modules::default`: Privacy off, a
 *  gentle base chaff rate ready for when it is enabled. Backfills an older
 *  server that does not send the field. */
/** The module web server on ports 80 and 443, shared by JustHome and JustPort.
 *  Matches the Rust `PortalServer`. */
export interface PortalSettings {
  /** This node's LAN IPv4 the module names answer with. */
  serverIpv4: string;
  /** This node's LAN IPv6, empty when unused. */
  serverIpv6: string;
  /** Certificate from the store used for HTTPS on port 443; null picks the default. */
  certId: string | null;
  /** Serve plain HTTP only and trust `X-Forwarded-*` from your own reverse proxy. */
  behindReverseProxy: boolean;
}

export const DEFAULT_PORTAL: PortalSettings = {
  serverIpv4: "",
  serverIpv6: "",
  certId: null,
  behindReverseProxy: false,
};

export const DEFAULT_MODULES: ModulesSettings = {
  privacy: { enabled: false, chaffIntensity: 15 },
};

/** One node in the surveillance graph: a device on the network, or a tracker
 *  company it has been seen reaching. Matches the Rust `GraphNode`. */
export interface GraphNode {
  id: string;
  kind: "device" | "company";
  label: string;
  /** Tracker category for a company node (advertising, analytics, …); empty for
   *  a device. */
  category: string;
  contacts: number;
}

/** A weighted edge: a device reached a company this many times in the window.
 *  Matches the Rust `GraphLink`. */
export interface GraphLink {
  source: string;
  target: string;
  contacts: number;
  blocked: number;
}

/** A computed snapshot of who-talks-to-whom across the network, rendered as a
 *  force-directed graph. `generatedMs` is 0 until the first background snapshot
 *  lands. Matches the Rust `SurveillanceGraph`. */
export interface SurveillanceGraph {
  generatedMs: number;
  window: TrackerWindow;
  deviceCount: number;
  companyCount: number;
  nodes: GraphNode[];
  links: GraphLink[];
}

/** One decoy lookup the chaff generator sent. These never appear in the DNS
 *  query log — this is their only record. Matches the Rust `ChaffEntry`. */
export interface ChaffEntry {
  tsMs: number;
  name: string;
  recordType: string;
  answered: boolean;
}

/** The chaff status and its own recent log. Matches the Rust `ChaffStatus`. */
export interface ChaffStatus {
  enabled: boolean;
  intensity: number;
  total: number;
  entries: ChaffEntry[];
}

/** The globally watched countries and networks: answers that resolve into one are
 *  highlighted in the log for every device and, when `onWatchedGeo` is on, can
 *  raise a webhook alert. A group or device can watch more via its own delta.
 *  Matches the Rust `GeoWatch`. */
export interface GeoWatch {
  /** Watched countries (ISO 3166-1 alpha-2, lower-case). */
  countries: string[];
  /** Watched networks, by ASN number. */
  asns: number[];
}

/** An empty global watch set, used to backfill an older server. */
export const EMPTY_GEO_WATCH: GeoWatch = { countries: [], asns: [] };

/// When the daily and weekly activity reports are generated. Both cadences are
/// off by default and configured on the Reports page; the timezone comes from
/// `timezone`. Mirrors the Rust `ReportSettings` (camelCase on the wire). */
export interface ReportSettings {
  dailyEnabled: boolean;
  /** Local hour (0–23) the daily report runs at, covering the previous day. */
  dailyHour: number;
  weeklyEnabled: boolean;
  /** Weekday the weekly report runs on, 1 = Monday … 7 = Sunday. */
  weeklyWeekday: number;
  /** Local hour (0–23) the weekly report runs at, covering the previous week. */
  weeklyHour: number;
}

/** Default report cadence, mirroring the Rust `ReportSettings::default`: both
 *  off, at 06:00, weekly on Monday. Used to backfill an older server that does
 *  not yet send the field. */
export const DEFAULT_REPORT_SETTINGS: ReportSettings = {
  dailyEnabled: false,
  dailyHour: 6,
  weeklyEnabled: false,
  weeklyWeekday: 1,
  weeklyHour: 6,
};

/** Which cadence a stored report belongs to. */
export type ReportPeriod = "daily" | "weekly";

/** One `(name, count)` row of a top-domains / top-blocked list. */
export interface TopName {
  name: string;
  count: number;
}

/** One row of the top-clients list, with the device name resolved when the
 *  report was generated. */
export interface TopClient {
  client: string;
  deviceName?: string;
  count: number;
}

/** The frozen summary a report carries: headline totals, the source breakdown,
 *  DNSSEC verdicts and the three top-lists. */
export interface ReportSummary {
  total: number;
  blocked: number;
  cache: number;
  upstream: number;
  local: number;
  rewrite: number;
  avgDurationMs: number;
  dnssecSecure: number;
  dnssecInsecure: number;
  dnssecBogus: number;
  dnssecIndeterminate: number;
  topDomains: TopName[];
  topBlocked: TopName[];
  topClients: TopClient[];
}

/** A full stored report: its cadence, the window it covers `[fromMs, toMs)`,
 *  when it was generated, and the summary. */
export interface Report {
  id: string;
  period: ReportPeriod;
  fromMs: number;
  toMs: number;
  generatedAtMs: number;
  summary: ReportSummary;
}

/** One compact row of the report index, without the full top-tables. */
export interface ReportListItem {
  id: string;
  period: ReportPeriod;
  fromMs: number;
  toMs: number;
  generatedAtMs: number;
  total: number;
  blocked: number;
}

/** The window the privacy dashboard attributes over. */
export type TrackerWindow = "day" | "week" | "month";

/** One device in a company's drill-down: how much it reached that company. */
export interface CompanyDevice {
  client: string;
  name?: string;
  contacts: number;
  blocked: number;
  allowed: number;
}

/** One name in a company's drill-down: how often that exact domain was looked up. */
export interface CompanyDomain {
  name: string;
  contacts: number;
  blocked: number;
  allowed: number;
}

/** One company a device (or the whole network) reached, with how many lookups
 *  went to it and how many of those the filter blocked versus let through. For a
 *  network-wide company, `devices` and `domains` carry its drill-down (which
 *  devices reached it, which names under it were looked up); for a single
 *  device's company they are omitted and default to empty. */
export interface CompanyContact {
  org: string;
  category: string;
  contacts: number;
  blocked: number;
  allowed: number;
  devices?: CompanyDevice[];
  domains?: CompanyDomain[];
}

/** One device's tracker contacts over the window, with its company breakdown.
 *  `name` is the device's friendly name when one is known. */
export interface DeviceTrackers {
  client: string;
  name?: string;
  contacts: number;
  blocked: number;
  allowed: number;
  companies: CompanyContact[];
}

/** The privacy dashboard payload: network-wide totals, the companies contacted
 *  most, and a per-device breakdown. */
export interface TrackerReport {
  window: TrackerWindow;
  fromMs: number;
  toMs: number;
  totalContacts: number;
  totalBlocked: number;
  totalAllowed: number;
  companies: CompanyContact[];
  devices: DeviceTrackers[];
}

/** The country and network one answer address resolves into, from the offline
 *  GeoIP database. Every field is optional: a database may know the country but
 *  not the network, and a private address carries neither. */
export interface GeoInfo {
  /** ISO 3166-1 alpha-2 country code (e.g. "US"); the UI turns it into a flag
   *  and a localised name. */
  country?: string;
  /** Autonomous-system number of the announcing network. */
  asn?: number;
  /** Human-readable operator of that network (e.g. "CLOUDFLARENET"). */
  org?: string;
}

/** One device in a network's drill-down: how many of its answers resolved there. */
export interface NetworkDevice {
  client: string;
  name?: string;
  contacts: number;
}

/** One destination network the answers resolved into — an ASN, or a country-only
 *  bucket when only the country is known. `devices` is present in the
 *  network-wide list and omitted inside a single device's breakdown. */
export interface NetworkContact {
  asn?: number;
  org?: string;
  country?: string;
  contacts: number;
  devices?: NetworkDevice[];
}

/** One device's outward destinations over the window: total resolved contacts
 *  and the networks it reached most. */
export interface DeviceNetworks {
  client: string;
  name?: string;
  contacts: number;
  networks: NetworkContact[];
}

/** The "where your devices phone home" payload: network-wide destinations and a
 *  per-device breakdown, grouped by the country and ASN each answer resolves
 *  into. The endpoint answers 404 when no GeoIP database is loaded. */
export interface NetworkReport {
  window: TrackerWindow;
  fromMs: number;
  toMs: number;
  totalContacts: number;
  networks: NetworkContact[];
  devices: DeviceNetworks[];
}

/// How a stored certificate came to be. Matches the Rust `CertKind`: one JustDNS
/// minted itself (self-signed, with a local CA to install), or one the operator
/// uploaded.
export type CertKind = "auto" | "uploaded" | "acme";

/// A stored certificate's derived facts, matching the Rust `CertInfo`. Every
/// field is always present. The feature selectors (DoT/DoH/portal) reference
/// a certificate by `id`.
export interface CertInfo {
  /** Stable id the feature settings store to select this certificate. */
  id: string;
  /** Human-readable name shown in the catalogue and the selectors. */
  name: string;
  kind: CertKind;
  /** The leaf certificate's subject (common name, best-effort). */
  subject: string;
  /** The subject alternative names the certificate is valid for. */
  sans: string[];
  /** Validity start, Unix milliseconds. */
  notBeforeMs: number;
  /** Validity end, Unix milliseconds. */
  notAfterMs: number;
  /** SHA-256 fingerprint of the leaf, colon-separated upper-case hex. */
  fingerprint: string;
  /** Whether the certificate is outside its validity window right now. */
  expired: boolean;
  /** Whether a downloadable local CA accompanies it (minted certs only). */
  hasCa: boolean;
  /** SHA-256 fingerprint of the issuing CA; null when none accompanies it. */
  issuerFingerprint: string | null;
}

/// A stored certificate plus which features currently select it, matching the
/// Rust `CertListItem`. `usedBy` holds feature ids: `dot`, `doh`, `portal`.
export interface CertListItem extends CertInfo {
  usedBy: string[];
}

/// State of the encrypted client-DNS endpoints (DoT on 853, DoH on `/dns-query`).
/// Matches the Rust `TlsStatus`; every field is always present so the UI never
/// has to guard a missing value. `available` is false when TLS could not be
/// prepared, in which case the section is shown disabled. `dotCertId`/`dohCertId`
/// are the ids of the stored certificate each endpoint serves; an empty string
/// means the store default.
export interface TlsStatus {
  available: boolean;
  dotEnabled: boolean;
  dohEnabled: boolean;
  hostname: string;
  dotCertId: string;
  dohCertId: string;
  dotPort: number;
  dohPort: number;
  /** Dashboard over HTTPS, node-local. */
  webHttpsEnabled: boolean;
  webHttpsCertId: string;
  webHttpsRedirect: boolean;
  webHttpsPort: number;
  /** Port des HTTP-Listeners, fuer den Proxy-Hinweis. */
  webPort: number;
  webHttpsRunning: boolean;
  /** Ob diese Node schon einmal selbst über HTTPS erreicht wurde. */
  webHttpsReachable: boolean;
  webHttpsError: string | null;
}

/// The writable part of the encrypted-DNS settings, sent on a save. A blank
/// cert id selects the store default; the serde default on the server accepts an
/// omitted one.
export interface TlsSettings {
  dotEnabled: boolean;
  dohEnabled: boolean;
  hostname: string;
  dotCertId?: string;
  dohCertId?: string;
  /** Absent = keep. */
  webHttpsEnabled?: boolean;
  webHttpsCertId?: string;
  webHttpsRedirect?: boolean;
}

/// Which shape a notification webhook payload takes, matching the Rust
/// `WebhookFormat` (lowercase on the wire).
export type WebhookFormat = "generic" | "ntfy" | "slack" | "discord" | "telegram";

/// Which transport one notification method uses. Matches the Rust `MethodKind`.
export type MethodKind = "webhook" | "mail";

/// How the SMTP connection is protected. Matches the Rust `MailSecurity`.
export type MailSecurity = "starttls" | "tls" | "none";

/// How the SMTP session authenticates. Matches the Rust `MailAuth`.
export type MailAuth = "password" | "none";

/// The mail providers the server knows the submission settings of. `custom`
/// leaves every field to the user. Matches the Rust `MailProvider`.
export type MailProvider =
  | "gmail"
  | "gmx"
  | "webde"
  | "outlook"
  | "proton"
  | "mailbox"
  | "posteo"
  | "custom";

/// The webhook half of a notification method.
export interface WebhookMethod {
  format: WebhookFormat;
  /// The target. For most formats the full URL; for `telegram` the bot token.
  /// A write-only secret: blanked on read, and sending it empty keeps the
  /// stored one.
  url: string;
  telegramChatId: string;
}

/// The mail half of a notification method: one SMTP account and its recipients.
export interface MailMethod {
  provider: MailProvider;
  host: string;
  port: number;
  security: MailSecurity;
  auth: MailAuth;
  user: string;
  /// A write-only secret, like the webhook URL.
  password: string;
  /// The sender address. Empty = `user`.
  from: string;
  fromName: string;
  to: string[];
  subjectPrefix: string;
}

/// One way of being told. Both halves always travel, `kind` says which one is
/// used, so switching a method between them loses nothing that was typed.
export interface NotificationMethod {
  /// Assigned by the server when the method is created. Empty on a method the
  /// dashboard has just added; the server fills it in on save.
  id: string;
  enabled: boolean;
  /// A name of the user's choosing. Empty = built from kind and target.
  label: string;
  kind: MethodKind;
  webhook: WebhookMethod;
  mail: MailMethod;
}

/// What one method made of a test, matching the Rust `NotificationsTestResult`.
export interface NotificationTestResult {
  id: string;
  name: string;
  ok: boolean;
  error: string;
}

/// One known provider as the server fills it in. `host` empty and `port` 0 mark
/// `custom`, where the user enters everything.
export interface MailProviderInfo {
  id: MailProvider;
  host: string;
  port: number;
  security: MailSecurity;
}

/// Active-notification settings, matching the Rust `Notifications`. When
/// `enabled`, every switched-on event goes to every switched-on method.
export interface NotificationSettings {
  enabled: boolean;
  /// The methods a message goes to. Open-ended, several of a kind included.
  /// Optional on the wire (an older server omits it).
  methods?: NotificationMethod[];
  /// The webhook target. For most formats the full URL to POST to; for
  /// `telegram` it is the bot token (the chat id is set separately).
  webhookUrl: string;
  webhookFormat: WebhookFormat;
  /// The Telegram chat id to deliver to (only used when `webhookFormat` is
  /// `telegram`).
  telegramChatId: string;
  onNodeDown: boolean;
  onUpdate: boolean;
  onCertExpiry: boolean;
  onDeviceSpike: boolean;
  /// Alert when an answer resolves into a watched country or network. Off by
  /// default. Optional on the wire (an older server omits it).
  onWatchedGeo?: boolean;
  /// Alert when the phishing detector warns or blocks a query. Off by default.
  /// Optional on the wire (an older server omits it).
  onPhishing?: boolean;
  /// Alarm bei längerem Abgleich-Ausfall. Fehlt bei älteren Servern.
  onSyncOutage?: boolean;
  syncOutageMinutes?: number;
  certExpiryDays: number;
  spikeBlockedThreshold: number;
  spikeWindowMins: number;
}

/// Default notification settings, mirroring the Rust `Notifications::default`:
/// off, generic webhook, deterministic events on and the heuristic off. Used to
/// backfill an older server that does not yet send the field.
export const DEFAULT_NOTIFICATIONS: NotificationSettings = {
  enabled: false,
  methods: [],
  webhookUrl: "",
  webhookFormat: "generic",
  telegramChatId: "",
  onNodeDown: true,
  onUpdate: true,
  onCertExpiry: true,
  onDeviceSpike: false,
  onWatchedGeo: false,
  onPhishing: false,
  onSyncOutage: true,
  syncOutageMinutes: 15,
  certExpiryDays: 14,
  spikeBlockedThreshold: 100,
  spikeWindowMins: 10,
};

/// Which network file protocol the scheduled off-box backup speaks. Matches the
/// Rust `BackupProtocol` (lowercase on the wire).
export type BackupProtocol = "smb" | "nfs";

/// The auto-backup configuration and last-run status as the server reports it.
/// The two secrets never leave the box: `hasPassword` / `hasBackupPassword` say
/// whether one is stored. Matches the Rust `BackupSyncView`.
export interface BackupSyncInfo {
  enabled: boolean;
  protocol: BackupProtocol;
  host: string;
  share: string;
  path: string;
  username: string;
  domain: string;
  hasPassword: boolean;
  hasBackupPassword: boolean;
  intervalHours: number;
  keep: number;
  /** When the last scheduled or manual run happened (Unix ms), 0 if never. */
  lastRunMs: number;
  lastOk: boolean;
  lastError: string;
  /** NFS transport in this build (false on arm64 / Raspberry Pi). */
  nfsAvailable: boolean;
}

/// The writable auto-backup settings. An empty (or omitted) `password` /
/// `backupPassword` keeps the stored secret unchanged. Matches the Rust
/// `BackupSyncInput`.
export interface BackupSyncInput {
  enabled: boolean;
  protocol: BackupProtocol;
  host: string;
  share: string;
  path: string;
  username: string;
  password?: string;
  domain: string;
  backupPassword?: string;
  intervalHours: number;
  keep: number;
}

export type QuerySource = "cache" | "upstream" | "local" | "rewrite" | "blocked";

/** How a query reached JustDNS: unencrypted port 53, DoT or DoH. Rows logged
 *  before the field existed carry none. */
export type QueryTransport = "plain" | "dot" | "doh";

/** The DNSSEC verdict recorded for a forwarded query when validation is on:
 *  `secure` (a valid chain of trust), `insecure` (an unsigned zone, correctly
 *  proven), `bogus` (signatures that failed to validate — the answer was refused
 *  with SERVFAIL), or `indeterminate` (no verdict could be reached). Absent when
 *  validation is off or the answer did not come from upstream. Matches the Rust
 *  `DnssecStatus` (snake_case on the wire). */
export type DnssecStatus = "secure" | "insecure" | "bogus" | "indeterminate";

/** Why a query was acted on, as a coarse category for the log's reason tag:
 *  `blocklist` (a name or CNAME-cloak block), `phishing` (a phishing block),
 *  `threat_ip` (a response-IP block) or `warning` (a warn-only phishing hit that
 *  still resolved). Absent on an ordinary resolved query. Matches the Rust
 *  `ReasonCategory` (snake_case on the wire). */
export type ReasonCategory = "blocklist" | "phishing" | "threat_ip" | "warning" | "justgeo";

/** A stage in the resolver's decision pipeline, in the order it runs. Matches
 *  the Rust `TraceStage`. */
export type TraceStage =
  | "name_block"
  | "phishing"
  | "source"
  | "cname_uncloak"
  | "response_ip"
  | "geo_block"
  | "dnssec"
  | "answer";

/** What a stage did: `pass` (ran, let the query through), `hit` (this stage made
 *  the decisive block), `warn` (flagged but let through) or `info` (a neutral
 *  note, like the answer source). Matches the Rust `TraceOutcome`. */
export type TraceOutcome = "pass" | "hit" | "warn" | "info";

/** One stage of the decision trace: which stage, what it did, and an optional
 *  short detail (a resolver name, an imitated brand, a response code). */
export interface TraceStep {
  stage: TraceStage;
  outcome: TraceOutcome;
  detail?: string;
}

/** The decision trace for one query: whether the troubleshooting pause was on
 *  (so the protective stages were skipped) and the ordered stages that ran. */
export interface QueryTrace {
  paused: boolean;
  steps: TraceStep[];
}

export interface QueryRow {
  at_ms: number;
  client: string;
  name: string;
  record_type: number;
  response_code: number;
  source: QuerySource;
  /** How the query came in. Absent on rows logged before this was recorded. */
  transport?: QueryTransport;
  duration_ms: number;
  answers: number;
  /** The IPs the query resolved to, in answer order. Empty for a block, a
   *  NODATA answer, or a non-address record type. */
  addresses: string[];
  /** The device name of the client that asked, when a device matches it. */
  device_name?: string;
  /** Client name from the PTR cache of a forwarding network rule, only when the
   *  device has no own name. Runtime only, not stored. */
  ptrName?: string | null;
  /** The answering resolver; `forward:<rule>` for a forwarded answer. */
  resolver?: string | null;
  /** The DNSSEC verdict, present only when validation recorded one. */
  dnssec?: DnssecStatus;
  /** The phishing verdict, present only when the detector fired on this query. */
  phishing?: PhishingFlag;
  /** The reason tag for the log row, present only when the query was blocked or
   *  warned. The full per-stage trace is fetched on demand via `queryTrace`. */
  reason?: ReasonCategory;
  /** The node this row came from in a high-availability cluster: absent for this
   *  node's own queries, a peer's node id for one pulled over the mesh. */
  origin?: string;
  /** The distinct countries and networks the answer addresses resolve into, from
   *  the offline GeoIP database. Absent when no database is loaded. */
  networks?: GeoInfo[];
  /** Whether one of this row's networks is watched for this client (global, or its
   *  group/device delta). Absent/false when nothing matched. Drives the log
   *  highlight. */
  watched?: boolean;
}

/** One cluster node as the explorer shows it: the stable id, the host a person
 *  recognises it by (empty when it has not advertised an address), and whether
 *  it is the node serving this UI. */
export interface NodeInfo {
  id: string;
  label: string;
  self: boolean;
}

/** The cluster roster resolved to display labels for the query-log explorer. */
export interface NodesResponse {
  selfId: string;
  nodes: NodeInfo[];
}

/** A keyset-pagination cursor into the query history: the `(at_ms, rowid)` of
 *  the last row of a page, handed back so "load older" can continue past it. */
export interface HistoryCursor {
  atMs: number;
  row: number;
}

/** The facet filters for the query-log explorer. All are optional: an empty
 *  filter (with `q` blank and no facets) returns the newest slice of the whole
 *  history. `sources` is OR-combined; a `null` select means "any". `startMs` /
 *  `endMs` are epoch-millisecond bounds, inclusive. */
/** The phishing filter options: any hit, or narrowed to one mode. */
export type PhishingQuery = "any" | "warn" | "block";

/** Options of a query-log download. */
export interface QueryExportOptions {
  minutes: number;
  format: "txt" | "csv" | "jsonl";
  delimiter: "semicolon" | "comma";
  gzip: boolean;
  lang: "de" | "en";
}

/** Was ein Loeschlauf je Node ergeben hat. */
export interface PurgeNodeResult {
  nodeId: string;
  ok: boolean;
  error?: string;
}

export interface PurgeResult {
  cutoffMs: number;
  wholeLog: boolean;
  nodes: PurgeNodeResult[];
}

/** Server limits of a query-log download. */
export const EXPORT_MAX_MINUTES = 1440;
export const EXPORT_MAX_ROWS = 1_000_000;

export interface HistoryFilter {
  sources: QuerySource[];
  /** Match any of these transports (OR); empty matches every transport. */
  transports: QueryTransport[];
  recordType: number | null;
  responseCode: number | null;
  resolver: string | null;
  /** Keep only phishing hits, optionally one mode. `null` applies no constraint. */
  phishing: PhishingQuery | null;
  /** Filter to one named device, by its `target` (address or CIDR range). */
  device: string | null;
  /** Filter to one device group, by its stable `id`. `device` wins if both set. */
  group: string | null;
  /** Keep only rows blocked by this list key. `null` applies no constraint. */
  blockList: string | null;
  /** Domains to hide from results (suffix match). */
  excludeDomains: string[];
  startMs: number | null;
  endMs: number | null;
  q: string;
}

/** A page of history results. `nextBefore` is the cursor for the following
 *  page; it is absent (optional on the wire) when this was the last page. */
export interface HistoryResponse {
  rows: QueryRow[];
  nextBefore?: HistoryCursor;
}

/** The DNSSEC view: the lifetime count of queries in each verdict, and the most
 *  recent validated queries (optionally filtered to a single verdict). */
export interface DnssecResponse {
  secure: number;
  insecure: number;
  bogus: number;
  indeterminate: number;
  recent: QueryRow[];
}

/** Which list a name is on and the rule that matched, or null if on no list. */
export type BlockList = "ads" | "malware" | "custom";

export interface ClassifyResult {
  list: BlockList;
  rule: string;
  /** For a custom block, the exact list that matched (own list or a feed). */
  name?: string;
}

/** Whether a list adds names to the allow set or the block set, warns, or blocks
 *  response IPs. */
export type ListKind = "allow" | "block" | "warn" | "blockip";

/** A subscription to an external feed, with the status of its last fetch. */
export interface Subscription {
  id: string;
  name: string;
  url: string;
  kind: ListKind;
  enabled: boolean;
  /** Set when this feed was switched on as a curated preset. */
  preset?: string;
  lastFetchedMs?: number;
  lastCount?: number;
  lastError?: string;
}

/** One curated catalogue entry, with its live on/off state. */
export interface Preset {
  key: string;
  name: string;
  url: string;
  kind: ListKind;
  description: string;
  falsePositive: string;
  /** False-positive risk on a 1 (negligible) to 5 (high) scale. */
  fpLevel: number;
  /** Coarse grouping for the catalogue filter. */
  category: "ads" | "security" | "privacy" | "bypass" | "nrd" | "allow" | "threatip";
  /** Whether JustDNS marks this as a recommended starting choice (badge in the
   *  catalogue). Optional on the wire: an older server omits it. */
  recommended?: boolean;
  active: boolean;
  enabled: boolean;
}

/** One device's share of the queries a candidate list would newly block, in a
 *  dry-run result. */
export interface SimDevice {
  /** The device's catalogue name, or undefined for an unnamed client. */
  name?: string;
  /** The raw client address, shown when there is no name. */
  client: string;
  /** Queries from this device the candidate would newly block. */
  queries: number;
}

/** One domain a candidate list would newly block, with the rule that caught it. */
export interface SimDomain {
  /** The queried name, without its trailing dot. */
  name: string;
  /** How many times it was looked up in the window. */
  count: number;
  /** The stored rule that matches it — the name itself or a parent domain. */
  rule: string;
}

/** The verdict of a list dry-run: what the candidate would have done to the
 *  recorded window, had it been active, without changing anything. */
export interface SimulateResult {
  /** The window actually measured, in hours (24 or 168). */
  windowHours: number;
  /** Distinct domains on the candidate list. */
  ruleCount: number;
  /** Total queries seen in the window. */
  scannedQueries: number;
  /** Queries that got through and the candidate would newly block. */
  wouldBlockQueries: number;
  /** Distinct domains among those newly blocked. */
  affectedDomains: number;
  /** Distinct devices among those newly blocked. */
  affectedDevices: number;
  /** Whether the scan hit its cap, so the figures are a lower bound. */
  truncated: boolean;
  /** Per-device breakdown, busiest first. */
  perDevice: SimDevice[];
  /** The most-blocked domains, busiest first. */
  topDomains: SimDomain[];
  /** Newly-blocked domains that are on the user's own allow list. */
  collateral: SimDomain[];
}

/** A reusable address object: a short name standing for one or more IP
 *  addresses. A rewrite can point at it instead of repeating the address, and
 *  changing the object updates every rewrite that references it. */
export interface Alias {
  name: string;
  ips: string[];
}

/** A local DNS rewrite: an exact name the resolver answers itself from fixed
 *  IP addresses (v4 → A record, v6 → AAAA) and/or the addresses of the address
 *  objects it references, instead of forwarding it upstream. A disabled rewrite
 *  stays in the list but is not answered locally. */
export interface Rewrite {
  name: string;
  ips: string[];
  /** Names of the address objects this rewrite points at. */
  aliases: string[];
  enabled: boolean;
  /** Linked stored certificate. */
  certId?: string;
  /** Linked JustACME order. */
  acmeOrderId?: string;
}

/** Everything the rewrites view shows in one payload. */
export interface RewritesView {
  rewrites: Rewrite[];
  aliases: Alias[];
}

/** The kind of device a name stands for, shown as an icon. Matches the Rust
 *  `DeviceKind`. */
export type DeviceKind =
  | "phone"
  | "laptop"
  | "desktop"
  | "tablet"
  | "tv"
  | "console"
  | "iot"
  | "server"
  | "printer"
  | "router"
  | "other";

/** The filtering delta a scope (group or device) layers on what it inherits
 *  (global → group → device). Every field is additive except `listsDisabled`,
 *  which switches an inherited list off. List references are the ids from the
 *  catalogue (`ListObject.id`): a feed subscription id, or `ads`/`malware`.
 *  Matches the Rust `PolicyDelta`. */
export interface PolicyDelta {
  /** List ids switched on in addition to what is inherited. */
  listsAdded: string[];
  /** Inherited list ids switched off for this scope. */
  listsDisabled: string[];
  /** Domains this scope always allows (an allow wins over every block). */
  allow: string[];
  /** Domains this scope always blocks. */
  block: string[];
  /** Countries (ISO 3166-1 alpha-2, lower-case) this scope watches — answers that
   *  resolve into one are highlighted in the log and can raise an alert. A pure
   *  read-path marker, never folded into blocking. Optional on the wire (a
   *  `#[serde(default)]` field): an older server omits it. */
  watchCountries?: string[];
  /** Networks (ASN numbers) this scope watches, same markieren/warnen semantics. */
  watchAsns?: number[];
}

/** An empty delta, for a fresh scope. */
export function emptyDelta(): PolicyDelta {
  return { listsAdded: [], listsDisabled: [], allow: [], block: [], watchCountries: [], watchAsns: [] };
}

/** A device's policy as the client holds it while editing: its group (or null
 *  for ungrouped) and its own delta. Sent to the server flattened, matching the
 *  Rust `DevicePolicyInput`. */
export interface DevicePolicy {
  group: string | null;
  delta: PolicyDelta;
}

/** Flatten a `DevicePolicy` into the wire shape the server expects: the group
 *  alongside the delta's own fields. */
function devicePolicyBody(policy: DevicePolicy): Record<string, unknown> {
  return { group: policy.group, ...policy.delta };
}

/** A named group of devices with its own delta. Devices reference it by `id`;
 *  the delta applies between the global default and the device's own delta.
 *  Matches the Rust `Group`. */
export interface Group {
  id: string;
  name: string;
  /** Absent when the group's delta is empty — the server omits an empty delta,
   *  so treat a missing policy as {@link emptyDelta}. */
  policy?: PolicyDelta;
}

/** One switchable block object the policy editor offers: the two built-ins
 *  (`ads`, `malware`) and every block feed. `globalOn` is its state in the
 *  global default, so a scope that neither adds nor disables it inherits this. */
export interface ListObject {
  id: string;
  label: string;
  globalOn: boolean;
}

/** One blockable service from the curated catalogue (a social network, a
 *  streaming service, a messenger …). `id` is the bare machine id used by
 *  `PUT /api/services/{id}` for the global default; `listId` (`svc:<id>`) is the
 *  list-object id to switch on or off per scope through a {@link PolicyDelta}.
 *  `globalOn` is its state in the global default. Matches the Rust `ServiceRow`. */
export interface Service {
  id: string;
  listId: string;
  name: string;
  /** Coarse grouping for the catalogue filter: `social`, `video`, `messaging`,
   *  `gaming` or `music`. */
  category: string;
  globalOn: boolean;
}

/** A named client (device): the address or CIDR range it matches, a display
 *  name, an optional note, a kind, its group and its own policy delta. Matches
 *  the Rust `Device`. */
export interface Device {
  target: string;
  name: string;
  note?: string;
  kind: DeviceKind;
  group?: string;
  policy: PolicyDelta;
}

/** One row of the devices view: a named device or a seen-but-unnamed client,
 *  with its recent footprint. For a named device `target` is its address or
 *  range and `name`/`note`/`kind` describe it; for an unnamed client `target`
 *  is the bare address and `name` is absent. `known` tells the two apart.
 *  `group`/`policy` are present only for named devices. */
export interface ClientRow {
  target: string;
  isRange: boolean;
  name?: string;
  note?: string;
  kind: DeviceKind;
  known: boolean;
  count: number;
  lastSeenMs?: number;
  active: boolean;
  group?: string;
  policy?: PolicyDelta;
}

/** Everything the devices view shows: the device rows, the groups, the list
 *  catalogue the policy editor draws from, and the active-window the rows were
 *  aged by (seconds since last query that still counts as active). */
export interface ClientsView {
  clients: ClientRow[];
  groups: Group[];
  lists: ListObject[];
  /** The blockable-services catalogue, so the device and group editors can
   *  render the service switches alongside the list switches. */
  services: Service[];
  activeWindowSecs: number;
}

/** One device's lookups over the last 24 h: total and blocked. `target` is
 *  the named device's target or the bare address of an unnamed client. */
export interface DeviceShare {
  target: string;
  total: number;
  blocked: number;
}

/** Per-device totals over `[fromMs, toMs)`, all nodes. */
export interface DeviceShareView {
  fromMs: number;
  toMs: number;
  devices: DeviceShare[];
}

/** Blocked lookups of one list in the window. `list` is the subscription id,
 *  `ads`, `malware`, `own` or `svc:<id>`. */
export interface ListHit {
  list: string;
  count: number;
}

export interface ListHitsView {
  fromMs: number;
  toMs: number;
  lists: ListHit[];
}

/** Which scope a schedule applies to. */
export type ScheduleScope = "global" | "group" | "device";

/** The target of a schedule: a scope plus, for a group or device, the id or
 *  client target it points at. The id is absent for the global scope (the server
 *  omits it), so treat it as optional. Matches the Rust `ScheduleTarget`. */
export interface ScheduleTarget {
  scope: ScheduleScope;
  /** Group id or device target. Absent for the global scope. */
  id?: string;
}

/** What a schedule does while its window is open: `pause` blocks everything for
 *  the target (the allow list still wins), `block` layers an extra delta. */
export type ScheduleMode = "pause" | "block";

/** A schedule's effect. `delta` is always present on the wire (empty for a
 *  pause); for a `block` it is the lists/domains to add while the window is open.
 *  Matches the Rust `ScheduleEffect`. */
export interface ScheduleEffect {
  mode: ScheduleMode;
  delta: PolicyDelta;
}

/** A weekday, lowercase, matching the server's JSON. An overnight window lists
 *  the day it *starts* on. */
export type Weekday = "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun";

/** The seven weekdays in display (Monday-first) order. */
export const WEEKDAYS: readonly Weekday[] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/** One schedule: a recurring weekly time window that tightens filtering for a
 *  target. `start`/`end` are `"HH:MM"` local times; `end <= start` means the
 *  window crosses midnight. Matches the Rust `Schedule`. */
export interface Schedule {
  id: string;
  name: string;
  enabled: boolean;
  days: Weekday[];
  start: string;
  end: string;
  target: ScheduleTarget;
  effect: ScheduleEffect;
}

/** Everything needed to create a schedule: a {@link Schedule} without its id,
 *  which the server assigns. Matches the Rust `ScheduleDraft`. */
export type ScheduleDraft = Omit<Schedule, "id">;

/** The schedules view: just the stored schedules. The target catalogue (groups
 *  and devices) comes from {@link ClientsView}. */
export interface SchedulesView {
  schedules: Schedule[];
}

/** One of the user's own allow/block entries: a domain, with an optional
 *  free-text note explaining why it is on the list. The note is metadata only —
 *  it never changes what is resolved. */
export interface ListEntry {
  domain: string;
  note?: string;
  /** Aktiver Eintrag. Ein abgeschalteter bleibt in der Liste stehen, wirkt aber
   *  in keiner Menge mit. */
  enabled: boolean;
  /** Ob der Eintrag heute noch einen Namen ergibt. Ein gespeicherter Eintrag,
   *  den die heutige Normalisierung nicht mehr liest, bleibt stehen und wird
   *  in der Oberfläche als wirkungslos gekennzeichnet. */
  effective?: boolean;
}

/** A named custom list (allow or block) the user created or imported. */
export interface CustomListView {
  id: string;
  name: string;
  description: string;
  author: string;
  kind: ListKind;
  color: string;
  emoji: string;
  entries: ListEntry[];
  entryCount: number;
  activeCount: number;
  enabled: boolean;
  sourceUrl?: string;
}

/** The .justlist export/import format. */
export interface JustListFile {
  justlist: number;
  name: string;
  kind: "allow" | "block";
  description: string;
  author: string;
  color: string;
  emoji: string;
  version: number;
  created: string;
  entries: { domain: string; note?: string; enabled?: boolean }[];
}

/** Everything the "Listen" view shows in one payload. */
export interface ListsView {
  allow: ListEntry[];
  block: ListEntry[];
  subscriptions: Subscription[];
  presets: Preset[];
  customLists: CustomListView[];
  showMigrationNotice: boolean;
  /** Namen der zusammengeführten Freigabemenge: eigene Einträge, aktive
   *  Freigabelisten und Upstream-Server, jeder Name einmal. Nicht die Zahl der
   *  gespeicherten Einträge in `allow`. */
  allowActive: number;
  /** Namen der zusammengeführten Sperrmenge: eigene Einträge und aktive
   *  Blocklisten, jeder Name einmal. Nicht die Zahl der gespeicherten Einträge
   *  in `block`. */
  blockActive: number;
}

/** The outcome of refreshing one feed. `previous` and `durationMs` are extra
 *  diagnostics the server may omit, so both are optional. */
export interface RefreshOutcome {
  id: string;
  count?: number;
  previous?: number;
  durationMs?: number;
  error?: string;
}

export interface RefreshResponse {
  outcomes: RefreshOutcome[];
  lists: ListsView;
}

/** An account role, most to least powerful. Matches the Rust `Role`. "portal"
 *  may only open login-protected JustHome portals, not the dashboard. */
export type Role = "admin" | "editor" | "viewer" | "portal";

/** Whether an admin exists yet and who, if anyone, the caller is logged in as.
 *  `role` is the signed-in user's role, absent when not signed in. */
export interface AuthState {
  configured: boolean;
  authenticated: boolean;
  username: string | null;
  role?: Role;
  /** Whether this node may be edited (it is the primary, or no primary is set).
   *  Absent on an older server, which is treated as writable. */
  isPrimary?: boolean;
  /** Where to manage the cluster — the primary node's URL — shown to a follower. */
  primaryUrl?: string;
}

/** Where a login stands after a step. `authenticated` is done; `mfa` means a
 *  code is needed; `enroll` means MFA must be set up before access. */
export type LoginStatus = "authenticated" | "mfa" | "enroll";

/** What a login step returns. */
export interface LoginResponse {
  username: string;
  status: LoginStatus;
}

/** The one-time material shown while enrolling in MFA: the base32 secret (for
 *  manual entry), the `otpauth://` URI, a ready-to-render QR as SVG, and the
 *  recovery codes. Shown once; only hashes and the secret are kept on the box. */
export interface MfaSetup {
  secret: string;
  otpauthUri: string;
  qrSvg: string;
  recoveryCodes: string[];
}

export interface OidcProviderInfo {
  id: string;
  displayName: string;
}

export interface OidcProviderAdmin {
  id: string;
  displayName: string;
  issuerUrl: string;
  clientId: string;
  clientSecret?: string | null;
  hasSecret?: boolean;
  scopes: string[];
  groupsClaim: string;
  roleMapping?: {
    adminGroups: string[];
    editorGroups: string[];
    viewerGroups: string[];
    defaultRole: string;
  } | null;
  autoCreateUsers: boolean;
  enabled: boolean;
}

/** A freshly minted set of recovery codes, returned when regenerating them. */
export interface RecoveryCodes {
  recoveryCodes: string[];
}

/** The signed-in user's own account summary. `mfaRequired` is true when MFA is
 *  required for them (server-wide or individually), so the UI can tell them it
 *  cannot be turned off. */
export interface AccountInfo {
  username: string;
  role: Role;
  mfaEnabled: boolean;
  mfaRequired: boolean;
  /** Own API tokens; absent on an older server. */
  tokenCount?: number;
}

/** Window event: own account changed (MFA, tokens). */
export const ACCOUNT_CHANGED = "justdns:account-changed";

export function notifyAccountChanged(): void {
  window.dispatchEvent(new Event(ACCOUNT_CHANGED));
}

/** One account in the admin's user list — never any secret. Matches the Rust
 *  `UserInfo`. */
export interface UserInfo {
  username: string;
  role: Role;
  mfaEnabled: boolean;
  mfaRequired: boolean;
  /** API tokens held; absent on an older server. */
  tokens?: number;
  /** Where the account authenticates; absent on an older server (= local). */
  authSource?: AuthSource;
  /** Where the role comes from; absent on an older server (= manual). */
  roleSource?: "manual" | "mapped";
}

/** How an account signs in: a local password or an OIDC provider. */
export type AuthSource =
  | { type: "local" }
  | { type: "oidc"; provider: string; subject: string };

/** An API token without its secret. `lastUsedMs` is per node, kept in memory. */
export interface ApiTokenInfo {
  id: string;
  name: string;
  role: Role;
  /** `jdns_` plus the first characters, to recognise the token. */
  hint: string;
  createdMs: number;
  lastUsedMs?: number;
}

/** A new token: the full secret, shown once. */
export interface CreatedApiToken extends ApiTokenInfo {
  token: string;
}

/** Whether an audited action succeeded or was refused. */
export type AuditOutcome = "success" | "failure";

/** One entry in the security audit log. `target` and `detail` are optional (the
 *  server omits them when absent). Matches the Rust `AuditEntry`. */
export interface AuditEntry {
  time: string;
  actor: string;
  action: string;
  target?: string;
  outcome: AuditOutcome;
  detail?: string;
  ip?: string;
  userAgent?: string;
  nodeId?: string;
}

export interface AuditQuery {
  limit?: number;
  offset?: number;
  actor?: string;
  action?: string;
  outcome?: string;
}

/** A diagnostic-log severity, as the server tags each event. */
export type LogLevel = "error" | "warn" | "info" | "debug" | "trace";

/** One captured diagnostic (`tracing`) event from the system log. `fields` is
 *  omitted by the server when the event carried no structured fields, so treat
 *  it as optional. Matches the Rust `LogRecord`. */
export interface SystemLogRecord {
  time: string;
  level: LogLevel;
  target: string;
  message: string;
  fields?: string;
}

/** The listener states reported by `/api/diag` — whether each DNS front end is
 *  currently serving. */
export interface DiagListeners {
  udp: boolean;
  tcp: boolean;
  dot: boolean;
  doh: boolean;
  ipv6?: boolean;
}

/** The last subscribed-feed refresh: when it last ran and the error from that
 *  run, if any. Both are omitted by the server before the first refresh / on
 *  success, so both are optional. */
export interface DiagFeeds {
  lastRefresh?: string;
  lastError?: string;
}

/** The sizes of the loaded block/allow sets, by origin. */
export interface DiagLists {
  allow: number;
  custom: number;
}

/** One journal event of a feature area (`/api/support/*`). */
export interface JournalEvent {
  atMs: number;
  area: string;
  action: string;
  outcome: "ok" | "info" | "warn" | "fail";
  durationMs?: number;
  detail?: string;
  /** Subject: peer, upstream, portal entry, feed. */
  key?: string;
  count?: number;
  lastMs?: number;
}

/** Events and problems of one area in the last 24 h. */
export interface JournalAreaSummary {
  area: string;
  events: number;
  problems: number;
  lastProblem?: JournalEvent | null;
}

/** `/api/support/status`: current problems and per-area counts. */
export interface SupportStatus {
  problems: JournalEvent[];
  areas: JournalAreaSummary[];
  fileLog: boolean;
  liveness: {
    failing: string[];
    errors: { component: string; error: string }[];
  };
  ha?: { enabled: boolean; peers: number };
  logLevel?: string;
}

/** `/api/support/reproduce`: debug window state. */
export interface ReproduceView {
  active: boolean;
  startedMs?: number;
  untilMs?: number;
  remainingS?: number;
  startedBy?: string;
  level: string;
}

/** Extra parts of a support bundle. */
/** A downloaded support bundle. */
export interface SupportBundle {
  blob: Blob;
  fileName: string;
}

/** The runtime diagnostics snapshot served by `/api/diag` (admin only): the
 *  running version and uptime, which listeners are up, the last feed refresh,
 *  the response-cache size, the loaded list sizes and the active-client count.
 *  Matches the Rust `DiagResponse` (camelCase on the wire). */
export interface DiagInfo {
  version: string;
  uptimeSecs: number;
  listeners: DiagListeners;
  feeds: DiagFeeds;
  cacheEntries: number;
  lists: DiagLists;
  activeClients: number;
  /** The active log verbosity: `normal`, `debug`, `trace`, or `custom` when the
   *  process was started with an explicit `RUST_LOG`. */
  logLevel: string;
}

/** The verbosity presets the System page offers; `custom` is read-only (it only
 *  appears when the operator set `RUST_LOG`). */
export type LogVerbosity = "normal" | "debug" | "trace";

/** The active log verbosity, as reported by `/api/logs/level`. */
export interface LogLevelInfo {
  level: string;
}

/** One domain in a Seitenanalyse capture. Matches the Rust `DomainRow`. */
export interface CaptureDomain {
  name: string;
  /** Offset of the first query from the capture's first query. */
  startMs: number;
  lastMs: number;
  count: number;
  status: "ok" | "cache" | "blocked" | "local";
  stage?: "name" | "phishing" | "cname" | "responseIp";
  list?: string;
  durationMs: number;
  company: string;
  tracker: boolean;
  category?: string;
  country?: string;
  network?: string;
  needed: boolean;
  background: boolean;
  nxdomain: boolean;
}

/** Seitenanalyse state. Matches the Rust `CaptureView`. */
export interface PageCapture {
  state: "idle" | "running" | "done";
  nowMs: number;
  client?: string;
  device?: string;
  startedMs?: number;
  untilMs?: number;
  endedMs?: number;
  firstMs?: number;
  queries: number;
  dropped: number;
  addresses: string[];
  site?: string;
  siteCompany?: string;
  domains: CaptureDomain[];
}

/** Progress the updater sidecar reports during a one-click update. Mirrors the
 *  Rust `UpdateProgress`; every field past `phase` is optional on the wire. */
export interface UpdateProgress {
  /** `checking`, `pulling`, `recreating`, `done`, `failed` or `rolled_back`. */
  phase: string;
  message?: string;
  targetVersion?: string;
  updatedAtMs?: number;
  /** macvlan/ipvlan addresses ("net=ip"), only set when the update changed them. */
  ipBefore?: string;
  ipAfter?: string;
}

/** What `/api/update` reports (admin only): the running and latest versions,
 *  whether an upgrade exists, the changelog, whether the updater sidecar is
 *  present (one-click vs. guided fallback), a pre-filled persistent backup path,
 *  and any in-flight progress. Matches the Rust `UpdateView`; optional fields are
 *  omitted when unset, so they are typed optional. */
/** The release channel a node follows. Stable sees only final releases; beta
 *  also sees pre-release builds. Chosen per node, never synced across the cluster. */
export type UpdateChannel = "stable" | "beta";

export interface RestartJobNode {
  nodeId: string;
  label: string;
  phase: "pending" | "restarting" | "done" | "failed";
  error?: string;
}

export interface RestartJob {
  running: boolean;
  sequential: boolean;
  nodes: RestartJobNode[];
}

export interface RestartInfo {
  pending: string[];
  runtime: string;
  job?: RestartJob;
}

export interface UpdateInfo {
  currentVersion: string;
  latestVersion?: string;
  updateAvailable: boolean;
  releaseNotes?: string;
  releaseNotesDe?: string;
  releaseUrl?: string;
  checkedAtMs?: number;
  error?: string;
  updaterPresent: boolean;
  /** Whether the running sidecar can pull pre-release (`-rc`) builds. False for an
   *  older sidecar, so the beta channel warns before a doomed update. */
  updaterRcCapable: boolean;
  /** Sidecar pflegt sich selbst; false = alter Updater, einmal erneuern. */
  updaterSelfUpdate?: boolean;
  /** Container-ID dieses JustDNS (12 Hex-Zeichen). */
  containerId?: string;
  /** Unraid: kein Updater-Vorschlag. */
  unraid?: boolean;
  defaultBackupPath: string;
  progress?: UpdateProgress;
  channel: UpdateChannel;
  /** GitHub-Limit erreicht: nächster Versuch ab (ms seit Epoch). */
  rateLimitedUntilMs?: number;
  /** Dieser Stand ist zu alt für den direkten Sprung: die geprüfte Zwischenstufe,
   *  die ein Update statt der neuesten Version installiert. */
  nextStep?: string;
  /** Dasselbe für den ganzen Cluster: die niedrigste Stufe, die irgendein Knoten
   *  braucht. Kann von `nextStep` abweichen, wenn ein anderer Knoten älter ist,
   *  und ist das Ziel, das ein Cluster-Update wirklich nimmt. */
  clusterNextStep?: string;
}

/** The lighter `/api/update/status` poll: the running version (so the UI sees
 *  when the new container is up) and the sidecar's progress. */
export interface UpdateStatus {
  currentVersion: string;
  progress?: UpdateProgress;
}

/** One meshed peer as the HA status reports it. Optional fields are omitted by
 *  the server until they are known, so they are typed optional. */
export interface HaPeer {
  url: string;
  addedAtMs: number;
  peerNodeId?: string;
  peerVersion?: string;
  lastSyncMs?: number;
  lastError?: string;
}

/** What `/api/ha/status` reports (admin only). Never carries the sync key —
 *  only whether one is set and whether the environment pins it. Matches the Rust
 *  `HaStatus`. */
export interface HaStatus {
  nodeId: string;
  enabled: boolean;
  keySet: boolean;
  keyFromEnv: boolean;
  version: string;
  intervalSecs: number;
  /** This node's own advertised address, once set (prefilled by the UI). */
  selfUrl?: string;
  /** True once enabled with at least one peer, so the view switches to the node list. */
  paired: boolean;
  /** The meshed peers; listed alongside this node as the cluster roster. */
  peers: HaPeer[];
  /** Count of live (non-tombstone) tracked entities — a cheap health signal. */
  tracked: number;
  /** The primary (managing) node's id, if one is designated. */
  primaryNodeId?: string;
  /** Whether this node is the primary (or no primary is designated). */
  isPrimary: boolean;
  /** The primary node's URL, resolved from the roster, if known. */
  primaryUrl?: string;
  /** VIP info, present when a cluster VIP address is configured. */
  vip?: VipInfo;
}

export interface VipInfo {
  address: string;
  holder?: string;
  state: string;
  eligible: VipEligible[];
}

export interface VipEligible {
  nodeId: string;
  priority: number;
  healthy: boolean;
}

export interface VipStatus {
  enabled: boolean;
  address?: string;
  holder?: string;
  state?: string;
  eligible?: VipEligible[];
  capNetAdmin?: boolean | null;
  dockerBridge?: boolean;
  ownNodeId?: string;
  ownEnabled?: boolean;
  ownPriority?: number;
}

export interface HaUpdaterState {
  present: boolean;
  rc: boolean;
  /** Fehlt bei Nodes vor v0.56.1. */
  selfupdate?: boolean;
  /** Container-ID als Zahl (12 Hex-Zeichen). */
  container?: number;
  unraid?: boolean;
  /** Letztes Lebenszeichen des Sidecars, auch veraltet; fehlt = nie gesehen oder ältere Node. */
  beatMs?: number;
}

/** Container-RAM aus der cgroup (Bytes). */
export interface HealthRam {
  used: number;
  limit?: number;
  peak?: number;
  oomKills: number;
  process?: number;
  /** Sichtbarer RAM (LXC/Host), Maßstab ohne Limit. */
  visible?: number;
}

/** Festplatte unter /data (Bytes). `kind`: volume, bind, root oder layer. */
export interface HealthDisk {
  total: number;
  free: number;
  data?: number;
  kind?: "volume" | "bind" | "root" | "layer";
  source?: string;
  path: string;
}

/** Zustand eines Nodes, wie `/api/cluster/health` ihn meldet. */
export interface NodeHealth {
  name: string;
  runtime: "docker" | "podman" | "lxc" | "host" | string;
  /** Wer den Prozess wieder startet. Leer oder fehlend bei aelteren Nodes. */
  supervisor?: "systemd" | "docker" | "podman" | "none" | string;
  net?: "host" | "bridge" | "own";
  ram?: HealthRam;
  cpuPct?: number;
  disk?: HealthDisk;
  listeners: DiagListeners;
  upstream?: boolean;
  failing?: string[];
  qps?: number;
  activeClients: number;
  cacheEntries: number;
  listEntries: number;
  feedsAt?: string;
  feedsError?: boolean;
  dhcpBlocked?: boolean;
  latest?: string;
  updateAvailable?: boolean;
  channel: string;
}

export interface HealthNode {
  nodeId: string;
  isSelf: boolean;
  role?: "primary" | "follower";
  url?: string;
  version?: string;
  startedMs?: number;
  lastSyncMs?: number;
  failingSinceMs?: number;
  updater?: HaUpdaterState;
  /** Fehlt bei Nodes, die das noch nicht melden. */
  health?: NodeHealth;
}

export interface ClusterHealth {
  haEnabled: boolean;
  nowMs: number;
  nodes: HealthNode[];
}

export interface HaChecksum {
  hash: string;
  count: number;
}

export type HaChecksums = Record<string, HaChecksum>;

/** Live-Werte eines Peers aus dem letzten Abgleich. */
export interface HaPeerLive {
  durationMs?: number;
  clockSkewMs?: number;
  startedMs?: number;
  updater?: HaUpdaterState;
  checksums?: HaChecksums;
  failingSinceMs?: number;
}

export interface HaSlot {
  startMs: number;
  ok: number;
  fail: number;
  maxMs: number;
}

export type HaEventKind =
  | "syncFailed"
  | "syncRestored"
  | "versionChanged"
  | "clockSkew"
  | "nodeAdded"
  | "nodeRemoved"
  | "drillStarted"
  | "drillEnded";

export interface HaEvent {
  atMs: number;
  nodeId: string;
  kind: HaEventKind;
  detail?: string;
  valueMs?: number;
}

export interface HaDeviceRef {
  client: string;
  name?: string;
}

export interface HaDrill {
  nodeId: string;
  startedMs: number;
  untilMs: number;
  stoppedMs?: number;
  active: boolean;
  result?: {
    before: number;
    moved: HaDeviceRef[];
    silent: HaDeviceRef[];
    complete: boolean;
  };
}

export interface HaInsights {
  nowMs: number;
  slotMs: number;
  intervalSecs: number;
  own: {
    nodeId: string;
    version: string;
    startedMs: number;
    updater: HaUpdaterState;
    checksums: HaChecksums;
    drainingUntilMs?: number;
  };
  peers: Record<string, HaPeerLive>;
  slots: Record<string, HaSlot[]>;
  events: HaEvent[];
  drill?: HaDrill;
}

export interface HaCoverageDevice {
  client: string;
  name?: string;
  total: number;
  nodes: Record<string, number>;
}

export interface HaCoverage {
  fromMs: number;
  toMs: number;
  total: number;
  protected: number;
  devices: HaCoverageDevice[];
}

/** A node's own identity fields — the per-node settings that never sync, managed
 *  from the primary. Matches the Rust `NodeConfig`. */
export interface NodeConfig {
  instanceName: string;
  hostname: string;
  dotCertId: string;
  dohCertId: string;
  serverIpv4: string;
  serverIpv6: string;
}

/** The peer handshake result returned by a successful connect. */
export interface HaHello {
  nodeId: string;
  version: string;
}

/** Per-node phase within a cluster-wide update. */
export type ClusterNodePhase =
  | "pending"
  | "checking"
  | "updating"
  | "restarting"
  | "healthy"
  | "skipped"
  | "failed";

/** Overall phase of a cluster-wide update. */
export type ClusterUpdatePhase =
  | "idle"
  | "running"
  | "updatingPrimary"
  | "done"
  | "aborted";

/** One node's row in the cluster-update progress. */
export interface ClusterUpdateNode {
  nodeId: string;
  /** A human label — the node's URL. */
  label: string;
  isPrimary: boolean;
  phase: ClusterNodePhase;
  error?: string;
  /** Known cause: no updater, updater too old for -rc, update failed on the
   *  node, no return in time, back from another address, or the check before
   *  the update found a problem. */
  hint?: "noUpdater" | "updaterNoRc" | "updateFailed" | "timeout" | "addressChanged" | "precheck";
  /** Until when the primary waits for this node to come back. */
  waitUntilMs?: number;
  /** Address the node answers from after the update (`addressChanged`). */
  seenFrom?: string;
}

/** Live progress of a cluster-wide rolling update, matches the Rust `ClusterUpdate`. */
export interface ClusterUpdateState {
  phase: ClusterUpdatePhase;
  target?: string;
  startedAtMs?: number;
  message?: string;
  nodes: ClusterUpdateNode[];
  /** Server time of the answer, for the remaining wait. */
  nowMs?: number;
}

/** Which config wins the first join: `local` (ours) or `peer` (adopt the cluster). */
export type HaPrefer = "local" | "peer";

/** An API call that failed, carrying the HTTP status so callers can branch. */
export class ApiError extends Error {
  constructor(
    public readonly status: number,
    message: string,
    /** Raw response body, when the caller read it. */
    public readonly detail: string = "",
  ) {
    super(message);
    this.name = "ApiError";
  }
}

// A session can expire while the dashboard is open. Any guarded call that comes
// back 401 notifies this handler, so the app can drop back to the login screen
// instead of leaving broken widgets on the page.
let onUnauthorized: (() => void) | null = null;
export function setUnauthorizedHandler(handler: (() => void) | null): void {
  onUnauthorized = handler;
}

function failed(path: string, status: number): ApiError {
  if (status === 401) onUnauthorized?.();
  reportApiFailure(path, status);
  return new ApiError(status, `${path} antwortete mit ${status}`);
}

async function getJson<T>(path: string, signal?: AbortSignal): Promise<T> {
  const response = await fetch(path, { signal });
  if (!response.ok) {
    throw failed(path, response.status);
  }
  return response.json() as Promise<T>;
}

async function putJson<T>(path: string, body: T, signal?: AbortSignal): Promise<T> {
  const response = await fetch(path, {
    method: "PUT",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
    signal,
  });
  if (!response.ok) {
    throw failed(path, response.status);
  }
  return response.json() as Promise<T>;
}

interface SendOptions {
  /** 401 = wrong credential in the body, not an expired session: no bounce to
   *  login, the caller shows the error inline. */
  noAuthBounce?: boolean;
}

/** Send a guarded mutation (POST/PUT/DELETE). A 401 bounces to login like the
 * read calls; other failures carry the server's message so the UI can show it. */
async function sendJson<Res>(
  method: string,
  path: string,
  body?: unknown,
  options?: SendOptions,
): Promise<Res> {
  const response = await fetch(path, {
    method,
    headers: body === undefined ? undefined : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!response.ok) {
    if (response.status === 401 && !options?.noAuthBounce) onUnauthorized?.();
    reportApiFailure(path, response.status);
    const detail = await response.text().catch(() => "");
    throw new ApiError(response.status, detail || `${path} antwortete mit ${response.status}`);
  }
  return (response.status === 204 ? undefined : await response.json()) as Res;
}

/** POST JSON without expecting a 401 to bounce the user (used by the auth
 * endpoints themselves, where a 401 means "wrong password", not "logged out"). */
async function postJson<Res>(path: string, body: unknown): Promise<Res> {
  const response = await fetch(path, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!response.ok) {
    const detail = await response.text().catch(() => "");
    throw new ApiError(response.status, `${path} antwortete mit ${response.status}`, detail);
  }
  // 204 No Content (logout) has no body to parse.
  return (response.status === 204 ? undefined : await response.json()) as Res;
}

export const api = {
  /** JustZone: zones, address objects and shadowed names. */
  justZone: (signal?: AbortSignal) => getJson<ZoneView>("/api/justzone", signal),
  testZoneName: (name: string) =>
    getJson<ZoneTestView>(`/api/justzone/test?name=${encodeURIComponent(name)}`),
  createZone: (zone: Zone) => sendJson<Zone>("POST", "/api/justzone/zones", zone),
  updateZone: (name: string, zone: Zone) =>
    sendJson<Zone>("PUT", `/api/justzone/zones/${encodeURIComponent(name)}`, zone),
  deleteZone: (name: string) => sendJson<void>("DELETE", `/api/justzone/zones/${encodeURIComponent(name)}`),
  /** JustPort: module state, node address and all short names. */
  justPort: (signal?: AbortSignal) => getJson<PortView>("/api/justport", signal),
  justPortStatus: (signal?: AbortSignal) => getJson<PortStatusView>("/api/justport/status", signal),
  createPortEntry: (entry: PortEntry) => sendJson<PortEntry>("POST", "/api/justport/entries", entry),
  updatePortEntry: (name: string, entry: PortEntry) =>
    sendJson<PortEntry>("PUT", `/api/justport/entries/${encodeURIComponent(name)}`, entry),
  /** Server checks only, nothing stored (before ordering a certificate). */
  checkPortEntry: (oldName: string | null, entry: PortEntry) =>
    oldName === null
      ? sendJson<PortEntry>("POST", "/api/justport/entries?check=1", entry)
      : sendJson<PortEntry>("PUT", `/api/justport/entries/${encodeURIComponent(oldName)}?check=1`, entry),
  deletePortEntry: (name: string) =>
    sendJson<void>("DELETE", `/api/justport/entries/${encodeURIComponent(name)}`),
  justPortAccessLog: (limit?: number, host?: string, signal?: AbortSignal) => {
    const p = new URLSearchParams();
    if (limit) p.set("limit", String(limit));
    if (host) p.set("host", host);
    const qs = p.toString();
    return getJson<AccessLogEntry[]>(`/api/justport/access-log${qs ? `?${qs}` : ""}`, signal);
  },
  localCa: (signal?: AbortSignal) => getJson<LocalCaView>("/api/justport/local-ca", signal),
  /** New root (or the first one); every device has to trust it again. */
  rotateLocalCa: () => sendJson<LocalCaView>("POST", "/api/justport/local-ca/rotate", {}),
  /** JustConnect: hosts, folders and credentials the caller may see. */
  connect: (signal?: AbortSignal) => getJson<ConnectView>("/api/connect", signal),
  unlockConnect: (code: string) => sendJson<void>("POST", "/api/connect/unlock", { code }),
  createConnectFolder: (body: { name: string; grants?: ConnectGrant[] }) =>
    sendJson<{ id: string }>("POST", "/api/connect/folders", body),
  updateConnectFolder: (id: string, body: { name: string; grants: ConnectGrant[] }) =>
    sendJson<void>("PUT", `/api/connect/folders/${encodeURIComponent(id)}`, body),
  deleteConnectFolder: (id: string) =>
    sendJson<void>("DELETE", `/api/connect/folders/${encodeURIComponent(id)}`),
  createConnectHost: (body: ConnectHostInput) =>
    sendJson<{ id: string }>("POST", "/api/connect/hosts", body),
  updateConnectHost: (id: string, body: ConnectHostInput) =>
    sendJson<void>("PUT", `/api/connect/hosts/${encodeURIComponent(id)}`, body),
  deleteConnectHost: (id: string) =>
    sendJson<void>("DELETE", `/api/connect/hosts/${encodeURIComponent(id)}`),
  forgetConnectHostKey: (id: string) =>
    sendJson<void>("POST", `/api/connect/hosts/${encodeURIComponent(id)}/forget-key`),
  createConnectCredential: (body: { name: string; private: boolean; secret: ConnectSecretInput }) =>
    sendJson<{ id: string; publicKey: string | null }>("POST", "/api/connect/credentials", body),
  updateConnectCredential: (id: string, body: { name?: string; secret?: ConnectSecretInput }) =>
    sendJson<{ id: string; publicKey: string | null }>(
      "PUT",
      `/api/connect/credentials/${encodeURIComponent(id)}`,
      body,
    ),
  deleteConnectCredential: (id: string) =>
    sendJson<void>("DELETE", `/api/connect/credentials/${encodeURIComponent(id)}`),
  connectSuggestions: () =>
    getJson<{ suggestions: ConnectSuggestion[] }>("/api/connect/suggestions"),
  /** Saved hosts by id. */
  probeConnectHosts: (hosts: string[]) =>
    sendJson<{ results: Record<string, ConnectReach> }>("POST", "/api/connect/probe", { hosts }),
  /** A free target; only with a port the user gave. */
  probeConnectTarget: (address: string, port: number) =>
    sendJson<{ state: ConnectReach }>("POST", "/api/connect/probe", { address, port }),
  /** One-time ticket for `/api/connect/ws`. 428 = TOTP code needed. */
  openConnectSession: (body: { host: string; cols: number; rows: number; code?: string }) =>
    sendJson<{ ticket: string }>("POST", "/api/connect/sessions", body, { noAuthBounce: true }),
  listConnectScripts: () =>
    getJson<{ scripts: ConnectScript[] }>("/api/connect/scripts"),
  createConnectScript: (body: ConnectScriptInput) =>
    sendJson<{ id: string }>("POST", "/api/connect/scripts", body),
  updateConnectScript: (id: string, body: ConnectScriptInput) =>
    sendJson<void>("PUT", `/api/connect/scripts/${encodeURIComponent(id)}`, body),
  deleteConnectScript: (id: string) =>
    sendJson<void>("DELETE", `/api/connect/scripts/${encodeURIComponent(id)}`),
  runConnectScript: (id: string, body: { hosts: string[]; parameters?: Record<string, string> }) =>
    sendJson<ConnectScriptRun>("POST", `/api/connect/scripts/${encodeURIComponent(id)}/run`, body),
  sftpList: async (hostId: string, path: string): Promise<import("../pages/ConnectFiles").SftpEntry[]> => {
    const url = `/api/connect/hosts/${encodeURIComponent(hostId)}/files?path=${encodeURIComponent(path)}`;
    return getJson(url);
  },
  sftpDownload: async (hostId: string, path: string): Promise<Blob> => {
    const url = `/api/connect/hosts/${encodeURIComponent(hostId)}/files/download?path=${encodeURIComponent(path)}`;
    const res = await fetch(url);
    if (!res.ok) {
      const detail = await res.text().catch(() => "");
      throw new ApiError(res.status, detail || `${url} antwortete mit ${res.status}`);
    }
    return res.blob();
  },
  sftpUpload: async (hostId: string, dir: string, file: File): Promise<void> => {
    const url = `/api/connect/hosts/${encodeURIComponent(hostId)}/files/upload?path=${encodeURIComponent(dir)}`;
    const form = new FormData();
    form.append("file", file);
    const res = await fetch(url, { method: "POST", body: form });
    if (!res.ok) {
      const detail = await res.text().catch(() => "");
      throw new ApiError(res.status, detail || `${url} antwortete mit ${res.status}`);
    }
  },
  sftpDelete: (hostId: string, path: string, isDir: boolean) =>
    sendJson<void>("POST", `/api/connect/hosts/${encodeURIComponent(hostId)}/files/delete`, { path, is_dir: isDir }),
  sftpRename: (hostId: string, from: string, to: string) =>
    sendJson<void>("POST", `/api/connect/hosts/${encodeURIComponent(hostId)}/files/rename`, { from, to }),
  sftpMkdir: (hostId: string, path: string) =>
    sendJson<void>("POST", `/api/connect/hosts/${encodeURIComponent(hostId)}/files/mkdir`, { path }),
  /** Stream live output from a script run via SSE. */
  runConnectScriptStream(
    id: string,
    body: { hosts: string[]; parameters?: Record<string, string> },
    onEvent: (event: ConnectStreamEvent) => void,
    signal?: AbortSignal,
  ): Promise<void> {
    return fetch(`/api/connect/scripts/${encodeURIComponent(id)}/run/stream`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
      signal,
    }).then(async (res) => {
      if (!res.ok) throw new Error(await res.text());
      const reader = res.body!.getReader();
      const decoder = new TextDecoder();
      let buf = "";
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        buf += decoder.decode(value, { stream: true });
        const lines = buf.split("\n");
        buf = lines.pop()!;
        for (const line of lines) {
          if (line.startsWith("data: ")) {
            try {
              onEvent(JSON.parse(line.slice(6)));
            } catch {}
          }
        }
      }
    });
  },
  getConnectScriptRuns: (id: string) =>
    getJson<ConnectScriptRun[]>(`/api/connect/scripts/${encodeURIComponent(id)}/runs`),
  getConnectScriptRun: (scriptId: string, runId: string) =>
    getJson<ConnectScriptRun>(
      `/api/connect/scripts/${encodeURIComponent(scriptId)}/runs/${encodeURIComponent(runId)}`,
    ),
  /** JustHome: availability, the detected server address and all portals. */
  home: (signal?: AbortSignal) => getJson<HomeView>("/api/home", signal),
  createHomePortal: (portal: Omit<HomePortal, "id">) =>
    sendJson<HomePortal>("POST", "/api/home/portals", portal),
  updateHomePortal: (portal: HomePortal) =>
    sendJson<HomePortal>("PUT", `/api/home/portals/${encodeURIComponent(portal.id)}`, portal),
  deleteHomePortal: (id: string) =>
    sendJson<void>("DELETE", `/api/home/portals/${encodeURIComponent(id)}`),
  homeStatus: (signal?: AbortSignal) => getJson<HomeStatusView>("/api/home/status", signal),
  homeIcons: (signal?: AbortSignal) => getJson<HomeSymbol[]>("/api/home/icons", signal),
  homeSuggestions: (signal?: AbortSignal) =>
    getJson<HomeSuggestion[]>("/api/home/suggestions", signal),
  /** Conditional Forwarding: module state and all rules. */
  forwarding: (signal?: AbortSignal) => getJson<ForwardingView>("/api/forwarding", signal),
  createForwardRule: (rule: ForwardRuleDraft) =>
    sendJson<ForwardRule>("POST", "/api/forwarding/rules", rule),
  updateForwardRule: (rule: ForwardRule) =>
    sendJson<ForwardRule>("PUT", `/api/forwarding/rules/${encodeURIComponent(rule.id)}`, rule),
  deleteForwardRule: (id: string) =>
    sendJson<void>("DELETE", `/api/forwarding/rules/${encodeURIComponent(id)}`),
  forwardTemplates: (signal?: AbortSignal) =>
    getJson<ForwardTemplate[]>("/api/forwarding/templates", signal),
  /** Test a rule (saved or not) against an example name. Rate-limited. */
  testForwardRule: (
    rule: ForwardRuleDraft & { id?: string },
    name: string,
    recordType?: ForwardTestType,
  ) =>
    sendJson<ForwardTestResult>("POST", "/api/forwarding/test", {
      rule,
      name,
      ...(recordType ? { recordType } : {}),
    }),
  stats: (signal?: AbortSignal) => getJson<Stats>("/api/stats", signal),
  statsDay: (signal?: AbortSignal) => getJson<DayStats>("/api/stats/day", signal),
  /** Slot grid for a time window. Without from/to: last 24 h, 15 min slots. */
  statsClock: (node = "all", signal?: AbortSignal, from?: number, to?: number) => {
    const p = new URLSearchParams({ node });
    if (from != null) p.set("from", String(from));
    if (to != null) p.set("to", String(to));
    return getJson<ClockStats>(`/api/stats/clock?${p}`, signal);
  },
  /** Totals and top lists over `[from, to)`, at most 24 h. */
  statsRange: (from: number, to: number, node = "all", signal?: AbortSignal) =>
    getJson<RangeStats>(
      `/api/stats/range?from=${from}&to=${to}&node=${encodeURIComponent(node)}`,
      signal,
    ),
  /** Aktive Geraete und Median ueber `[from, to)`, bis 31 Tage. */
  statsWindowFigures: (from: number, to: number, node = "all", signal?: AbortSignal) =>
    getJson<WindowFigures>(
      `/api/stats/window-figures?from=${from}&to=${to}&node=${encodeURIComponent(node)}`,
      signal,
    ),
  queryTypes: (from: number, to: number, node = "all", signal?: AbortSignal) =>
    getJson<TypeCountEntry[]>(
      `/api/stats/query-types?from=${from}&to=${to}&node=${encodeURIComponent(node)}`,
      signal,
    ),
  blockReasons: (from: number, to: number, node = "all", signal?: AbortSignal) =>
    getJson<ReasonCountEntry[]>(
      `/api/stats/block-reasons?from=${from}&to=${to}&node=${encodeURIComponent(node)}`,
      signal,
    ),
  /** Zustand je Knoten (Admin). */
  clusterHealth: (signal?: AbortSignal) => getJson<ClusterHealth>("/api/cluster/health", signal),
  /** Per-node figures of the cluster over `[from, to)`, default last 24 h. */
  clusterStats: (from?: number, to?: number, signal?: AbortSignal) => {
    const params = new URLSearchParams();
    if (from != null) params.set("from", String(from));
    if (to != null) params.set("to", String(to));
    const qs = params.toString();
    return getJson<ClusterStats>(`/api/cluster/stats${qs ? `?${qs}` : ""}`, signal);
  },
  activity: (signal?: AbortSignal) => getJson<ActivityBucket[]>("/api/activity", signal),
  /** The domains a single client looked up most over the last 24 hours, most
   *  lookups first. A never-seen client yields an empty list. */
  topDomains: (client: string, limit = 10, signal?: AbortSignal) => {
    const params = new URLSearchParams({ client, limit: String(limit) });
    return getJson<DomainCount[]>(`/api/stats/top-domains?${params}`, signal);
  },
  /** The upstream resolvers that answered over the last 24 hours, busiest first,
   *  each with its handling-time figures. Empty on a cache-only instance. */
  resolverStats: (signal?: AbortSignal) =>
    getJson<ResolverStat[]>("/api/stats/resolvers", signal),
  /** The privacy dashboard: each device's DNS lookups attributed to the companies
   *  behind the names, over the window (`day`/`week`/`month`), with network-wide
   *  totals, the companies contacted most, and a per-device breakdown. */
  privacyTrackers: (window: TrackerWindow = "day", signal?: AbortSignal) =>
    getJson<TrackerReport>(`/api/privacy/trackers?window=${window}`, signal),
  /** Block a whole company (every domain the catalogue attributes to it) or a
   *  single domain, straight from the privacy dashboard. With `client` the block
   *  applies to that one device's own policy instead of the global list.
   *  Editor-gated and idempotent; returns how many entries were newly added. */
  privacyBlock: (
    target:
      | { org: string; client?: string }
      | { domain: string; note?: string; client?: string },
  ) => sendJson<{ added: number }>("POST", "/api/privacy/block", target),
  /** Where the network's answers resolve to over the window (`day`/`week`/`month`):
   *  network-wide destinations and a per-device breakdown, grouped by the country
   *  and ASN each answer address lands in. Rejects with a 404 `ApiError` when no
   *  GeoIP database is loaded, so the caller can hide the section. */
  privacyNetworks: (window: TrackerWindow = "day", signal?: AbortSignal) =>
    getJson<NetworkReport>(`/api/privacy/networks?window=${window}`, signal),
  /** The surveillance graph snapshot (Privacy module). Computed in the background
   *  while the module is on; an empty graph until the first snapshot lands. */
  privacyGraph: (signal?: AbortSignal) =>
    getJson<SurveillanceGraph>("/api/privacy/graph", signal),
  /** The chaff status and its own recent decoy log (Privacy module). */
  privacyChaff: (signal?: AbortSignal) =>
    getJson<ChaffStatus>("/api/privacy/chaff", signal),
  /** The live query feed (the hot ring), newest first. `country` (ISO 3166-1
   *  alpha-2) and `asn` narrow it to answers resolving into that country or
   *  network; both need a GeoIP database loaded. */
  queries: (
    limit = 50,
    query = "",
    signal?: AbortSignal,
    geo?: { country?: string; asn?: number },
  ) => {
    const params = new URLSearchParams({ limit: String(limit) });
    if (query.trim()) params.set("q", query.trim());
    if (geo?.country) params.set("country", geo.country);
    if (geo?.asn != null) params.set("asn", String(geo.asn));
    return getJson<QueryRow[]>(`/api/queries?${params}`, signal);
  },
  /** The decision trace for one log entry, read from the durable log on demand
   *  when its detail opens. Identified by the row's time, client, name and
   *  record type. `null` when the row has no stored trace (an older row) or no
   *  row matches. */
  queryTrace: (
    row: { at_ms: number; client: string; name: string; record_type: number },
    signal?: AbortSignal,
  ) => {
    const params = new URLSearchParams({
      atMs: String(row.at_ms),
      client: row.client,
      name: row.name,
      recordType: String(row.record_type),
    });
    return getJson<QueryTrace | null>(`/api/queries/trace?${params}`, signal);
  },
  /** A filtered, paginated page of the **full durable history** (DuckDB), newest
   *  first — the explorer behind `/protokoll`, able to page back past the live
   *  ring. Pass `before` (a previous page's `nextBefore`) to continue. */
  queriesHistory: (
    filter: HistoryFilter,
    before: HistoryCursor | null = null,
    limit = 100,
    signal?: AbortSignal,
  ) => {
    const params = new URLSearchParams({ limit: String(limit) });
    if (before) {
      params.set("beforeMs", String(before.atMs));
      params.set("beforeRow", String(before.row));
    }
    if (filter.sources.length > 0) params.set("source", filter.sources.join(","));
    if (filter.transports.length > 0) params.set("transport", filter.transports.join(","));
    if (filter.recordType != null) params.set("recordType", String(filter.recordType));
    if (filter.responseCode != null) params.set("responseCode", String(filter.responseCode));
    if (filter.resolver) params.set("resolver", filter.resolver);
    if (filter.device) params.set("device", filter.device);
    if (filter.group) params.set("group", filter.group);
    if (filter.startMs != null) params.set("startMs", String(filter.startMs));
    if (filter.endMs != null) params.set("endMs", String(filter.endMs));
    if (filter.q.trim()) params.set("q", filter.q.trim());
    if (filter.phishing) params.set("phishing", filter.phishing);
    if (filter.blockList) params.set("blockList", filter.blockList);
    if (filter.excludeDomains.length > 0) params.set("excludeDomains", filter.excludeDomains.join(","));
    return getJson<HistoryResponse>(`/api/queries/history?${params}`, signal);
  },
  /** Clear the query log cluster-wide. `keepDays` 0 clears the whole log; a
   *  higher value keeps that many days. Only the primary node accepts this. */
  purgeQueries: (keepDays: number) =>
    postJson<PurgeResult>("/api/queries/purge", { keepDays }),
  /** URL of the query-log download for the last `minutes`. A plain GET the
   *  browser saves itself, streamed by the server. */
  queriesExportUrl: (options: QueryExportOptions, filter: HistoryFilter | null) => {
    const params = new URLSearchParams({
      minutes: String(options.minutes),
      format: options.format,
      lang: options.lang,
    });
    if (options.format === "csv") params.set("delimiter", options.delimiter);
    if (options.gzip) params.set("gzip", "true");
    if (filter) {
      if (filter.sources.length > 0) params.set("source", filter.sources.join(","));
      if (filter.transports.length > 0) params.set("transport", filter.transports.join(","));
      if (filter.recordType != null) params.set("recordType", String(filter.recordType));
      if (filter.responseCode != null) params.set("responseCode", String(filter.responseCode));
      if (filter.resolver) params.set("resolver", filter.resolver);
      if (filter.device) params.set("device", filter.device);
      if (filter.group) params.set("group", filter.group);
      if (filter.q.trim()) params.set("q", filter.q.trim());
      if (filter.phishing) params.set("phishing", filter.phishing);
      if (filter.blockList) params.set("blockList", filter.blockList);
      if (filter.excludeDomains.length > 0) params.set("excludeDomains", filter.excludeDomains.join(","));
    }
    return `/api/queries/export?${params}`;
  },
  /** The cluster roster resolved to display labels, so the explorer can show
   *  which server answered a query by its hostname instead of a node-id prefix.
   *  Readable by any signed-in user, like `/api/queries` itself. */
  nodes: (signal?: AbortSignal) => getJson<NodesResponse>("/api/nodes", signal),
  /** The DNSSEC verdict counts and the most recent validated queries. Pass a
   *  `status` to filter the recent list to a single verdict. */
  dnssec: (status?: DnssecStatus, limit = 50, signal?: AbortSignal) => {
    const params = new URLSearchParams({ limit: String(limit) });
    if (status) params.set("status", status);
    return getJson<DnssecResponse>(`/api/dnssec?${params}`, signal);
  },
  /** The shipped phishing brand catalogue, grouped-ready, so the Phishing page can
   *  render the built-in brands and let the user switch individual ones off. */
  phishingBrands: (signal?: AbortSignal) =>
    getJson<PhishingBrand[]>("/api/phishing/brands", signal),
  settings: (signal?: AbortSignal) => getJson<ServerSettings>("/api/settings", signal),
  saveSettings: (settings: ServerSettings, signal?: AbortSignal) =>
    putJson<ServerSettings>("/api/settings", settings, signal),
  /** Read-modify-write: fetch the full current settings, apply `change`, PUT
   *  the whole object back. Keeps fields edited elsewhere in the meantime. */
  patchSettings: async (change: (current: ServerSettings) => ServerSettings) => {
    const current = await getJson<ServerSettings>("/api/settings");
    return putJson<ServerSettings>("/api/settings", change(current));
  },
  /** Send a test notification through the saved webhook so the operator can
   *  confirm the channel works. Resolves on 204; the ApiError detail carries
   *  the delivery error (bad URL, HTTP status from the webhook) on failure.
   *  Save the settings first — the server uses the stored config, not the form. */
  /** Send a test through one method, or through every method when no id is
   *  given. Uses the saved configuration, so unsaved edits must be saved first. */
  notificationsTest: (methodId?: string) =>
    sendJson<NotificationTestResult[]>("POST", "/api/notifications/test", {
      methodId: methodId ?? "",
    }),

  /** The provider table the mail method fills its server fields from. */
  mailProviders: () => getJson<MailProviderInfo[]>("/api/notifications/mail/providers"),

  // --- Scheduled reports (admin only) ---
  /** The generated reports, newest window first, as compact index rows. */
  reports: (signal?: AbortSignal) => getJson<ReportListItem[]>("/api/reports", signal),
  /** One full report (headline numbers plus the three top-tables). */
  report: (id: string, signal?: AbortSignal) =>
    getJson<Report>(`/api/reports/${encodeURIComponent(id)}`, signal),
  /** Generate a report now for the last full day or week, without waiting for
   *  the schedule. Returns the stored report. */
  runReport: (period: ReportPeriod) =>
    sendJson<Report>("POST", `/api/reports/run?period=${period}`),
  /** Download a report as a printable HTML document or as CSV of its top-lists.
   *  Returns a Blob the caller saves to a file. */
  downloadReport: async (id: string, format: "html" | "csv", lang: string): Promise<Blob> => {
    const url = `/api/reports/${encodeURIComponent(id)}/download?format=${format}&lang=${lang}`;
    const response = await fetch(url);
    if (!response.ok) {
      throw failed(url, response.status);
    }
    return response.blob();
  },

  classify: (name: string, signal?: AbortSignal) => {
    const params = new URLSearchParams({ name });
    return getJson<ClassifyResult | null>(`/api/classify?${params}`, signal);
  },
  lists: (signal?: AbortSignal) => getJson<ListsView>("/api/lists", signal),
  /** Add an allow entry, optionally with a note. Re-adding an existing domain
   *  keeps it and only sets the note when one is given. */
  addAllow: (domain: string, note?: string) =>
    sendJson<ListsView>("POST", "/api/lists/allow", { domain, note }),
  removeAllow: (domain: string) => sendJson<ListsView>("DELETE", "/api/lists/allow", { domain }),
  /** Set (or, with an empty string, clear) the note on an existing allow entry. */
  setAllowNote: (domain: string, note: string) =>
    sendJson<ListsView>("PUT", "/api/lists/allow", { domain, note }),
  /** Switch an existing allow entry on or off; a switched-off entry stays
   *  listed but is out of the live allow set. */
  setAllowEnabled: (domain: string, enabled: boolean) =>
    sendJson<ListsView>("PUT", "/api/lists/allow/enabled", { domain, enabled }),
  addBlock: (domain: string, note?: string) =>
    sendJson<ListsView>("POST", "/api/lists/block", { domain, note }),
  removeBlock: (domain: string) => sendJson<ListsView>("DELETE", "/api/lists/block", { domain }),
  /** Set (or, with an empty string, clear) the note on an existing block entry. */
  setBlockNote: (domain: string, note: string) =>
    sendJson<ListsView>("PUT", "/api/lists/block", { domain, note }),
  /** Switch an existing block entry on or off. */
  setBlockEnabled: (domain: string, enabled: boolean) =>
    sendJson<ListsView>("PUT", "/api/lists/block/enabled", { domain, enabled }),
  addSubscription: (name: string, url: string, kind: ListKind) =>
    sendJson<ListsView>("POST", "/api/lists/subscriptions", { name, url, kind }),
  setSubscriptionEnabled: (id: string, enabled: boolean) =>
    sendJson<ListsView>("PUT", `/api/lists/subscriptions/${encodeURIComponent(id)}`, { enabled }),
  updateSubscription: (id: string, name: string, url: string, kind: ListKind) =>
    sendJson<ListsView>("PATCH", `/api/lists/subscriptions/${encodeURIComponent(id)}`, { name, url, kind }),
  removeSubscription: (id: string) =>
    sendJson<ListsView>("DELETE", `/api/lists/subscriptions/${encodeURIComponent(id)}`),
  setPreset: (key: string, on: boolean) =>
    sendJson<ListsView>("PUT", `/api/lists/presets/${encodeURIComponent(key)}`, { on }),
  refreshLists: () => sendJson<RefreshResponse>("POST", "/api/lists/refresh"),
  createCustomList: (name: string, kind: ListKind, description: string, author: string, color: string, emoji: string) =>
    sendJson<ListsView>("POST", "/api/lists/custom", { name, kind, description, author, color, emoji }),
  updateCustomList: (id: string, name: string, description: string, author: string, color: string, emoji: string) =>
    sendJson<ListsView>("PUT", `/api/lists/custom/${encodeURIComponent(id)}`, { name, description, author, color, emoji }),
  deleteCustomList: (id: string) =>
    sendJson<ListsView>("DELETE", `/api/lists/custom/${encodeURIComponent(id)}`),
  setCustomListEnabled: (id: string, enabled: boolean) =>
    sendJson<ListsView>("PUT", `/api/lists/custom/${encodeURIComponent(id)}/enabled`, { enabled }),
  addCustomListEntry: (id: string, domain: string, note?: string) =>
    sendJson<ListsView>("POST", `/api/lists/custom/${encodeURIComponent(id)}/entry`, { domain, note }),
  removeCustomListEntry: (id: string, domain: string) =>
    sendJson<ListsView>("DELETE", `/api/lists/custom/${encodeURIComponent(id)}/entry`, { domain }),
  setCustomListEntryEnabled: (id: string, domain: string, enabled: boolean) =>
    sendJson<ListsView>("PUT", `/api/lists/custom/${encodeURIComponent(id)}/entry/enabled`, { domain, enabled }),
  setCustomListEntryNote: (id: string, domain: string, note: string) =>
    sendJson<ListsView>("PUT", `/api/lists/custom/${encodeURIComponent(id)}/entry/note`, { domain, note }),
  exportCustomList: (id: string) =>
    getJson<JustListFile>(`/api/lists/custom/${encodeURIComponent(id)}/export`),
  importCustomList: (file: JustListFile, sourceUrl?: string) =>
    sendJson<ListsView>("POST", "/api/lists/custom/import", { file, source_url: sourceUrl }),
  subscribeCustomList: (url: string) =>
    sendJson<ListsView>("POST", "/api/lists/custom/subscribe", { url }),
  dismissMigrationNotice: () =>
    sendJson<ListsView>("POST", "/api/lists/migration/dismiss"),
  refreshCustomList: (id: string) =>
    sendJson<{ result: { count?: number; error?: string }; lists: ListsView }>("POST", `/api/lists/custom/${encodeURIComponent(id)}/refresh`),
  /** Blocked lookups per list. Without from/to: last 24 h (cached 60 s). */
  listHits: (signal?: AbortSignal, from?: number, to?: number) => {
    const p = new URLSearchParams();
    if (from != null) p.set("from", String(from));
    if (to != null) p.set("to", String(to));
    const qs = p.toString();
    return getJson<ListHitsView>(`/api/lists/hits${qs ? `?${qs}` : ""}`, signal);
  },
  /** Measure a catalogue preset or an existing subscription against the recorded
   *  query log, without activating it. `kind` is "preset" or "subscription",
   *  `key` the preset key or subscription id, `windowHours` 24 or 168. */
  simulateList: (kind: "preset" | "subscription", key: string, windowHours: number) =>
    sendJson<SimulateResult>("POST", "/api/lists/simulate", { kind, key, windowHours }),
  /** The blockable-services catalogue, each entry marked with its global state. */
  services: (signal?: AbortSignal) => getJson<Service[]>("/api/services", signal),
  /** Switch a service into or out of the global default (Admin only). Returns
   *  the fresh catalogue. */
  setService: (id: string, on: boolean) =>
    sendJson<Service[]>("PUT", `/api/services/${encodeURIComponent(id)}`, { on }),
  rewrites: (signal?: AbortSignal) => getJson<RewritesView>("/api/rewrites", signal),
  /** Add one or more names that share the same addresses and/or objects. */
  setRewrites: (names: string[], ips: string[], aliases: string[], cert?: CertLink) =>
    sendJson<RewritesView>("POST", "/api/rewrites", { names, ips, aliases, cert }),
  /** Rename a rewrite and replace its addresses and object references, keeping
   *  its enabled state. */
  editRewrite: (oldName: string, name: string, ips: string[], aliases: string[], cert?: CertLink) =>
    sendJson<RewritesView>("PUT", "/api/rewrites", { oldName, name, ips, aliases, cert }),
  /** Switch a rewrite on or off. */
  setRewriteEnabled: (name: string, enabled: boolean) =>
    sendJson<RewritesView>("PUT", "/api/rewrites/enabled", { name, enabled }),
  removeRewrite: (name: string) =>
    sendJson<RewritesView>("DELETE", "/api/rewrites", { name }),
  /** Add an address object, or replace the addresses of one that exists. */
  setAlias: (name: string, ips: string[]) =>
    sendJson<RewritesView>("POST", "/api/aliases", { name, ips }),
  /** Rename an address object and replace its addresses; references follow. */
  editAlias: (oldName: string, name: string, ips: string[]) =>
    sendJson<RewritesView>("PUT", "/api/aliases", { oldName, name, ips }),
  /** Remove an address object (refused while a rewrite still references it). */
  removeAlias: (name: string) =>
    sendJson<RewritesView>("DELETE", "/api/aliases", { name }),
  /** The devices view: named devices plus recently seen unnamed clients, the
   *  groups and the list catalogue the policy editor draws from. */
  clients: (signal?: AbortSignal) => getJson<ClientsView>("/api/clients", signal),
  /** Total and blocked lookups per device over the last 24 h (cached 30 s). */
  clientsShare: (signal?: AbortSignal) => getJson<DeviceShareView>("/api/clients/share", signal),
  /** Allow `domain` only for the device behind `client`. An unnamed address
   *  gets a device of its own. Editor-gated; `added` is false on a re-allow. */
  allowForClient: (client: string, domain: string) =>
    sendJson<{ target: string; added: boolean }>("POST", "/api/clients/allow", { client, domain }),
  /** Freigabe eines Geräts (`target`) oder einer Gruppe (Id) entfernen. */
  removeScopedAllow: (scope: "device" | "group", key: string, domain: string) =>
    sendJson<void>(
      "DELETE",
      "/api/clients/allow",
      scope === "device" ? { target: key, domain } : { group: key, domain },
    ),
  /** Add a device, or replace the name/note/kind of one with the same target.
   *  When `policy` is given, the device's group and delta are applied too. */
  setClient: (
    target: string,
    name: string,
    kind: DeviceKind,
    note?: string,
    policy?: DevicePolicy,
  ) =>
    sendJson<ClientsView>("POST", "/api/clients", {
      target,
      name,
      kind,
      note,
      policy: policy && devicePolicyBody(policy),
    }),
  /** Re-point a device at a new target and replace its name/note/kind. When
   *  `policy` is given, the device's group and delta are applied too. */
  editClient: (
    oldTarget: string,
    target: string,
    name: string,
    kind: DeviceKind,
    note?: string,
    policy?: DevicePolicy,
  ) =>
    sendJson<ClientsView>("PUT", "/api/clients", {
      oldTarget,
      target,
      name,
      kind,
      note,
      policy: policy && devicePolicyBody(policy),
    }),
  /** Remove a device by its target. */
  removeClient: (target: string) =>
    sendJson<ClientsView>("DELETE", "/api/clients", { target }),
  /** Create a group with a name and delta. */
  addGroup: (name: string, policy: PolicyDelta) =>
    sendJson<ClientsView>("POST", "/api/groups", { name, ...policy }),
  /** Rename a group and replace its delta, keyed by its id. */
  editGroup: (id: string, name: string, policy: PolicyDelta) =>
    sendJson<ClientsView>("PUT", "/api/groups", { id, name, ...policy }),
  /** Delete a group; its devices become ungrouped. */
  removeGroup: (id: string) => sendJson<ClientsView>("DELETE", "/api/groups", { id }),
  /** Every schedule, in the order the store keeps them. */
  schedules: (signal?: AbortSignal) => getJson<SchedulesView>("/api/schedules", signal),
  /** Create a schedule from a draft; the server assigns its id. */
  addSchedule: (draft: ScheduleDraft) =>
    sendJson<SchedulesView>("POST", "/api/schedules", draft),
  /** Replace a schedule, keyed by its id. */
  editSchedule: (schedule: Schedule) =>
    sendJson<SchedulesView>("PUT", "/api/schedules", schedule),
  /** Delete a schedule by its id. */
  removeSchedule: (id: string) => sendJson<SchedulesView>("DELETE", "/api/schedules", { id }),
  /** Drop every entry in the DNS response cache. */
  clearCache: () => sendJson<void>("POST", "/api/cache/clear"),
  /** The troubleshooting blocking-pause state: the deadline in Unix milliseconds
   *  while all blocking is paused, or null when protection is active. */
  blockingState: (signal?: AbortSignal) =>
    getJson<BlockingState>("/api/blocking/pause", signal),
  /** Pause all blocking (lists, phishing, NRD and CNAME uncloaking) for `seconds`.
   *  Admin only; the span is capped at 24 hours and expires on its own. */
  pauseBlocking: (seconds: number) =>
    sendJson<BlockingState>("POST", "/api/blocking/pause", { seconds }),
  /** Clear a blocking pause at once, so protection resumes. Admin only. */
  resumeBlocking: () => sendJson<BlockingState>("POST", "/api/blocking/resume"),
  /** Download the full configuration backup (settings, lists and rewrites) as a
   *  Blob the caller saves to a file. The file is encrypted with `password`, so
   *  it is never readable in the clear; the password is mandatory. */
  downloadBackup: async (password: string): Promise<Blob> => {
    const response = await fetch("/api/backup", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ password }),
    });
    if (!response.ok) {
      throw failed("/api/backup", response.status);
    }
    return response.blob();
  },
  /** Restore an encrypted backup file, replacing the current settings, lists and
   *  rewrites. `file` is the raw file bytes base64-encoded; `password` is the one
   *  it was downloaded with (legacy plaintext backups need no password). The
   *  server refuses a file that is not a JustDNS backup or a wrong password. */
  restoreBackup: (file: string, password?: string) =>
    sendJson<void>("POST", "/api/backup/restore", { file, password }),
  /** The scheduled off-box backup configuration and last-run status (admin). */
  backupSync: (signal?: AbortSignal) => getJson<BackupSyncInfo>("/api/backup/sync", signal),
  /** Save the auto-backup configuration; a blank secret keeps the stored one. */
  saveBackupSync: (input: BackupSyncInput) =>
    sendJson<BackupSyncInfo>("PUT", "/api/backup/sync", input),
  /** Test the share by writing and deleting a probe file. */
  testBackupSync: () => sendJson<void>("POST", "/api/backup/sync/test"),
  /** Run an auto-backup right now. */
  runBackupSync: () => sendJson<void>("POST", "/api/backup/sync/run"),
  /** The encrypted client-DNS status (DoT/DoH flags, hostname, selected certs). */
  tls: (signal?: AbortSignal) => getJson<TlsStatus>("/api/tls", signal),
  /** Set the DoT/DoH flags, hostname and selected certificate ids. Applied live. */
  saveTls: (settings: TlsSettings) => sendJson<TlsStatus>("PUT", "/api/tls", settings),

  // --- JustACME (admin only) ---
  acme: (signal?: AbortSignal) => getJson<AcmeView>("/api/acme", signal),
  saveAcmeSettings: (body: AcmeSettingsBody) => sendJson<AcmeView>("PUT", "/api/acme/settings", body),
  createAcmeProvider: (body: AcmeProviderBody) => sendJson<AcmeView>("POST", "/api/acme/providers", body),
  updateAcmeProvider: (id: string, body: AcmeProviderBody) =>
    sendJson<AcmeView>("PUT", `/api/acme/providers/${encodeURIComponent(id)}`, body),
  deleteAcmeProvider: (id: string) =>
    sendJson<AcmeView>("DELETE", `/api/acme/providers/${encodeURIComponent(id)}`),
  testAcmeProvider: (id: string, domain: string) =>
    sendJson<{ zone: string }>("POST", `/api/acme/providers/${encodeURIComponent(id)}/test`, { domain }),
  createAcmeOrder: (body: AcmeOrderBody) => sendJson<AcmeView>("POST", "/api/acme/orders", body),
  updateAcmeOrder: (id: string, body: AcmeOrderBody) =>
    sendJson<AcmeView>("PUT", `/api/acme/orders/${encodeURIComponent(id)}`, body),
  /** Revokes at the CA, then removes order and certificate; `force` skips a failed revocation. */
  deleteAcmeOrder: (id: string, force = false) =>
    sendJson<AcmeView>("DELETE", `/api/acme/orders/${encodeURIComponent(id)}${force ? "?force=true" : ""}`),
  /** Konto bei der CA anlegen oder pruefen. */
  checkAcmeAccount: (ca: AcmeCa) =>
    sendJson<AcmeView>("POST", `/api/acme/accounts/${ACME_CA_KEY[ca]}/check`),
  issueAcmeOrder: (id: string) =>
    sendJson<AcmeView>("POST", `/api/acme/orders/${encodeURIComponent(id)}/issue`),
  /** Order for names from a rewrite or zone entry; reuses a covering order. */
  requestAcmeCert: (domains: string[], providerId?: string) =>
    sendJson<{ orderId: string; reused: boolean }>("POST", "/api/acme/request", { domains, providerId }),
  /** Certificate picker data for rewrites and zone entries. */
  certOptions: (signal?: AbortSignal) => getJson<CertOptions>("/api/cert-options", signal),

  // --- Certificate store (admin only) ---
  /** The stored certificates, each with the facts and which features select it. */
  certs: (signal?: AbortSignal) => getJson<CertListItem[]>("/api/certs", signal),
  /** Mint a named self-signed certificate; a blank hostname falls back to the
   *  encrypted-DNS hostname. Returns the refreshed catalogue. */
  generateCert: (name: string, hostname?: string) =>
    sendJson<CertListItem[]>("POST", "/api/certs", { name, hostname }),
  /** Store a named operator-supplied chain and key (both PEM). Returns the
   *  refreshed catalogue. */
  uploadCert: (name: string, cert: string, key: string) =>
    sendJson<CertListItem[]>("POST", "/api/certs", { name, cert, key }),
  /** Replace a stored certificate in place with an uploaded, currently-valid
   *  chain and key. Refused when the replacement is expired or not yet valid. */
  renewCert: (id: string, cert: string, key: string) =>
    sendJson<CertListItem[]>("POST", `/api/certs/${encodeURIComponent(id)}/renew`, { cert, key }),
  /** Remove a stored certificate. Refused while any feature still selects it.
   *  A JustACME certificate is revoked at its CA first; `force` skips a failed revocation. */
  deleteCert: (id: string, force = false) =>
    sendJson<CertListItem[]>("DELETE", `/api/certs/${encodeURIComponent(id)}${force ? "?force=true" : ""}`),
  /** Download a minted certificate's local CA (PEM) as a Blob. 404 for an
   *  uploaded certificate, which has no CA. */
  downloadCertCa: async (id: string): Promise<Blob> => {
    const path = `/api/certs/${encodeURIComponent(id)}/ca`;
    const response = await fetch(path);
    if (!response.ok) {
      throw failed(path, response.status);
    }
    return response.blob();
  },
  authState: (signal?: AbortSignal) => getJson<AuthState>("/api/auth/state", signal),
  setup: (username: string, password: string) =>
    postJson<LoginResponse>("/api/auth/setup", { username, password }),
  login: (username: string, password: string, remember?: boolean) =>
    postJson<LoginResponse>("/api/auth/login", { username, password, remember: !!remember }),
  /** Second login step for a user with MFA: a TOTP or recovery code. */
  loginMfa: (code: string) => postJson<LoginResponse>("/api/auth/mfa", { code }),
  /** Begin enrolment during a login that requires MFA but has none set up. */
  enrollBegin: () => postJson<MfaSetup>("/api/auth/enroll/begin", {}),
  /** Finish that enrolment with a code; promotes the session. */
  enrollConfirm: (code: string) => postJson<LoginResponse>("/api/auth/enroll/confirm", { code }),
  logout: () => postJson<void>("/api/auth/logout", {}),
  /** OIDC providers enabled for login. */
  oidcProviders: (signal?: AbortSignal) =>
    getJson<OidcProviderInfo[]>("/api/auth/oidc/providers", signal),
  /** Admin: list all OIDC providers. */
  oidcAdminProviders: (signal?: AbortSignal) =>
    getJson<OidcProviderAdmin[]>("/api/auth/oidc/admin/providers", signal),
  /** Admin: create or update an OIDC provider. */
  oidcAdminSet: (provider: OidcProviderAdmin) =>
    sendJson<void>("PUT", "/api/auth/oidc/admin/providers", provider),
  /** Admin: remove an OIDC provider. */
  oidcAdminRemove: (id: string) =>
    sendJson<void>("DELETE", `/api/auth/oidc/admin/providers/${encodeURIComponent(id)}`, undefined),

  // --- Own account (any signed-in user) ---
  /** The signed-in user's own account summary. */
  account: (signal?: AbortSignal) => getJson<AccountInfo>("/api/account", signal),
  /** Change one's own password after proving the current one. */
  changeOwnPassword: (currentPassword: string, newPassword: string) =>
    sendJson<void>(
      "PUT",
      "/api/account/password",
      { currentPassword, newPassword },
      { noAuthBounce: true },
    ),
  /** Begin enrolling oneself in MFA; returns the secret/QR/recovery to show once. */
  accountMfaBegin: () => sendJson<MfaSetup>("POST", "/api/account/mfa/begin"),
  /** Confirm one's own enrolment with a code, turning MFA on. */
  accountMfaConfirm: (code: string) =>
    sendJson<void>("POST", "/api/account/mfa/confirm", { code }, { noAuthBounce: true }),
  /** Turn one's own MFA off (refused when MFA is required for the account). */
  accountMfaDisable: (password: string) =>
    sendJson<void>("POST", "/api/account/mfa/disable", { password }, { noAuthBounce: true }),
  /** Replace one's own recovery codes, after proving the password. */
  accountMfaRegenerateRecovery: (password: string) =>
    sendJson<RecoveryCodes>(
      "POST",
      "/api/account/mfa/recovery",
      { password },
      { noAuthBounce: true },
    ),

  /** The caller's own API tokens. */
  accountTokens: (signal?: AbortSignal) =>
    getJson<ApiTokenInfo[]>("/api/account/tokens", signal),
  /** Create an API token; the secret is in the answer only. */
  createAccountToken: (name: string, role: Role, password: string, code?: string) =>
    sendJson<CreatedApiToken>(
      "POST",
      "/api/account/tokens",
      { name, role, password, code },
      { noAuthBounce: true },
    ),
  /** Revoke one of the caller's tokens. */
  revokeAccountToken: (id: string) =>
    sendJson<void>("DELETE", `/api/account/tokens/${encodeURIComponent(id)}`),

  // --- User management (admin only) ---
  /** Every account, for the admin's user-management view. */
  users: (signal?: AbortSignal) => getJson<UserInfo[]>("/api/users", signal),
  /** Create an account with a role and an initial password. */
  addUser: (username: string, password: string, role: Role, mfaRequired: boolean) =>
    sendJson<void>("POST", "/api/users", { username, password, role, mfaRequired }),
  /** Change a user's role (the last admin cannot be demoted). */
  setUserRole: (username: string, role: Role) =>
    sendJson<void>("PUT", `/api/users/${encodeURIComponent(username)}/role`, { role }),
  /** Reset a user's password (admin action). */
  resetUserPassword: (username: string, newPassword: string) =>
    sendJson<void>("PUT", `/api/users/${encodeURIComponent(username)}/password`, { newPassword }),
  /** Require (or stop requiring) MFA for a single user. */
  setUserMfaRequired: (username: string, required: boolean) =>
    sendJson<void>("PUT", `/api/users/${encodeURIComponent(username)}/mfa-required`, { required }),
  /** Clear a user's MFA after a lost device. */
  resetUserMfa: (username: string) =>
    sendJson<void>("DELETE", `/api/users/${encodeURIComponent(username)}/mfa`),
  /** API tokens of an account (admin). */
  userTokens: (username: string, signal?: AbortSignal) =>
    getJson<ApiTokenInfo[]>(`/api/users/${encodeURIComponent(username)}/tokens`, signal),
  /** Revoke an account's token (admin). */
  revokeUserToken: (username: string, id: string) =>
    sendJson<void>(
      "DELETE",
      `/api/users/${encodeURIComponent(username)}/tokens/${encodeURIComponent(id)}`,
    ),
  /** Delete an account (not your own; the last admin cannot be removed). */
  removeUser: (username: string) =>
    sendJson<void>("DELETE", `/api/users/${encodeURIComponent(username)}`),

  // --- Audit log (admin only) ---
  /** The most recent audit entries, newest first. */
  audit: (q: AuditQuery = {}, signal?: AbortSignal) => {
    const p = new URLSearchParams();
    if (q.limit) p.set("limit", String(q.limit));
    if (q.offset) p.set("offset", String(q.offset));
    if (q.actor) p.set("actor", q.actor);
    if (q.action) p.set("action", q.action);
    if (q.outcome) p.set("outcome", q.outcome);
    return getJson<AuditEntry[]>(`/api/audit?${p}`, signal);
  },
  auditCsv: () => `/api/audit/csv`,

  // --- System / diagnostics (admin only) ---
  /** The most recent diagnostic-log events, newest first. Pass `level` to keep
   *  only that severity and above (error > warn > info > debug > trace). */
  logsSystem: (level?: LogLevel, limit = 200, signal?: AbortSignal) => {
    const params = new URLSearchParams({ limit: String(limit) });
    if (level) params.set("level", level);
    return getJson<SystemLogRecord[]>(`/api/logs/system?${params}`, signal);
  },
  /** The runtime diagnostics snapshot: version, uptime, listeners, last feed
   *  refresh, cache and list sizes, active clients. */
  diag: (signal?: AbortSignal) => getJson<DiagInfo>("/api/diag", signal),
  supportStatus: (signal?: AbortSignal) => getJson<SupportStatus>("/api/support/status", signal),
  /** Build and fetch the support bundle ZIP for the last `hours`; in a cluster with all nodes. */
  supportBundle: async (
    hours: number,
    anonymize: boolean,
  ): Promise<SupportBundle> => {
    const params = new URLSearchParams({ hours: String(hours), anonymize: String(anonymize) });
    const path = `/api/support/bundle?${params.toString()}`;
    const response = await fetch(path);
    if (!response.ok) {
      if (response.status === 401) onUnauthorized?.();
      const detail = await response.text().catch(() => "");
      throw new ApiError(response.status, detail || `HTTP ${response.status}`, detail);
    }
    const disposition = response.headers.get("content-disposition") ?? "";
    const match = /filename="([^"]+)"/.exec(disposition);
    const fileName = match?.[1] ?? `justdns-support-${hours}h.zip`;
    return { blob: await response.blob(), fileName };
  },
  /** Journal events, newest first; `area` empty = all areas. */
  supportJournal: (area: string, hours: number, limit: number, signal?: AbortSignal) =>
    getJson<JournalEvent[]>(
      `/api/support/journal?${new URLSearchParams({ area, hours: String(hours), limit: String(limit) }).toString()}`,
      signal,
    ),
  reproduce: (signal?: AbortSignal) => getJson<ReproduceView>("/api/support/reproduce", signal),
  startReproduce: (minutes: number) =>
    sendJson<ReproduceView>("POST", "/api/support/reproduce", { minutes }),
  stopReproduce: () => sendJson<ReproduceView>("DELETE", "/api/support/reproduce"),
  /** Problem quittieren (node-lokal, Admin). */
  acknowledgeProblem: (area: string, action: string, key?: string) =>
    sendJson<void>("POST", "/api/support/problems/ack", { area, action, key }),
  /** Seitenanalyse: state and rows of this node's capture. */
  pageCapture: (signal?: AbortSignal) => getJson<PageCapture>("/api/diag/page-capture", signal),
  startPageCapture: (client: string, seconds?: number) =>
    sendJson<PageCapture>("POST", "/api/diag/page-capture", { client, seconds }),
  stopPageCapture: () => sendJson<PageCapture>("DELETE", "/api/diag/page-capture"),
  /** The active log verbosity. */
  logLevel: (signal?: AbortSignal) => getJson<LogLevelInfo>("/api/logs/level", signal),
  /** Raise or lower the live log verbosity. Temporary — a restart returns to the
   *  shipping default. */
  setLogLevel: (level: LogVerbosity) =>
    sendJson<LogLevelInfo>("PUT", "/api/logs/level", { level }),

  // --- In-app update (admin only) ---
  /** The cached update status (no network call). */
  getUpdate: (signal?: AbortSignal) => getJson<UpdateInfo>("/api/update", signal),
  /** Force a fresh check against GitHub now. */
  checkUpdate: () => sendJson<UpdateInfo>("POST", "/api/update/check"),
  /** Start a one-click update: the server writes its safety backup to
   *  `backupPath` (sealed with the node key), then the sidecar pulls and recreates. */
  startUpdate: (backupPath: string) =>
    sendJson<UpdateInfo>("POST", "/api/update", { backupPath }),
  /** The light progress poll, used while an update runs and the UI reconnects. */
  updateStatus: (signal?: AbortSignal) => getJson<UpdateStatus>("/api/update/status", signal),
  /** Switch this node's release channel (stable/beta) and refresh. Per node. */
  setUpdateChannel: (channel: UpdateChannel) =>
    sendJson<UpdateInfo>("PUT", "/api/update/channel", { channel }),

  // --- High availability (admin only) ---
  /** The current HA status (node id, enablement, pairing, last sync). */
  haStatus: (signal?: AbortSignal) => getJson<HaStatus>("/api/ha/status", signal),
  /** Turn HA on or off. Pairing and ledger are kept across a toggle. */
  haEnable: (enabled: boolean) => sendJson<void>("POST", "/api/ha/enable", { enabled }),
  /** Set (or, with an empty string, clear) the shared sync key. Refused while the
   *  key is pinned by an environment variable. */
  haSetKey: (key: string) => sendJson<void>("PUT", "/api/ha/key", { key }),
  /** Set (or, with an empty string, clear) this node's own advertised address, so
   *  peers can mesh back to it. */
  haSetAddress: (url: string) => sendJson<void>("PUT", "/api/ha/address", { url }),
  /** Seed into the cluster: hand over one member's base URL and which config wins
   *  the first join. The rest of the mesh is discovered automatically. */
  haConnect: (url: string, prefer: HaPrefer) =>
    sendJson<HaHello>("POST", "/api/ha/peers", { url, prefer }),
  /** Forget one peer by node id, or — with no id — leave the cluster entirely. */
  haDisconnect: (nodeId?: string) =>
    sendJson<void>(
      "DELETE",
      nodeId ? `/api/ha/peers?node=${encodeURIComponent(nodeId)}` : "/api/ha/peers",
    ),
  /** Run a mesh sync immediately (the "Sync now" button). */
  haSyncNow: () => sendJson<void>("POST", "/api/ha/sync"),
  /** Verlauf, Live-Werte, Ereignisse, Ausfallprobe. */
  haInsights: (signal?: AbortSignal) => getJson<HaInsights>("/api/ha/insights", signal),
  /** Welche Geräte welche Nodes fragen. */
  haCoverage: (hours = 24, signal?: AbortSignal) =>
    getJson<HaCoverage>(`/api/ha/coverage?hours=${hours}`, signal),
  /** Ausfallprobe starten. */
  haDrillStart: (nodeId: string, seconds: number) =>
    sendJson<void>("POST", "/api/ha/drill", { nodeId, seconds }),
  /** Ausfallprobe vorzeitig beenden. */
  haDrillStop: () => sendJson<void>("DELETE", "/api/ha/drill"),
  /** Designate the primary (managing) node, or take over as primary. An empty id
   *  clears the designation (every node writable again). */
  haSetPrimary: (nodeId: string) => sendJson<void>("POST", "/api/ha/primary", { nodeId }),
  /** Read a node's own identity fields (name, hostname, certificate selection,
   *  module server addresses) — the local node directly, or a peer over the HA channel. */
  haNodeConfig: (nodeId: string, signal?: AbortSignal) =>
    getJson<NodeConfig>(`/api/ha/nodes/${encodeURIComponent(nodeId)}/config`, signal),
  /** Set a node's own identity fields from the managing node. */
  haSetNodeConfig: (nodeId: string, config: NodeConfig) =>
    sendJson<void>("PUT", `/api/ha/nodes/${encodeURIComponent(nodeId)}/config`, config),
  /** Trigger a one-click update on a node from the managing node. The node
   *  writes its own safety backup first (sealed with its node key). */
  haNodeUpdate: (nodeId: string) =>
    sendJson<void>("POST", `/api/ha/nodes/${encodeURIComponent(nodeId)}/update`, {}),
  /** Start a rolling update of the whole cluster from the primary: every follower
   *  first (one at a time, each confirmed back on the new version), then the primary
   *  itself last. Returns at once with the initial progress; poll
   *  `haClusterUpdateStatus` for the rest. */
  haClusterUpdate: () =>
    sendJson<ClusterUpdateState>("POST", "/api/ha/cluster-update", {}),
  /** Poll the progress of a running (or the most recent) cluster-wide update. */
  haClusterUpdateStatus: (signal?: AbortSignal) =>
    getJson<ClusterUpdateState>("/api/ha/cluster-update", signal),
  haVipStatus: (signal?: AbortSignal) =>
    getJson<VipStatus>("/api/ha/vip", signal),
  haVipSet: (address: string, iface?: string) =>
    sendJson<void>("PUT", "/api/ha/vip", { address, interface: iface }),
  haVipNodeSet: (enabled: boolean, priority: number) =>
    sendJson<void>("PUT", "/api/ha/vip/node", { enabled, priority }),
  /** Reveal the shared sync key so an admin can copy it to a new node. Returns
   *  `null` when no key is set or the key is pinned by the environment. Needs
   *  the current password, plus the MFA code when MFA is on; a wrong one is a
   *  401 shown inline, not a logout. */
  haRevealKey: (password: string, code?: string) =>
    sendJson<{ key: string | null }>(
      "POST",
      "/api/ha/key/reveal",
      code ? { password, code } : { password },
      { noAuthBounce: true },
    ),

  /** Quelle pruefen: Art und Version erkennen. Liest keine Inhalte. */
  importProbe: (request: ImportRequest) =>
    sendJson<ImportSourceInfo>("POST", "/api/import/probe", request, { noAuthBounce: true }),
  /** Quelle lesen und den Vorschau-Bericht holen. Schreibt nichts. */
  importAnalyze: (request: ImportRequest) =>
    sendJson<ImportReport>("POST", "/api/import/analyze", request, { noAuthBounce: true }),
  /** Ausgewaehltes ergaenzen und den Ergebnisbericht holen. */
  importApply: (request: ImportRequest) =>
    sendJson<ImportReport>("POST", "/api/import/apply", request, { noAuthBounce: true }),
  /** Bericht eines Laufs als Textdatei. */
  importReport: async (id: string): Promise<{ blob: Blob; fileName: string }> => {
    const path = `/api/import/report/${encodeURIComponent(id)}`;
    const response = await fetch(path);
    if (!response.ok) {
      if (response.status === 401) onUnauthorized?.();
      const detail = await response.text().catch(() => "");
      throw new ApiError(response.status, detail || `HTTP ${response.status}`, detail);
    }
    const disposition = response.headers.get("content-disposition") ?? "";
    const match = /filename="([^"]+)"/.exec(disposition);
    return { blob: await response.blob(), fileName: match?.[1] ?? `justdns-import-${id}.txt` };
  },

  getRestart: (signal?: AbortSignal) => getJson<RestartInfo>("/api/restart", signal),
  restart: (nodes: string[] = [], sequential = true) =>
    sendJson<void>("POST", "/api/restart", { nodes, sequential }),

  justDhcp: (signal?: AbortSignal) => getJson<DhcpView>("/api/dhcp", signal),
  updateDhcpConfig: (body: DhcpConfigUpdate) =>
    sendJson<DhcpView>("PUT", "/api/dhcp/config", body),
  deleteDhcpLease: (mac: string) =>
    sendJson<void>("DELETE", `/api/dhcp/leases/${encodeURIComponent(mac)}`),

  speedConfig: (signal?: AbortSignal) => getJson<SpeedConfig>("/api/speed/config", signal),
  saveSpeedConfig: (body: SpeedConfig) => sendJson<SpeedConfig>("PUT", "/api/speed/config", body),
  runSpeedTest: () => sendJson<SpeedResult>("POST", "/api/speed/run", {}),
  speedProgress: (signal?: AbortSignal) => getJson<SpeedProgress>("/api/speed/progress", signal),
  speedResults: (limit = 50, offset = 0, signal?: AbortSignal) =>
    getJson<SpeedResult[]>(`/api/speed/results?limit=${limit}&offset=${offset}`, signal),
  speedLatest: (signal?: AbortSignal) => getJson<SpeedResult | null>("/api/speed/results/latest", signal),
  speedStats: (period = "7d", signal?: AbortSignal) =>
    getJson<SpeedStats>(`/api/speed/stats?period=${encodeURIComponent(period)}`, signal),
  giveSpeedConsent: () => sendJson<void>("POST", "/api/speed/consent", {}),

  geoDbStatus: (signal?: AbortSignal) => getJson<GeoDbStatus>("/api/justgeo/status", signal),
  geoDbReload: () => sendJson<void>("POST", "/api/justgeo/reload", {}),
};

// -- DHCP types --

export interface DhcpView {
  enabled: boolean;
  config: DhcpConfigView;
  leases: DhcpLease[];
  poolTotal: number;
  poolUsed: number;
}

export interface DhcpConfigView {
  interface: string;
  poolStart: string;
  poolEnd: string;
  subnetMask: string;
  gateway: string;
  dnsServers: string[];
  domain: string | null;
  leaseDurationSecs: number;
  staticLeases: DhcpStaticLease[];
}

export interface DhcpLease {
  mac: string;
  ip: string;
  hostname: string | null;
  grantedAt: number;
  expiresAt: number;
  remainingSecs: number;
  isStatic: boolean;
}

export interface DhcpStaticLease {
  mac: string;
  ip: string;
  hostname: string | null;
  hostnamePinned: boolean;
}

export interface DhcpConfigUpdate {
  enabled?: boolean;
  interface?: string;
  poolStart?: string;
  poolEnd?: string;
  subnetMask?: string;
  gateway?: string;
  dnsServers?: string[];
  domain?: string;
  leaseDurationSecs?: number;
  staticLeases?: DhcpStaticLease[];
}
