// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Runtime configuration that the web UI can edit and that survives restarts.
//!
//! Startup still reads the environment (see the binary's `config` module), but
//! those values are only the *seed*: on first run they are written to a JSON
//! file, and from then on that file is the source of truth. The dashboard reads
//! and writes it through the API, so settings no longer live only in a single
//! browser's local storage.
//!
//! Most settings are consumed where their feature lives. IPv6 is wired through
//! live: the store publishes it as a shared flag the DNS pipeline reads per
//! query, so toggling it in the UI takes effect without a restart.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use justdns_secret::{Sealer, is_sealed};
use serde::{Deserialize, Serialize};

/// HKDF purpose label binding the config file's subkey, distinct from the
/// account file's so neither can open the other.
const CONFIG_PURPOSE: &str = "config-v1";

/// A ready-made speed/privacy profile. A single switch the user understands
/// instead of a scatter of low-level knobs: each profile chooses which
/// resolvers are used and how eagerly answers are cached and refreshed. The
/// resolver set and cache windows a profile stands for are applied by the
/// binary (which owns the DNS engine); this crate only carries the choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeedProfile {
    /// Privacy first: privacy-focused resolvers, nothing served past its TTL,
    /// minimal background traffic.
    Privacy,
    /// The balanced default: a mix of privacy and speed, with a short
    /// serve-stale window and background refresh of popular names.
    #[default]
    Balanced,
    /// Speed first: the fastest public resolvers and an aggressive cache that
    /// keeps popular names warm the longest.
    Speed,
}

/// What JustDNS answers when a name is blocked. `NullIp` hands back the
/// unroutable null address (`0.0.0.0` for A, `::` for AAAA), so a client's
/// connection to a blocked host fails at once and apps move on — this is the
/// default, and what AdGuard Home and Pi-hole do out of the box. `NxDomain`
/// says the name does not exist: tidier in a log, but some clients (notably
/// smart-TV and mobile video players) retry a failed lookup with backoff, which
/// can make playback stall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BlockResponse {
    /// Answer a blocked name with the null IP (`0.0.0.0` / `::`).
    #[default]
    NullIp,
    /// Answer that the blocked name does not exist (NXDOMAIN).
    NxDomain,
}

/// How a user-defined upstream is reached. Mirrors the DNS core's transport
/// kinds; kept here as its own type so the config crate stays a leaf.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CustomTransport {
    /// Plain DNS over UDP/TCP.
    #[default]
    Plain,
    /// DNS-over-TLS (needs a certificate name).
    Dot,
    /// DNS-over-HTTPS (needs a certificate name).
    Doh,
}

/// A single resolver the user entered by hand. Stored as typed, so a
/// half-finished entry survives editing; the binary validates each one when it
/// builds the live pool and simply skips any that does not parse.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomUpstream {
    /// The resolver's IP address, as typed. Leer bei DoT/DoH: IP per
    /// Bootstrap aus `server_name`.
    pub address: String,
    /// An explicit port, or `None` for the transport's default (53/853/443).
    pub port: Option<u16>,
    /// How to reach it.
    pub transport: CustomTransport,
    /// The TLS certificate name for DoT/DoH; ignored for plain.
    pub server_name: Option<String>,
    /// DoH-Pfad, `None` = `/dns-query`.
    pub path: Option<String>,
}

/// How the resolver picks between the configured upstreams. Mirrors the DNS
/// core's `UpstreamMode`; kept here as its own type so the config crate stays a
/// leaf that the core and the web layer can both depend on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpstreamMode {
    /// Ask every upstream at once and take the first answer.
    #[default]
    Racing,
    /// Try the upstreams in order, moving on only when one fails.
    Fallback,
    /// Spread queries across the upstreams in turn.
    Balanced,
    /// Pick the upstream by domain rules.
    Rules,
}

/// Where the certificate the clients should trust comes from, for the encrypted
/// client-DNS endpoints. Mirrors the DNS core's `tls::CertSource`; kept here as
/// its own type so the config crate stays a leaf.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CertSource {
    /// JustDNS mints and serves its own local CA + leaf certificate.
    #[default]
    SelfSigned,
    /// The operator uploaded their own certificate chain and key.
    Uploaded,
}

/// Settings for the encrypted client-DNS endpoints (DNS-over-TLS on 853 and
/// DNS-over-HTTPS on `/dns-query`). The certificate itself lives on the `/data`
/// volume, not here; this only carries whether each endpoint is on, the hostname
/// the certificate is minted for, and where the certificate comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EncryptedDns {
    /// Serve DNS-over-TLS (port 853) to the local network.
    pub dot_enabled: bool,
    /// Serve DNS-over-HTTPS (`/dns-query`) to the local network.
    pub doh_enabled: bool,
    /// The hostname the devices dial and that the certificate is minted for,
    /// e.g. `dns.fritz.box`. Used as the certificate's subject alternative name.
    pub hostname: String,
    /// Whether the certificate is self-signed (the default) or uploaded. Kept so
    /// a config from before the certificate store still loads; the selection is
    /// now carried by `dot_cert_id`/`doh_cert_id`.
    pub cert_source: CertSource,
    /// Which stored certificate DoT serves, by its id in the certificate store.
    /// Empty selects the store's default (migrated) certificate.
    #[serde(default)]
    pub dot_cert_id: Option<String>,
    /// Which stored certificate DoH serves. Empty selects the store default.
    #[serde(default)]
    pub doh_cert_id: Option<String>,
}

impl Default for EncryptedDns {
    fn default() -> Self {
        Self {
            dot_enabled: false,
            doh_enabled: false,
            hostname: String::new(),
            cert_source: CertSource::SelfSigned,
            dot_cert_id: None,
            doh_cert_id: None,
        }
    }
}

/// The web server the modules are reached at on this node: JustHome serves its
/// glass page there, JustPort its reverse proxy. It listens on HTTP and HTTPS,
/// and the HTTPS listener presents the certificate `cert_id` selects from the
/// store. Part of [`Settings`], so it syncs across an HA cluster as one unit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PortalServer {
    /// The IPv4 this node is reached at on the LAN, so a module name resolves to
    /// it. Empty means no module name is answered with an address.
    pub server_ipv4: String,
    /// The IPv6 this node is reached at. Empty answers module names over IPv4 only.
    pub server_ipv6: String,
    /// Which stored certificate the HTTPS listener presents, by store id. Empty
    /// selects the store default.
    pub cert_id: Option<String>,
    /// Run the listener behind a standalone reverse proxy (NGINX Proxy Manager,
    /// Traefik, …) that terminates TLS and forwards to JustDNS over plain HTTP.
    /// When on, JustDNS stops managing a certificate of its own and trusts the
    /// proxy's `X-Forwarded-Host` header to tell which hostname was requested, so
    /// the page is served without a redirect loop. Off by default — left off, the
    /// header is ignored so a client cannot spoof it.
    pub behind_reverse_proxy: bool,
}

/// Cluster-wide role settings. In an HA cluster one node is the **primary** (the
/// "main node"): the only place config is edited. Every other node is a read-only
/// follower that applies what the primary syncs and shows where to manage instead.
/// Part of [`Settings`], so the choice of primary syncs across the cluster as one
/// unit. An empty `primary_node_id` means no primary is designated yet — then every
/// node stays writable, exactly as before this feature, so an upgrade never locks a
/// running cluster.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Cluster {
    /// The node id of the primary (managing) node. Empty = no primary designated;
    /// every node is then writable. When set, only the node whose own id matches
    /// may change configuration; the others serve a read-only dashboard.
    pub primary_node_id: String,
    /// When the designation above was last set or cleared (ms since the Unix epoch),
    /// bumped **only** by an explicit primary change — never by an ordinary settings
    /// save. This is the cluster-wide tiebreaker for the designation: on a sync the
    /// side with the higher value wins, so a node that has not yet learned the chosen
    /// primary cannot clear it by merely carrying a newer last-writer-wins timestamp
    /// from an unrelated save. 0 = never explicitly set. Kept distinct from the
    /// ledger's entry timestamp on purpose, so the two cannot be confused.
    pub primary_set_at_ms: i64,
    /// Virtuelle Cluster-DNS-Adresse (VIP). Der gesündeste Node bindet sie
    /// automatisch per `ip addr add`. `None` = Feature aus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster_vip: Option<std::net::Ipv4Addr>,
    /// Netzwerk-Interface fuer die VIP. `None` = automatisch (Default-Route).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster_vip_interface: Option<String>,
}

/// Which shape a notification webhook payload takes, so the same URL field can
/// target the common self-hosted and chat services without per-service code in
/// the UI. `Generic` posts `{title, message}` JSON; `Ntfy` posts the message as
/// a plain-text body with the title in the `Title` header; `Slack` and `Discord`
/// post the one JSON field each expects; `Telegram` posts to the Bot API, taking
/// the bot token from the URL field and the chat id from `telegram_chat_id`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebhookFormat {
    /// `POST {"title": …, "message": …}` as JSON.
    #[default]
    Generic,
    /// ntfy.sh style: the message as a plain-text body, title in the `Title` header.
    Ntfy,
    /// Slack incoming webhook: `POST {"text": …}`.
    Slack,
    /// Discord webhook: `POST {"content": …}`.
    Discord,
    /// Telegram Bot API: `POST https://api.telegram.org/bot<token>/sendMessage`.
    Telegram,
}

/// Which transport one notification method uses. The list of methods is open —
/// a user may keep several of either kind side by side (two webhooks and two
/// mailboxes, say), each with its own credentials, its own switch and its own
/// test.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MethodKind {
    /// An HTTP POST in one of the [`WebhookFormat`] shapes.
    #[default]
    Webhook,
    /// A mail submitted over SMTP.
    Mail,
}

/// How the SMTP connection is protected. `Starttls` opens plaintext on the
/// submission port and upgrades before anything secret is sent; `Tls` connects
/// with TLS from the first byte (the submissions port); `None` is plaintext all
/// the way and only sensible for a mail server on the user's own network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailSecurity {
    /// Plaintext connect, then an upgrade that must succeed (port 587).
    #[default]
    Starttls,
    /// TLS from the start (port 465).
    Tls,
    /// No encryption at all. Only for a server on the local network.
    None,
}

/// How the SMTP session authenticates. `None` covers a local relay that accepts
/// mail from its own network without credentials. `Xoauth2` is reserved: the
/// field exists from the start so adding OAuth later needs no migration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailAuth {
    /// User and password (or an app-specific password, or a submission token).
    #[default]
    Password,
    /// No AUTH at all.
    None,
}

/// The mail providers JustDNS knows the submission settings of, so the user
/// picks a name instead of looking up a host and a port. `Custom` leaves every
/// field free, which covers every other provider and a mail server of one's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailProvider {
    Gmail,
    Gmx,
    #[serde(rename = "webde")]
    WebDe,
    Outlook,
    Proton,
    Mailbox,
    Posteo,
    #[default]
    Custom,
}

/// What a known provider fills in: host, port and encryption. `None` for
/// [`MailProvider::Custom`], which the user fills in themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MailTemplate {
    pub host: &'static str,
    pub port: u16,
    pub security: MailSecurity,
}

impl MailProvider {
    /// The submission settings for this provider, or `None` for `Custom`.
    pub fn template(self) -> Option<MailTemplate> {
        let (host, port, security) = match self {
            Self::Gmail => ("smtp.gmail.com", 587, MailSecurity::Starttls),
            Self::Gmx => ("mail.gmx.com", 587, MailSecurity::Starttls),
            Self::WebDe => ("smtp.web.de", 587, MailSecurity::Starttls),
            Self::Outlook => ("smtp-mail.outlook.com", 587, MailSecurity::Starttls),
            Self::Proton => ("smtp.protonmail.ch", 587, MailSecurity::Starttls),
            Self::Mailbox => ("smtp.mailbox.org", 465, MailSecurity::Tls),
            Self::Posteo => ("posteo.de", 465, MailSecurity::Tls),
            Self::Custom => return None,
        };
        Some(MailTemplate {
            host,
            port,
            security,
        })
    }

    /// Every provider in the order the dashboard lists them.
    pub fn all() -> &'static [Self] {
        &[
            Self::Gmail,
            Self::Gmx,
            Self::WebDe,
            Self::Outlook,
            Self::Proton,
            Self::Mailbox,
            Self::Posteo,
            Self::Custom,
        ]
    }

    /// The stable name the dashboard and the API use for this provider.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gmail => "gmail",
            Self::Gmx => "gmx",
            Self::WebDe => "webde",
            Self::Outlook => "outlook",
            Self::Proton => "proton",
            Self::Mailbox => "mailbox",
            Self::Posteo => "posteo",
            Self::Custom => "custom",
        }
    }
}

/// The webhook half of a [`Method`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WebhookMethod {
    /// Which payload shape to send, so one URL field can target ntfy, Slack,
    /// Discord, Telegram or a generic receiver without extra configuration.
    pub format: WebhookFormat,
    /// The target. For most formats the full URL to POST to; for `Telegram` the
    /// bot token (the chat id is set separately). A write-only secret.
    pub url: String,
    /// The Telegram chat id to deliver to (only used by `WebhookFormat::Telegram`).
    pub telegram_chat_id: String,
}

/// The mail half of a [`Method`]: one SMTP submission account plus the people
/// it writes to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MailMethod {
    /// Which provider the settings came from, so the dashboard can show its
    /// hint and refill host/port/encryption when it changes.
    pub provider: MailProvider,
    /// The submission host.
    pub host: String,
    /// The submission port (587 for STARTTLS, 465 for TLS).
    pub port: u16,
    pub security: MailSecurity,
    pub auth: MailAuth,
    /// The login, at most providers the full mail address.
    pub user: String,
    /// The password, app-specific password or submission token. A write-only
    /// secret, kept out of every copy that leaves the admin trust boundary.
    pub password: String,
    /// The envelope sender. Empty = `user`.
    pub from: String,
    /// The display name in front of the sender address.
    pub from_name: String,
    /// Who the alert goes to. At least one address, each gets the same message.
    pub to: Vec<String>,
    /// Put in front of every subject, so a mail rule is easy to write.
    pub subject_prefix: String,
}

impl Default for MailMethod {
    fn default() -> Self {
        Self {
            provider: MailProvider::default(),
            host: String::new(),
            port: 587,
            security: MailSecurity::default(),
            auth: MailAuth::default(),
            user: String::new(),
            password: String::new(),
            from: String::new(),
            from_name: "JustDNS".to_owned(),
            to: Vec::new(),
            subject_prefix: "[JustDNS]".to_owned(),
        }
    }
}

/// One way of being told. Both halves are always present so the dashboard can
/// switch a method between the two kinds without losing what was typed; `kind`
/// decides which one is actually used.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Method {
    /// Stable id, assigned when the method is created. Names the method in the
    /// journal and addresses it for a test.
    pub id: String,
    /// Whether this method is used. The master switch
    /// ([`Notifications::enabled`]) still has to be on.
    pub enabled: bool,
    /// A name of the user's choosing. Empty = the dashboard builds one from the
    /// kind and the target.
    pub label: String,
    pub kind: MethodKind,
    pub webhook: WebhookMethod,
    pub mail: MailMethod,
}

/// Active notifications: when something noteworthy happens (a cluster node goes
/// unreachable, an update is available, a stored certificate is about to expire,
/// or a device suddenly makes an unusual number of blocked lookups), JustDNS
/// posts a short message to a webhook. Off by default. Part of [`Settings`], so
/// the webhook target syncs across an HA cluster as one unit — every node can
/// then send, and each message names the node it came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Notifications {
    /// Send notifications at all. The master switch: with it off every method
    /// stays silent without having to be switched off one by one.
    pub enabled: bool,
    /// The methods a message goes to. Open-ended: as many as the user wants,
    /// several of a kind included. Every switched-on event goes to every
    /// switched-on method, each reporting its own success or failure.
    pub methods: Vec<Method>,
    /// Whether the single webhook of earlier versions has already been turned
    /// into a [`Method`]. Keeps a deliberately deleted method from coming back
    /// out of the legacy fields below on the next save.
    pub methods_migrated: bool,
    /// The webhook target of earlier versions. Kept, and mirrored from the first
    /// webhook method on every save, so a cluster node still running an older
    /// version keeps delivering during a rolling update. Not read any more once
    /// `methods_migrated` is set.
    pub webhook_url: String,
    /// Which payload shape to send, so the URL can target ntfy, Slack, Discord,
    /// Telegram or a generic receiver without extra configuration.
    pub webhook_format: WebhookFormat,
    /// The Telegram chat id to deliver to (only used when `webhook_format` is
    /// `Telegram`).
    pub telegram_chat_id: String,
    /// Alert when a cluster node becomes unreachable (and when it recovers).
    pub on_node_down: bool,
    /// Alert when a newer JustDNS release is available.
    pub on_update: bool,
    /// Alert when a stored certificate is within `cert_expiry_days` of expiring.
    pub on_cert_expiry: bool,
    /// Alert when a device makes an unusual number of blocked lookups in a short
    /// window (possible malware beaconing). A heuristic — off by default.
    pub on_device_spike: bool,
    /// Alert when an answer resolves into a watched country or network (see
    /// [`Settings::geo_watch`] and a scope's `watch_countries`/`watch_asns`). Off
    /// by default; purely a read-path marker, never a block.
    pub on_watched_geo: bool,
    /// Alert when the phishing protection flags a query (a lookalike/homoglyph
    /// domain or a newly registered one). Off by default; follows whatever
    /// [`Settings::phishing`] decides, warn or block.
    pub on_phishing: bool,
    /// Alarm, wenn der Abgleich mit einem Node länger als
    /// `sync_outage_minutes` ausfällt (und wenn er wieder läuft).
    pub on_sync_outage: bool,
    pub sync_outage_minutes: u32,
    /// How many days before a certificate's expiry to start warning.
    pub cert_expiry_days: u32,
    /// How many blocked lookups from one device within `spike_window_mins` count
    /// as a spike worth alerting on.
    pub spike_blocked_threshold: u32,
    /// The rolling window, in minutes, the spike threshold is measured over.
    pub spike_window_mins: u32,
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            enabled: false,
            methods: Vec::new(),
            methods_migrated: false,
            webhook_url: String::new(),
            webhook_format: WebhookFormat::Generic,
            telegram_chat_id: String::new(),
            on_node_down: true,
            on_update: true,
            on_cert_expiry: true,
            on_device_spike: false,
            on_watched_geo: false,
            on_phishing: false,
            on_sync_outage: true,
            sync_outage_minutes: 15,
            cert_expiry_days: 14,
            spike_blocked_threshold: 100,
            spike_window_mins: 10,
        }
    }
}

impl Notifications {
    /// Bring the method list and the legacy webhook fields in line. Run on every
    /// load and before every save, so it also covers a settings block that
    /// arrived from an older cluster node or out of a backup.
    ///
    /// Two steps. First the one-time adoption: a configuration written before
    /// methods existed carries its webhook in the legacy fields, which becomes
    /// the first method; `methods_migrated` then marks it done, so deleting that
    /// method later does not bring it back. Second the mirror: the first webhook
    /// method is written back into the legacy fields (and they are cleared when
    /// there is none), which keeps a node still running an older version
    /// delivering while a cluster is being updated.
    pub fn normalize(&mut self) {
        if !self.methods_migrated {
            self.methods_migrated = true;
            if self.methods.is_empty() && !self.webhook_url.trim().is_empty() {
                self.methods.push(Method {
                    id: "webhook-1".to_owned(),
                    enabled: true,
                    label: String::new(),
                    kind: MethodKind::Webhook,
                    webhook: WebhookMethod {
                        format: self.webhook_format,
                        url: self.webhook_url.clone(),
                        telegram_chat_id: self.telegram_chat_id.clone(),
                    },
                    mail: MailMethod::default(),
                });
            }
        }
        match self
            .methods
            .iter()
            .find(|m| m.kind == MethodKind::Webhook && !m.webhook.url.trim().is_empty())
        {
            Some(first) => {
                self.webhook_url = first.webhook.url.clone();
                self.webhook_format = first.webhook.format;
                self.telegram_chat_id = first.webhook.telegram_chat_id.clone();
            }
            None => {
                self.webhook_url = String::new();
                self.telegram_chat_id = String::new();
            }
        }
    }

    /// The methods that may send right now: the master switch is on and the
    /// method itself is on.
    pub fn active_methods(&self) -> impl Iterator<Item = &Method> {
        let on = self.enabled;
        self.methods.iter().filter(move |m| on && m.enabled)
    }
}

impl Method {
    /// What the method is called in the journal and in an error message: the
    /// user's own label when there is one, else the kind plus its target.
    pub fn display_name(&self) -> String {
        if !self.label.trim().is_empty() {
            return self.label.trim().to_owned();
        }
        match self.kind {
            MethodKind::Webhook => {
                format!("webhook ({:?})", self.webhook.format).to_ascii_lowercase()
            }
            MethodKind::Mail => {
                let host = if self.mail.host.trim().is_empty() {
                    "mail"
                } else {
                    self.mail.host.trim()
                };
                format!("mail ({host})")
            }
        }
    }
}

/// The globally watched countries and networks: answers that resolve into one are
/// highlighted in the log for every device and, when [`Notifications::on_watched_geo`]
/// is on, can raise a webhook alert. A group or device can watch more of its own
/// via its `watch_countries`/`watch_asns` delta; the effective watch set for a
/// client is the union of global, group and device. Purely a read-path marker —
/// it is never folded into the blocking policy, so the DNS hot path is unaffected.
/// Part of [`Settings`], so it syncs across an HA cluster as one unit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GeoWatch {
    /// Watched countries (ISO 3166-1 alpha-2, lower-case).
    pub countries: Vec<String>,
    /// Watched networks, by ASN number.
    pub asns: Vec<u32>,
}

/// Whether a phishing-protection hit only warns or actively blocks. Chosen
/// per category (lookalike domains, newly registered domains) so the user can
/// run one as a warning and the other as a block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PhishingMode {
    /// Let the query resolve, but mark the hit in the log (and optionally alert).
    /// The default — a lookalike check has false positives, so warning is safer.
    #[default]
    Warn,
    /// Refuse the query like a normal block, before any upstream lookup.
    Block,
}

/// How fresh a domain must be to count as "newly registered" for the NRD warn
/// list. Both windows are offered so the user can trade coverage against noise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NrdWindow {
    /// Only very fresh domains (registered within 14 days). Less noise.
    Days14,
    /// Domains registered within 30 days. The default — broader coverage.
    #[default]
    Days30,
}

/// When the opt-in online (RDAP) registration check fires. Only ever reached
/// when [`Phishing::online_check`] is on; it is the single place a domain name
/// leaves the box, to a public registry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OnlineTrigger {
    /// Only when a domain looks unknown or suspicious (not on any list, or a
    /// lookalike hit). The default — sparing, little metadata leaves the box.
    #[default]
    OnSuspicion,
    /// Never automatically; the user triggers a check for one domain by hand.
    Manual,
    /// Every domain that is on no list. Broadest, but the most external lookups.
    EveryUnknown,
}

/// Phishing protection: detect domains built to impersonate known brands
/// (lookalike/homoglyph and Punycode) and warn about newly registered domains.
/// Both run as a computed read-path marker by default (never changing the
/// answer), or can be switched to blocking per category. Part of [`Settings`],
/// so it syncs across an HA cluster as one unit. Off by default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Phishing {
    /// Run phishing protection at all. Off by default.
    pub enabled: bool,
    /// Whether a lookalike/homoglyph hit warns or blocks.
    pub homoglyph_mode: PhishingMode,
    /// Extra brands the user protects, by their canonical domain (e.g.
    /// `meine-firma.at`). Added on top of the compiled-in catalogue.
    pub brands: Vec<String>,
    /// Compiled-in brands the user has switched off, by catalogue id, so a
    /// shipped brand can be removed without losing it on the next update.
    pub disabled_builtin_brands: Vec<String>,
    /// Warn about (or block) newly registered domains.
    pub nrd_enabled: bool,
    /// Whether an NRD hit warns or blocks.
    pub nrd_mode: PhishingMode,
    /// How fresh a domain must be to count as newly registered.
    pub nrd_window: NrdWindow,
    /// Opt-in: look a domain's registration date up online (RDAP) when the local
    /// lists do not know it. Off by default — the only path a domain name leaves
    /// the box.
    pub online_check: bool,
    /// When the online check fires (only consulted when `online_check` is on).
    pub online_trigger: OnlineTrigger,
}

impl Default for Phishing {
    fn default() -> Self {
        Self {
            enabled: false,
            homoglyph_mode: PhishingMode::Warn,
            brands: Vec::new(),
            disabled_builtin_brands: Vec::new(),
            nrd_enabled: false,
            nrd_mode: PhishingMode::Warn,
            nrd_window: NrdWindow::Days30,
            online_check: false,
            online_trigger: OnlineTrigger::OnSuspicion,
        }
    }
}

/// When scheduled summary reports are generated. Both cadences are off by
/// default, so an existing install produces nothing until the admin turns one
/// on. The hour is the local hour-of-day (0–23) a report runs at, in the
/// instance's configured [`Settings::timezone`]; a report always covers the
/// previous complete period (yesterday, or the last seven days ending at the
/// most recent local midnight). Part of [`Settings`], so it syncs across an HA
/// cluster as one unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReportSettings {
    /// Generate a daily summary.
    pub daily_enabled: bool,
    /// Local hour-of-day (0–23) the daily report runs at.
    pub daily_hour: u8,
    /// Generate a weekly summary.
    pub weekly_enabled: bool,
    /// Weekday the weekly report runs on, Monday = 1 … Sunday = 7 (ISO).
    pub weekly_weekday: u8,
    /// Local hour-of-day (0–23) the weekly report runs at.
    pub weekly_hour: u8,
}

impl Default for ReportSettings {
    fn default() -> Self {
        Self {
            daily_enabled: false,
            daily_hour: 6,
            weekly_enabled: false,
            weekly_weekday: 1,
            weekly_hour: 6,
        }
    }
}

/// Which network file protocol the scheduled off-box backup speaks to reach the
/// share. SMB (Samba/Windows) is the default; NFS is the alternative.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackupProtocol {
    /// SMB/CIFS, reached with `smbclient` (no mount). The default.
    #[default]
    Smb,
    /// An NFS export.
    Nfs,
}

/// Scheduled off-box backup: JustDNS itself connects to an SMB or NFS share and
/// drops a password-encrypted copy of the whole configuration there on a fixed
/// interval, keeping the newest `keep` copies. Off by default — nothing connects
/// out until the admin turns it on. `password` and `backup_password` are
/// write-only secrets (blanked for readers, stripped from a downloaded backup);
/// the `last_*` fields are status the scheduler writes back after each run. Part
/// of [`Settings`], so it syncs across an HA cluster as one unit — the share
/// credentials ride the sealed snapshot, never in the clear.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BackupSync {
    /// Master switch. Off by default.
    pub enabled: bool,
    /// Which file protocol to speak (SMB or NFS).
    pub protocol: BackupProtocol,
    /// The server to reach (host name or IP).
    pub host: String,
    /// The share (SMB) or export (NFS) on that server.
    pub share: String,
    /// An optional sub-folder under the share the backups go into.
    pub path: String,
    /// The user to authenticate as (SMB). Empty for a guest share.
    pub username: String,
    /// The password for `username` (SMB). A write-only secret.
    pub password: String,
    /// The Windows domain/workgroup for `username` (SMB, optional).
    pub domain: String,
    /// The password the backup file itself is sealed with (Argon2id +
    /// ChaCha20-Poly1305), as with a manual download. A write-only secret.
    pub backup_password: String,
    /// Hours between two scheduled backups. Defaults to 24.
    pub interval_hours: u32,
    /// How many of the newest backups to keep on the share; older ones are
    /// pruned after each run. Defaults to 14.
    pub keep: u32,
    /// When the last scheduled run happened (Unix ms), `0` if never. Status only.
    pub last_run_ms: u64,
    /// Whether that last run succeeded. Status only.
    pub last_ok: bool,
    /// The error from the last failed run, empty on success. Status only.
    pub last_error: String,
}

impl Default for BackupSync {
    fn default() -> Self {
        Self {
            enabled: false,
            protocol: BackupProtocol::Smb,
            host: String::new(),
            share: String::new(),
            path: String::new(),
            username: String::new(),
            password: String::new(),
            domain: String::new(),
            backup_password: String::new(),
            interval_hours: 24,
            keep: 14,
            last_run_ms: 0,
            last_ok: false,
            last_error: String::new(),
        }
    }
}

/// The optional feature modules. Each module is off by default, and while off it
/// starts no background worker, so it costs no RAM or CPU until the admin turns it
/// on. Part of [`Settings`], so an activation syncs across an HA cluster as one
/// unit: every node then runs the same modules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Modules {
    /// The privacy module: cross-device tracking graph and DNS chaff.
    pub privacy: PrivacyModule,
    /// Conditional Forwarding: send chosen zones to a local resolver.
    pub conditional_forwarding: ConditionalForwardingModule,
    /// JustHome: homelab start pages served by this node.
    pub just_home: JustHomeModule,
    /// JustPort: short names for home services (redirect or SRV).
    pub just_port: JustPortModule,
    /// JustZone: local zones with wildcards, TTL and CNAME.
    pub just_zone: JustZoneModule,
    /// JustConnect: SSH sessions to home devices in the browser.
    pub just_connect: JustConnectModule,
    /// JustACME: certificates from Let's Encrypt or ZeroSSL via DNS-01.
    pub just_acme: JustAcmeModule,
    /// JustDHCP: built-in DHCPv4 server.
    pub just_dhcp: JustDhcpModule,
    /// JustSpeed: periodic speed tests with scheduler and history.
    pub just_speed: JustSpeedModule,
    /// JustGeo: Antwort-IPs gegen Laender blocken (Country/ASN).
    pub just_geo: JustGeoModule,
}

/// JustDHCP module switch. Off by default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JustDhcpModule {
    pub enabled: bool,
}

/// JustSpeed module switch. Off by default; while off no speed test runs and
/// no external API is contacted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JustSpeedModule {
    pub enabled: bool,
    /// External-data consent given by the admin.
    pub consent_given: bool,
    /// ISO-8601 timestamp of the consent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consent_ts: Option<String>,
}

/// JustGeo: Laender-basiertes Antwort-Blocking. Aus per Default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JustGeoModule {
    pub enabled: bool,
    /// ISO 3166-1 alpha-2, upper-case (z.B. "RU", "CN").
    pub blocked_countries: Vec<String>,
    /// Laender die trotz Blocking durchgelassen werden.
    pub allow_countries: Vec<String>,
    /// CDN-Schutz: ASNs die nie geblockt werden.
    /// Vorbelegt mit Cloudflare (13335), Google (15169), Akamai (20940),
    /// Amazon CloudFront (16509), Microsoft Azure (8075).
    pub allow_asns: Vec<u32>,
}

/// The JustACME module switch. Off by default; while off nothing is ordered or
/// renewed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JustAcmeModule {
    pub enabled: bool,
}

/// The JustConnect module switch. Off by default; while off no session opens
/// and nothing listens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JustConnectModule {
    pub enabled: bool,
    /// Second factor before every session. Off by default, admins switch it.
    pub require_totp: bool,
    /// Maximum file size for SFTP transfers in bytes. Default 100 MB.
    #[serde(default = "default_sftp_max_file_size")]
    pub sftp_max_file_size: u64,
}

fn default_sftp_max_file_size() -> u64 {
    100 * 1024 * 1024
}

/// The JustPort module switch. Off by default; while off no JustPort name
/// resolves and nothing is redirected.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JustPortModule {
    pub enabled: bool,
}

/// The JustZone module switch. Off by default; while off no zone answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JustZoneModule {
    pub enabled: bool,
}

/// The JustHome module switch. Off by default; while off no portal is served
/// and no portal name resolves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JustHomeModule {
    pub enabled: bool,
}

/// The JustHome portals. Changed only through the JustHome endpoints, never by
/// a plain settings save.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Home {
    pub portals: Vec<HomePortal>,
}

/// Who may open a portal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HomeAccess {
    /// Anyone in the network.
    #[default]
    Public,
    /// Only signed-in JustDNS users (optionally a chosen few).
    Login,
}

/// One start page, served on its own hostname.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HomePortal {
    pub id: String,
    pub name: String,
    /// The hostname the portal answers on, e.g. `home.lan`.
    pub host: String,
    pub access: HomeAccess,
    /// Usernames allowed in with [`HomeAccess::Login`]; empty allows every user.
    pub users: Vec<String>,
    pub sections: Vec<HomeSection>,
    /// Entry ids shown in the dock, in order (at most 6).
    pub dock: Vec<String>,
    pub style: HomeStyle,
    /// HTTPS with a leaf from the JustDNS CA; HTTP then redirects.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub local_tls: bool,
    /// Own domain with a public certificate (JustACME); not with `local_tls`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_domain: Option<String>,
    /// Certificate for HTTPS on `custom_domain`.
    #[serde(flatten)]
    pub cert: justdns_rewrite::CertLink,
}

/// Look of a portal page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HomeStyle {
    /// `berge`, `see`, `duenen`, `wald`, `ruhig` or `foto`.
    pub background: String,
    /// Own background photo as JPEG/PNG/WebP data URL (with `foto`).
    pub photo: String,
    /// Glass blur in px.
    pub blur: u8,
    /// Glass opacity in percent.
    pub opacity: u8,
    /// `auto`, `zeit`, `light` or `dark`.
    pub theme: String,
    /// Reachability checks for the whole page; off hides all status signs.
    pub checks: bool,
}

impl Default for HomeStyle {
    fn default() -> Self {
        Self {
            background: "berge".to_owned(),
            photo: String::new(),
            blur: 28,
            opacity: 56,
            theme: "auto".to_owned(),
            checks: true,
        }
    }
}

/// Tile size on a portal page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HomeTileSize {
    S,
    #[default]
    M,
    L,
}

/// A titled group of tiles on a portal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HomeSection {
    pub id: String,
    pub title: String,
    pub entries: Vec<HomeEntry>,
    /// Place on the portal grid. Absent: placed automatically.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<HomeLayout>,
}

/// Grid place of a section: column `x`, row `y` (8 px units), width `w` in
/// columns of a 12 column grid. Height follows the content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeLayout {
    pub x: u32,
    pub y: u32,
    pub w: u32,
}

/// One link tile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HomeEntry {
    pub id: String,
    pub title: String,
    pub url: String,
    pub description: String,
    pub icon: HomeIcon,
    /// Probe the target's port and show whether it is reachable.
    pub check: bool,
    pub size: HomeTileSize,
}

impl Default for HomeEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            url: String::new(),
            description: String::new(),
            icon: HomeIcon::default(),
            check: true,
            size: HomeTileSize::M,
        }
    }
}

/// A tile icon. `kind` picks how `name`/`value` are read: `symbol` (built-in
/// set, by `name`), `brand` (SVG path in `value`), `emoji`, `letter` or
/// `image` (PNG/JPEG/WebP data URL in `value`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HomeIcon {
    pub kind: String,
    pub name: String,
    pub value: String,
    pub color: String,
}

impl Default for HomeIcon {
    fn default() -> Self {
        Self {
            kind: "symbol".to_owned(),
            name: "globe".to_owned(),
            value: String::new(),
            color: "slate".to_owned(),
        }
    }
}

/// The Conditional Forwarding module switch. Off by default; while off no rule
/// in [`Forwarding`] matches.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConditionalForwardingModule {
    pub enabled: bool,
}

/// The Conditional Forwarding rules. Changed only through the dedicated
/// forwarding endpoints, never by a plain settings save.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Forwarding {
    pub rules: Vec<ForwardRule>,
}

/// Transport to one forwarding target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForwardProtocol {
    #[default]
    Plain,
    Dot,
    Doh,
}

/// One resolver a rule forwards to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ForwardTarget {
    pub protocol: ForwardProtocol,
    /// `ip`, `ip:port` or `[v6]:port`; the port defaults per protocol.
    pub address: String,
    /// TLS name, required for DoT/DoH.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_name: Option<String>,
    /// DoH path, default `/dns-query`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// What a rule matches on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForwardKind {
    #[default]
    Domain,
    Network,
}

/// One Conditional Forwarding rule: a zone (or a network whose reverse zones are
/// derived) that is answered by its own targets instead of the normal upstreams.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ForwardRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub kind: ForwardKind,
    pub zone: String,
    pub network: String,
    pub targets: Vec<ForwardTarget>,
    /// Device ids (normalised client targets).
    pub devices: Vec<String>,
    /// Group ids.
    pub groups: Vec<String>,
    /// Keep blocklists, phishing and schedules for this zone.
    pub filter: bool,
    pub dnssec: bool,
    /// Network rules only: use this rule for client PTR names.
    pub names_in_log: bool,
    pub note: String,
}

impl Default for ForwardRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            kind: ForwardKind::Domain,
            zone: String::new(),
            network: String::new(),
            targets: Vec::new(),
            devices: Vec::new(),
            groups: Vec::new(),
            filter: true,
            dnssec: false,
            names_in_log: true,
            note: String::new(),
        }
    }
}

/// The privacy module. Off by default. When on, two in-process workers run: the
/// background correlation-graph pre-compute and the DNS chaff generator. Turning
/// it off stops both and frees their resources.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrivacyModule {
    /// Master switch. Off by default — no worker runs until the admin turns it on.
    pub enabled: bool,
    /// Chaff intensity in decoys per minute, 0..=600. `0` runs the graph only
    /// (no chaff); the module starts at a gentle base rate when first enabled.
    /// Read by the chaff generator while the module is on, which clamps it to its
    /// own maximum.
    pub chaff_intensity: u32,
}

impl Default for PrivacyModule {
    fn default() -> Self {
        Self {
            enabled: false,
            chaff_intensity: 15,
        }
    }
}

/// Vorgabe-TTL der Block-Antworten (Sekunden).
pub const DEFAULT_BLOCK_TTL_SECS: u32 = 10;

/// The settings the dashboard shows and edits. Field names are serialised in
/// camelCase to match the UI's JSON directly. `#[serde(default)]` lets a file
/// written by an older build load even when newer fields are missing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Redirect big search engines to their safe-search addresses.
    pub safe_search: bool,
    /// Uncloak CNAME-cloaked trackers: inspect the CNAME targets in an upstream
    /// answer and block the query when a target is on a configured block list,
    /// even if the queried first-party name is not. Wired live. On by default.
    pub uncloak_cname: bool,
    /// How the resolver chooses between upstreams.
    pub upstream_mode: UpstreamMode,
    /// Talk to the upstreams over DNS-over-TLS rather than plaintext.
    pub encrypt_upstream: bool,
    /// The speed/privacy profile: which resolvers are used and how eagerly
    /// answers are cached. Wired live — a change takes effect without a restart.
    pub speed_profile: SpeedProfile,
    /// Use the user's own resolver list instead of the profile's resolvers.
    /// When on (and at least one entry is valid), `custom_upstreams` replaces the
    /// profile servers; the profile then only tunes the cache. Wired live.
    pub custom_upstreams_enabled: bool,
    /// The user's own resolvers, used when `custom_upstreams_enabled` is on.
    pub custom_upstreams: Vec<CustomUpstream>,
    /// Selbst aufloesen: rekursiv ab den Root-Servern statt Weiterleitung.
    pub recursive_enabled: bool,
    /// Rekursiv: bei Fehlern auf die Upstreams ausweichen.
    pub recursive_fallback: bool,
    /// Answer AAAA queries instead of returning empty NODATA. Wired live.
    pub ipv6: bool,
    /// Record handled queries for the log view.
    pub query_log: bool,
    /// How many days log entries are kept.
    pub log_retention_days: u32,
    /// A display name for this instance, shown in the header. Free text the user
    /// sets in the setup wizard; defaults to "JustDNS".
    pub instance_name: String,
    /// What a blocked name is answered with: the null IP (the default) or
    /// NXDOMAIN. Wired live — a change takes effect on the next query.
    pub block_response: BlockResponse,
    /// TTL (Sekunden) jeder Block-Antwort, auch SOA-Minimum bei NODATA/NXDOMAIN.
    /// Live, Vorgabe 10, max. 3600.
    pub block_ttl_secs: u32,
    /// How many seconds since a client's last query still counts it as "active"
    /// on the devices view. Read when that view is rendered, so a change takes
    /// effect at once; defaults to five minutes.
    pub active_window_secs: u32,
    /// The encrypted client-DNS endpoints (DoT/DoH). A change to the enable flags
    /// or hostname restarts the affected listener; see the binary's supervisor.
    pub encrypted_dns: EncryptedDns,
    /// The IANA time zone (e.g. `Europe/Vienna`) schedules are evaluated in, so a
    /// window like 22:00–07:00 means local time across DST. An empty or unknown
    /// name falls back to UTC. Defaults to UTC. Wired live — a change is picked up
    /// on the next schedule tick.
    pub timezone: String,
    /// Require every account to use multi-factor authentication. When on, a user
    /// without MFA set up must enrol before they can finish signing in. An
    /// administrator can still require MFA for individual users even when this is
    /// off (see the per-user flag in the account store). Defaults to off so an
    /// existing single-admin install is unaffected until the admin turns it on.
    pub require_mfa: bool,
    /// The blockable services switched on by default (globally), by their machine
    /// id (e.g. `tiktok`). Each one blocks the domains of a well-known product
    /// from the compiled-in catalogue (see `justdns_filter::services`). A group or
    /// device can still turn a service on or off for itself. Empty by default, so
    /// nothing is service-blocked until the admin chooses.
    pub blocked_services: Vec<String>,
    /// Let the instance check GitHub for a newer release and surface it in the UI.
    /// On by default; an admin can turn it off (e.g. an air-gapped install) so the
    /// app never reaches out. Only the check is governed here — an update is never
    /// applied without an explicit click.
    pub update_checks: bool,
    /// When scheduled summary reports run. Both cadences off by default.
    #[serde(default)]
    pub reports: ReportSettings,
    /// The web server the modules are reached at on this node.
    #[serde(default, alias = "blockPage")]
    pub portal: PortalServer,
    /// Active notifications (webhook alerts). Off by default.
    #[serde(default)]
    pub notifications: Notifications,
    /// Cluster role: which node is the primary (managing) node. Empty by default
    /// (no primary designated — every node writable).
    #[serde(default)]
    pub cluster: Cluster,
    /// The bearer token that guards the Prometheus `GET /metrics` endpoint. Empty
    /// leaves the endpoint off (404). A write-only secret: it is blanked for
    /// non-admin readers and stripped from downloaded backups. When empty, the
    /// legacy `JUSTDNS_METRICS_TOKEN` environment variable still applies.
    #[serde(default)]
    pub metrics_token: String,
    /// The globally watched countries and networks (Privacy "where do my devices
    /// phone home" map). Empty by default — nothing is watched until the admin
    /// marks a country or network.
    #[serde(default)]
    pub geo_watch: GeoWatch,
    /// Phishing protection (lookalike/homoglyph and newly-registered-domain
    /// detection). Off by default.
    #[serde(default)]
    pub phishing: Phishing,
    /// Scheduled off-box backup to an SMB/NFS share. Off by default.
    #[serde(default)]
    pub backup_sync: BackupSync,
    /// Optional feature modules (privacy, ...). All off by default; an off module
    /// runs no worker and costs nothing.
    #[serde(default)]
    pub modules: Modules,
    /// Conditional Forwarding rules. Kept by a settings save; changed only
    /// through the forwarding endpoints.
    #[serde(default)]
    pub forwarding: Forwarding,
    /// JustHome portals. Kept by a settings save; changed only through the
    /// JustHome endpoints.
    #[serde(default)]
    pub home: Home,
    /// Dashboard over HTTPS. Node-local, never synced.
    #[serde(default)]
    pub web_https: WebHttps,
    /// Only answer DNS queries from private/internal IP ranges (RFC 1918,
    /// RFC 4193, loopback, link-local). Public source IPs get REFUSED.
    /// `false` here so an existing install keeps answering as before; a fresh
    /// install is seeded with `true` (see the seed in `justdns`'s main).
    #[serde(default)]
    pub private_clients_only: bool,
    /// Bind all listeners on the dual-stack wildcard `[::]` instead of the
    /// IPv4-only `0.0.0.0`. IPv6-only devices in the network can then reach
    /// JustDNS directly. Requires a container restart.
    #[serde(default)]
    pub listen_ipv6: bool,
    /// DNS-Cache-Groesse in Megabyte (8..1024). Neustart noetig.
    #[serde(default = "default_cache_size_mb")]
    pub cache_size_mb: u32,
}

fn default_cache_size_mb() -> u32 {
    64
}

/// Dashboard over HTTPS on its own port. Off by default; the HTTP port stays.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WebHttps {
    pub enabled: bool,
    /// Certificate from the store; empty = store default.
    pub cert_id: Option<String>,
    /// Send HTTP requests to the HTTPS port (health and metrics excluded).
    pub redirect_http: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            safe_search: false,
            uncloak_cname: true,
            upstream_mode: UpstreamMode::Racing,
            encrypt_upstream: true,
            speed_profile: SpeedProfile::Balanced,
            custom_upstreams_enabled: false,
            custom_upstreams: Vec::new(),
            recursive_enabled: false,
            recursive_fallback: false,
            ipv6: false,
            query_log: true,
            log_retention_days: 7,
            instance_name: "JustDNS".to_owned(),
            block_response: BlockResponse::NullIp,
            block_ttl_secs: DEFAULT_BLOCK_TTL_SECS,
            active_window_secs: 300,
            encrypted_dns: EncryptedDns::default(),
            timezone: "UTC".to_owned(),
            require_mfa: false,
            blocked_services: Vec::new(),
            update_checks: true,
            reports: ReportSettings::default(),
            portal: PortalServer::default(),
            notifications: Notifications::default(),
            cluster: Cluster::default(),
            metrics_token: String::new(),
            geo_watch: GeoWatch::default(),
            phishing: Phishing::default(),
            backup_sync: BackupSync::default(),
            modules: Modules::default(),
            forwarding: Forwarding::default(),
            home: Home::default(),
            web_https: WebHttps::default(),
            private_clients_only: false,
            listen_ipv6: false,
            cache_size_mb: default_cache_size_mb(),
        }
    }
}

/// A callback run after every settings change, holding the live engine handles
/// the config crate itself knows nothing about (the DNS router and cache). The
/// binary registers one so a dashboard change reconfigures the engine at once.
type OnChange = Arc<dyn Fn(&Settings) + Send + Sync>;

/// Errors from loading or saving the configuration file.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("config io ({path}): {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("config parse ({path}): {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    /// The config file is sealed but could not be decrypted — a missing or wrong
    /// secret key, or a tampered file. Reported (never silently reset to the seed)
    /// so a key mishap fails closed instead of discarding the saved configuration.
    #[error(
        "config decrypt ({path}): the secret key is missing or does not match this file \
         (check JUSTDNS_SECRET_KEY_PATH / the key volume)"
    )]
    Decrypt { path: PathBuf },
}

struct Inner {
    path: PathBuf,
    sealer: Sealer,
    settings: RwLock<Settings>,
    /// Live flags the DNS path reads per query, kept in step with the matching
    /// `settings` field on every load and save so a dashboard change takes
    /// effect without a restart.
    ipv6: Arc<AtomicBool>,
    safe_search: Arc<AtomicBool>,
    /// True when CNAME-cloaked trackers are uncloaked and blocked. The DNS
    /// pipeline reads it per query, so the switch takes effect without a restart.
    uncloak_cname: Arc<AtomicBool>,
    /// True when a blocked name is answered with the null IP, false for NXDOMAIN.
    /// The DNS pipeline reads it per query, so the mode flips without a restart.
    block_null_ip: Arc<AtomicBool>,
    /// TTL der Block-Antworten, pro Anfrage gelesen.
    block_ttl: Arc<AtomicU32>,
    /// True when answered queries are recorded to the query log, false to keep no
    /// record. The query observer reads it per query, so the switch takes effect
    /// without a restart.
    query_log: Arc<AtomicBool>,
    /// A troubleshooting pause on all blocking: the Unix-millisecond deadline the
    /// DNS pipeline compares against per query (`0` means not paused). Runtime
    /// state, not part of the saved settings: it is never persisted and a restart
    /// clears it, so a forgotten pause cannot outlive the process. In an HA cluster
    /// the deadline is mirrored to the other nodes (see the `blockingPause` HA
    /// entry) so a pause covers every node, not just the one it was armed on.
    blocking_pause_until: Arc<AtomicU64>,
    /// Ausfallprobe: bis hier verwirft der DNS-Server Anfragen (`0` = aus).
    /// Nur Laufzeit, nie gespeichert, nie synchronisiert.
    drain_until: Arc<AtomicU64>,
    /// Only answer queries from private/internal source IPs.
    private_clients_only: Arc<AtomicBool>,
    /// Run after each change to apply settings the engine owns (router, cache)
    /// that cannot be expressed as a simple atomic flag here.
    on_change: RwLock<Option<OnChange>>,
    /// Serialises read-modify-persist so concurrent writers never lose updates.
    write: Mutex<()>,
}

/// A cheap, cloneable handle to the persistent configuration.
#[derive(Clone)]
pub struct ConfigStore {
    inner: Arc<Inner>,
}

impl ConfigStore {
    /// Load the configuration from `path`. If the file is missing, `seed` (the
    /// values derived from the environment) is written as the starting point;
    /// a file that exists but cannot be parsed is reported as an error so a
    /// typo is not silently overwritten.
    /// The file is encrypted at rest under `sealer`. A legacy plaintext config
    /// still loads and is re-written encrypted at once, so an existing install
    /// upgrades on the first start of the new version with nothing to do. A sealed
    /// file that will not decrypt is an error, not a silent reset to the seed.
    pub fn load(
        path: impl Into<PathBuf>,
        seed: Settings,
        sealer: &Sealer,
    ) -> Result<Self, ConfigError> {
        let path = path.into();
        // Whether we must write the file after building the store: a fresh install
        // (seed) or a legacy plaintext file to upgrade.
        let mut needs_persist = false;
        let mut settings = match std::fs::read(&path) {
            Ok(bytes) => {
                let plain = decode(&path, sealer, &bytes, &mut needs_persist)?;
                serde_json::from_slice(&plain).map_err(|source| ConfigError::Parse {
                    path: path.clone(),
                    source,
                })?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                needs_persist = true;
                seed
            }
            Err(source) => {
                return Err(ConfigError::Io {
                    path: path.clone(),
                    source,
                });
            }
        };

        // A configuration from an older version carries its webhook in the legacy
        // fields; turn it into a method before anything reads the list.
        settings.notifications.normalize();

        let store = Self {
            inner: Arc::new(Inner {
                path,
                sealer: sealer.clone(),
                ipv6: Arc::new(AtomicBool::new(settings.ipv6)),
                safe_search: Arc::new(AtomicBool::new(settings.safe_search)),
                uncloak_cname: Arc::new(AtomicBool::new(settings.uncloak_cname)),
                block_null_ip: Arc::new(AtomicBool::new(matches!(
                    settings.block_response,
                    BlockResponse::NullIp
                ))),
                block_ttl: Arc::new(AtomicU32::new(settings.block_ttl_secs)),
                query_log: Arc::new(AtomicBool::new(settings.query_log)),
                blocking_pause_until: Arc::new(AtomicU64::new(0)),
                drain_until: Arc::new(AtomicU64::new(0)),
                private_clients_only: Arc::new(AtomicBool::new(settings.private_clients_only)),
                on_change: RwLock::new(None),
                write: Mutex::new(()),
                settings: RwLock::new(settings),
            }),
        };
        if needs_persist {
            let snapshot = store.get();
            store.persist(&snapshot)?;
        }
        Ok(store)
    }

    /// Register the callback run after every [`set`](Self::set), so the binary
    /// can reconfigure the live DNS engine (router, cache tuning) from the new
    /// settings. Replaces any previously registered callback.
    pub fn on_change(&self, callback: impl Fn(&Settings) + Send + Sync + 'static) {
        *self.inner.on_change.write().expect("config lock poisoned") = Some(Arc::new(callback));
    }

    /// A snapshot of the current settings.
    pub fn get(&self) -> Settings {
        self.inner
            .settings
            .read()
            .expect("config lock poisoned")
            .clone()
    }

    /// The configured primary (managing) node id, cloned alone without copying the
    /// whole settings object — the cluster read-only check reads it on every write,
    /// so it stays off the hot path.
    pub fn primary_node_id(&self) -> String {
        self.inner
            .settings
            .read()
            .expect("config lock poisoned")
            .cluster
            .primary_node_id
            .clone()
    }

    /// Replace the settings, publish the live IPv6 flag and persist to disk.
    /// The in-memory value is updated even if the write fails, so the running
    /// instance reflects the request; the error is returned so the caller can
    /// report that it was not saved durably.
    pub fn set(&self, settings: Settings) -> Result<(), ConfigError> {
        self.update(move |current| *current = settings)
    }

    /// Read-modify-write under one lock: `change` edits the latest settings, then
    /// they are published, the callback runs and the file is written before any
    /// other writer starts. Use instead of `get` + `set`, which can drop a
    /// concurrent change. The callback must not write the config itself.
    pub fn update<R>(&self, change: impl FnOnce(&mut Settings) -> R) -> Result<R, ConfigError> {
        let _write = self
            .inner
            .write
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut settings = self.get();
        let out = change(&mut settings);
        self.apply(settings)?;
        Ok(out)
    }

    /// Publish flags, run the callback, persist. Caller holds the write lock.
    fn apply(&self, settings: Settings) -> Result<(), ConfigError> {
        // Every write goes through here — a save from the dashboard, a restored
        // backup, a block that arrived from a cluster peer — so this is the one
        // place the method list and the legacy webhook fields are squared up.
        let mut settings = settings;
        settings.notifications.normalize();
        settings.reports.daily_hour = settings.reports.daily_hour.min(23);
        settings.reports.weekly_hour = settings.reports.weekly_hour.min(23);
        settings.reports.weekly_weekday = settings.reports.weekly_weekday.clamp(1, 7);
        settings.cache_size_mb = settings.cache_size_mb.clamp(8, 4096);
        self.inner.ipv6.store(settings.ipv6, Ordering::Relaxed);
        self.inner
            .safe_search
            .store(settings.safe_search, Ordering::Relaxed);
        self.inner
            .uncloak_cname
            .store(settings.uncloak_cname, Ordering::Relaxed);
        self.inner.block_null_ip.store(
            matches!(settings.block_response, BlockResponse::NullIp),
            Ordering::Relaxed,
        );
        self.inner
            .block_ttl
            .store(settings.block_ttl_secs, Ordering::Relaxed);
        self.inner
            .query_log
            .store(settings.query_log, Ordering::Relaxed);
        self.inner
            .private_clients_only
            .store(settings.private_clients_only, Ordering::Relaxed);
        *self.inner.settings.write().expect("config lock poisoned") = settings.clone();
        // Apply engine-owned settings (router, cache tuning) live. Taken as a
        // clone so the lock is not held across the callback. Done even if the
        // disk write below fails, so the running instance reflects the request.
        let callback = self
            .inner
            .on_change
            .read()
            .expect("config lock poisoned")
            .clone();
        if let Some(callback) = callback {
            callback(&settings);
        }
        self.persist(&settings)
    }

    /// Serialise, seal under the cluster-independent at-rest key and write the
    /// config atomically. Used by both [`set`](Self::set) and the first-run /
    /// migration write in [`load`](Self::load).
    fn persist(&self, settings: &Settings) -> Result<(), ConfigError> {
        let json = serde_json::to_vec_pretty(settings).map_err(|source| ConfigError::Parse {
            path: self.inner.path.clone(),
            source,
        })?;
        let sealed = self.inner.sealer.seal(CONFIG_PURPOSE, &json);
        write_atomic(&self.inner.path, &sealed)
    }

    /// The shared IPv6 flag for the DNS pipeline to read per query.
    pub fn ipv6_flag(&self) -> Arc<AtomicBool> {
        self.inner.ipv6.clone()
    }

    /// The shared flag gating safe search (the DNS pipeline reads it per query).
    pub fn safe_search_flag(&self) -> Arc<AtomicBool> {
        self.inner.safe_search.clone()
    }

    /// The shared flag gating CNAME uncloaking (the DNS pipeline reads it per
    /// query). When on, a blocked CNAME target makes the whole query blocked.
    pub fn uncloak_cname_flag(&self) -> Arc<AtomicBool> {
        self.inner.uncloak_cname.clone()
    }

    /// The shared flag for the block response: true answers a blocked name with
    /// the null IP, false with NXDOMAIN. The DNS pipeline reads it per query.
    pub fn block_null_ip_flag(&self) -> Arc<AtomicBool> {
        self.inner.block_null_ip.clone()
    }

    /// TTL der Block-Antworten (Sekunden), live.
    pub fn block_ttl_value(&self) -> Arc<AtomicU32> {
        self.inner.block_ttl.clone()
    }

    /// The shared flag gating the query log: true records each answered query,
    /// false keeps no record. The query observer reads it per query.
    pub fn query_log_flag(&self) -> Arc<AtomicBool> {
        self.inner.query_log.clone()
    }

    /// The shared blocking-pause deadline (Unix milliseconds; `0` means not
    /// paused) for the DNS pipeline to read per query. Runtime-only — never
    /// persisted and cleared by a restart.
    pub fn blocking_pause_flag(&self) -> Arc<AtomicU64> {
        self.inner.blocking_pause_until.clone()
    }

    /// Ausfallprobe-Frist für den DNS-Server.
    pub fn drain_flag(&self) -> Arc<AtomicU64> {
        self.inner.drain_until.clone()
    }

    /// Shared flag: only private/internal source IPs may query.
    pub fn private_clients_only_flag(&self) -> Arc<AtomicBool> {
        self.inner.private_clients_only.clone()
    }

    /// Ausfallprobe für `secs` Sekunden, `0` beendet sie.
    pub fn drain_for(&self, secs: u64) -> u64 {
        let until = if secs == 0 {
            0
        } else {
            now_ms().saturating_add(secs.saturating_mul(1000))
        };
        self.inner.drain_until.store(until, Ordering::Relaxed);
        until
    }

    /// Laufende Ausfallprobe bis, sonst `None`.
    pub fn drain_until_ms(&self) -> Option<u64> {
        let until = self.inner.drain_until.load(Ordering::Relaxed);
        (until != 0 && now_ms() < until).then_some(until)
    }

    /// Arm the troubleshooting pause for `secs` seconds from now, disabling all
    /// blocking until the deadline. Returns the new deadline in Unix
    /// milliseconds. A `secs` of 0 clears the pause (same as
    /// [`resume_blocking`](Self::resume_blocking)).
    pub fn pause_blocking(&self, secs: u64) -> u64 {
        let until = if secs == 0 {
            0
        } else {
            now_ms().saturating_add(secs.saturating_mul(1000))
        };
        self.inner
            .blocking_pause_until
            .store(until, Ordering::Relaxed);
        until
    }

    /// Clear the troubleshooting pause at once, so blocking resumes.
    pub fn resume_blocking(&self) {
        self.inner.blocking_pause_until.store(0, Ordering::Relaxed);
    }

    /// Set the troubleshooting pause to an absolute Unix-millisecond deadline (`0`
    /// clears it). Unlike [`pause_blocking`](Self::pause_blocking), which takes a
    /// duration from now, this stores a deadline as given, so a pause armed on one
    /// cluster node can be mirrored onto another with the same expiry. Still
    /// runtime-only and never persisted: a restart clears it.
    pub fn set_blocking_pause_until(&self, until_ms: u64) {
        self.inner
            .blocking_pause_until
            .store(until_ms, Ordering::Relaxed);
    }

    /// The current blocking-pause deadline in Unix milliseconds, or `None` when
    /// blocking is active — either never paused, or the deadline has passed. An
    /// expired deadline reads as `None` so callers never show a stale countdown.
    pub fn blocking_pause_until_ms(&self) -> Option<u64> {
        let until = self.inner.blocking_pause_until.load(Ordering::Relaxed);
        (until != 0 && now_ms() < until).then_some(until)
    }

    /// The raw stored pause deadline (0 when never armed), without the
    /// expired-reads-as-`None` interpretation of
    /// [`blocking_pause_until_ms`](Self::blocking_pause_until_ms). Used by the HA
    /// apply path to decide whether a synced deadline is actually a *new* one, so a
    /// steady sync that keeps re-setting the same deadline — even one the local
    /// clock already considers expired — never repeatedly flushes the cache.
    pub fn pause_until_raw(&self) -> u64 {
        self.inner.blocking_pause_until.load(Ordering::Relaxed)
    }
}

/// Wall-clock milliseconds since the Unix epoch, for the blocking-pause
/// deadline. A pre-epoch clock (never, in practice) reads as 0.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Turn the raw file bytes into plaintext JSON. A sealed file is decrypted; a
/// legacy plaintext file is returned as-is and flagged for migration.
fn decode(
    path: &Path,
    sealer: &Sealer,
    bytes: &[u8],
    needs_persist: &mut bool,
) -> Result<Vec<u8>, ConfigError> {
    if is_sealed(bytes) {
        sealer
            .open(CONFIG_PURPOSE, bytes)
            .ok_or_else(|| ConfigError::Decrypt {
                path: path.to_path_buf(),
            })
    } else {
        *needs_persist = true;
        Ok(bytes.to_vec())
    }
}

/// Write `bytes` (the sealed config) to `path` atomically: write a sibling temp
/// file, flush it to disk, then rename over the target so a crash leaves either
/// the old or the new config — never a half-written one.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ConfigError> {
    let io_err = |source| ConfigError::Io {
        path: path.to_path_buf(),
        source,
    };

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(io_err)?;
        }
    }

    // Unique per writer (pid + counter), so two writes never share a temp file.
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.tmp.{}.{seq}", std::process::id()));
    if let Err(source) = write_and_sync(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(ConfigError::Io { path: tmp, source });
    }
    if let Err(source) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(io_err(source));
    }
    sync_parent_dir(path);
    Ok(())
}

/// fsync the parent directory so the rename survives a power loss. Best-effort,
/// Unix only (directories cannot be opened for sync on Windows).
fn sync_parent_dir(path: &Path) {
    #[cfg(unix)]
    {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Write `bytes` to `path` and flush to disk, leaving the rename to the caller.
fn write_and_sync(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    /// One at-rest key for the whole test binary, so a store written in one
    /// test reopens in another load with the same key.
    fn sealer() -> &'static Sealer {
        static S: OnceLock<Sealer> = OnceLock::new();
        S.get_or_init(Sealer::ephemeral)
    }

    fn temp_path() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        (dir, path)
    }

    #[test]
    fn missing_file_is_seeded_and_written() {
        let (_dir, path) = temp_path();
        let mut seed = Settings {
            ipv6: true,
            log_retention_days: 30,
            ..Settings::default()
        };
        // Loading squares up the notification methods, so compare against a seed
        // that has been through the same step.
        seed.notifications.normalize();

        let store = ConfigStore::load(&path, seed.clone(), sealer()).unwrap();
        assert_eq!(store.get(), seed);
        assert!(path.exists(), "seed should be written on first run");

        // A reload reads the file, not the (now different) seed.
        let reopened = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert_eq!(reopened.get(), seed);

        // The file at rest is sealed, and a wrong key fails closed rather than
        // silently reverting to the seed.
        assert!(is_sealed(&std::fs::read(&path).unwrap()));
        assert!(matches!(
            ConfigStore::load(&path, Settings::default(), &Sealer::ephemeral()),
            Err(ConfigError::Decrypt { .. })
        ));
    }

    #[test]
    fn legacy_plaintext_config_loads_and_is_migrated_to_encrypted() {
        let (_dir, path) = temp_path();
        // A pre-encryption config.json written in the clear.
        std::fs::write(&path, r#"{"ipv6":true,"instanceName":"Heimnetz"}"#).unwrap();

        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert!(store.get().ipv6);
        assert_eq!(store.get().instance_name, "Heimnetz");

        // Loading upgrades it in place: sealed afterwards, reopens cleanly.
        assert!(
            is_sealed(&std::fs::read(&path).unwrap()),
            "migrated on load"
        );
        let reopened = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert_eq!(reopened.get().instance_name, "Heimnetz");
    }

    #[test]
    fn set_persists_and_publishes_ipv6() {
        let (_dir, path) = temp_path();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        let flag = store.ipv6_flag();
        assert!(!flag.load(Ordering::Relaxed));

        let mut next = store.get();
        next.ipv6 = true;
        next.upstream_mode = UpstreamMode::Fallback;
        store.set(next.clone()).unwrap();

        assert!(
            flag.load(Ordering::Relaxed),
            "live flag follows the setting"
        );
        let reopened = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert_eq!(reopened.get(), next);
    }

    #[test]
    fn set_publishes_block_flags_live() {
        let (_dir, path) = temp_path();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        let safe_search = store.safe_search_flag();
        assert!(!safe_search.load(Ordering::Relaxed));

        let mut next = store.get();
        next.safe_search = true;
        store.set(next).unwrap();

        assert!(
            safe_search.load(Ordering::Relaxed),
            "safe search flag follows the setting"
        );
    }

    #[test]
    fn partial_file_fills_missing_fields_from_defaults() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"ipv6":true}"#).unwrap();

        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        let settings = store.get();
        assert!(settings.ipv6);
        // A field absent from the file falls back to the default.
        assert_eq!(settings.log_retention_days, 7);
        assert!(settings.uncloak_cname);
    }

    #[test]
    fn unparseable_file_is_an_error() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, "not json").unwrap();
        assert!(matches!(
            ConfigStore::load(&path, Settings::default(), sealer()),
            Err(ConfigError::Parse { .. })
        ));
    }

    #[test]
    fn upstream_mode_serialises_lowercase() {
        let json = serde_json::to_string(&UpstreamMode::Balanced).unwrap();
        assert_eq!(json, "\"balanced\"");
    }

    #[test]
    fn speed_profile_serialises_lowercase_and_defaults_to_balanced() {
        assert_eq!(SpeedProfile::default(), SpeedProfile::Balanced);
        assert_eq!(
            serde_json::to_string(&SpeedProfile::Speed).unwrap(),
            "\"speed\""
        );
        assert_eq!(
            serde_json::from_str::<SpeedProfile>("\"privacy\"").unwrap(),
            SpeedProfile::Privacy
        );
    }

    #[test]
    fn custom_upstreams_round_trip_through_json() {
        let settings = Settings {
            custom_upstreams_enabled: true,
            custom_upstreams: vec![
                CustomUpstream {
                    address: "9.9.9.9".to_owned(),
                    port: None,
                    transport: CustomTransport::Dot,
                    server_name: Some("dns.quad9.net".to_owned()),
                    path: None,
                },
                CustomUpstream {
                    address: String::new(),
                    port: None,
                    transport: CustomTransport::Doh,
                    server_name: Some("dns.example.net".to_owned()),
                    path: Some("/custom".to_owned()),
                },
                CustomUpstream {
                    address: "192.168.1.1".to_owned(),
                    port: Some(5353),
                    transport: CustomTransport::Plain,
                    server_name: None,
                    path: None,
                },
            ],
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        // camelCase field name and lowercase transport on the wire.
        assert!(json.contains("\"customUpstreamsEnabled\":true"));
        assert!(json.contains("\"path\":\"/custom\""), "{json}");
        assert!(json.contains("\"transport\":\"dot\""));
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
    }

    #[test]
    fn older_config_without_custom_upstreams_still_loads() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"ipv6":true,"speedProfile":"speed"}"#).unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        let settings = store.get();
        assert!(!settings.custom_upstreams_enabled, "defaults off");
        assert!(settings.custom_upstreams.is_empty());
        assert_eq!(settings.speed_profile, SpeedProfile::Speed);
        // Fields added later also fall back to their defaults.
        assert_eq!(settings.instance_name, "JustDNS");
    }

    #[test]
    fn recursive_mode_defaults_off_and_round_trips() {
        let old: Settings = serde_json::from_str(r#"{"ipv6":true}"#).unwrap();
        assert!(!old.recursive_enabled, "aeltere Config: aus");
        assert!(!old.recursive_fallback, "Fallback standardmaessig aus");

        let on = Settings {
            recursive_enabled: true,
            recursive_fallback: true,
            ..Settings::default()
        };
        let json = serde_json::to_string(&on).unwrap();
        assert!(json.contains("\"recursiveEnabled\":true"));
        assert!(json.contains("\"recursiveFallback\":true"));
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, on);
    }

    #[test]
    fn a_config_with_the_retired_block_level_field_still_loads() {
        // Older files carried a `blockLevel`; it is gone now, and serde ignores
        // the unknown field rather than failing the load.
        let (_dir, path) = temp_path();
        std::fs::write(
            &path,
            r#"{"blockLevel":"extreme","instanceName":"Heimnetz"}"#,
        )
        .unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert_eq!(store.get().instance_name, "Heimnetz");
    }

    #[test]
    fn instance_name_round_trips() {
        let settings = Settings {
            instance_name: "Heimnetz".to_owned(),
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"instanceName\":\"Heimnetz\""));
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
    }

    #[test]
    fn block_response_round_trips_and_defaults_to_null_ip() {
        assert_eq!(Settings::default().block_response, BlockResponse::NullIp);
        let settings = Settings {
            block_response: BlockResponse::NxDomain,
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"blockResponse\":\"nx-domain\""), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
        // The default serialises as the kebab-case null-ip.
        assert!(
            serde_json::to_string(&Settings::default())
                .unwrap()
                .contains("\"blockResponse\":\"null-ip\"")
        );
    }

    #[test]
    fn older_config_without_block_response_defaults_to_null_ip() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"ipv6":true}"#).unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert_eq!(store.get().block_response, BlockResponse::NullIp);
    }

    #[test]
    fn active_window_defaults_and_round_trips() {
        assert_eq!(Settings::default().active_window_secs, 300);
        // A file written before this field existed loads with the default.
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"ipv6":true}"#).unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert_eq!(store.get().active_window_secs, 300);

        let settings = Settings {
            active_window_secs: 600,
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"activeWindowSecs\":600"), "{json}");
        assert_eq!(
            serde_json::from_str::<Settings>(&json).unwrap(),
            settings,
            "round-trips through JSON"
        );
    }

    #[test]
    fn encrypted_dns_round_trips_and_defaults_off() {
        // Defaults: both endpoints off, empty hostname, self-signed.
        let defaults = Settings::default().encrypted_dns;
        assert!(!defaults.dot_enabled && !defaults.doh_enabled);
        assert!(defaults.hostname.is_empty());
        assert_eq!(defaults.cert_source, CertSource::SelfSigned);

        let settings = Settings {
            encrypted_dns: EncryptedDns {
                dot_enabled: true,
                doh_enabled: true,
                hostname: "dns.fritz.box".to_owned(),
                cert_source: CertSource::Uploaded,
                dot_cert_id: Some("cert-abc".to_owned()),
                doh_cert_id: None,
            },
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"encryptedDns\":{"), "{json}");
        assert!(json.contains("\"dotEnabled\":true"));
        assert!(json.contains("\"certSource\":\"uploaded\""), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
    }

    #[test]
    fn portal_server_defaults_empty_and_round_trips() {
        let defaults = Settings::default().portal;
        assert!(defaults.server_ipv4.is_empty());
        assert!(defaults.server_ipv6.is_empty());
        assert!(defaults.cert_id.is_none());
        assert!(!defaults.behind_reverse_proxy);

        let settings = Settings {
            portal: PortalServer {
                server_ipv4: "192.168.20.2".to_owned(),
                server_ipv6: String::new(),
                cert_id: Some("cert-xyz".to_owned()),
                behind_reverse_proxy: true,
            },
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"portal\":{"), "{json}");
        assert!(json.contains("\"serverIpv4\":\"192.168.20.2\""), "{json}");
        assert!(json.contains("\"behindReverseProxy\":true"), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
    }

    #[test]
    fn older_config_without_portal_loads_with_defaults() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"ipv6":true}"#).unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert!(store.get().portal.server_ipv4.is_empty());
    }

    #[test]
    fn old_block_page_settings_keep_the_server_address_and_certificate() {
        // Die Blockseite ist weg, ihre Server-Adressen gehoeren jetzt den Modulen.
        let settings: Settings = serde_json::from_str(
            r#"{"blockPage":{"enabled":true,"serverIpv4":"192.168.20.2","serverIpv6":"fd00::2","certId":"cert-xyz","behindReverseProxy":true,"title":"Gesperrt","message":"Nein","redirectUrl":"https://block.example.com"}}"#,
        )
        .unwrap();
        assert_eq!(settings.portal.server_ipv4, "192.168.20.2");
        assert_eq!(settings.portal.server_ipv6, "fd00::2");
        assert_eq!(settings.portal.cert_id.as_deref(), Some("cert-xyz"));
        assert!(settings.portal.behind_reverse_proxy);
    }

    #[test]
    fn an_existing_config_keeps_answering_public_clients() {
        // Neuinstallationen bekommen den Schalter per Seed auf an. Ein bestehendes
        // config.json darf davon nie beruehrt werden, sonst faellt ein absichtlich
        // oeffentlicher Resolver nach einem Update aus.
        let settings: Settings = serde_json::from_str(r#"{"instanceName":"Alt"}"#).unwrap();
        assert!(
            !settings.private_clients_only,
            "ein Feld, das die Datei nicht kennt, bleibt aus"
        );

        let (_dir, path) = temp_path();
        std::fs::write(&path, br#"{"instanceName":"Alt"}"#).unwrap();
        let seed = Settings {
            private_clients_only: true,
            ..Settings::default()
        };
        let store = ConfigStore::load(&path, seed, sealer()).unwrap();
        assert!(
            !store.get().private_clients_only,
            "der Seed darf eine vorhandene Datei nicht ueberschreiben"
        );
    }

    #[test]
    fn a_fresh_install_answers_only_private_clients() {
        // Gegenprobe: ohne Datei greift der Seed.
        let (_dir, path) = temp_path();
        let seed = Settings {
            private_clients_only: true,
            ..Settings::default()
        };
        let store = ConfigStore::load(&path, seed, sealer()).unwrap();
        assert!(store.get().private_clients_only);
    }

    #[test]
    fn notifications_default_off_and_round_trip() {
        let defaults = Settings::default().notifications;
        assert!(!defaults.enabled);
        assert!(defaults.webhook_url.is_empty());
        assert_eq!(defaults.webhook_format, WebhookFormat::Generic);
        // Sensible event defaults: deterministic alerts on, the heuristic off.
        assert!(defaults.on_node_down && defaults.on_update && defaults.on_cert_expiry);
        assert!(!defaults.on_device_spike);
        assert_eq!(defaults.cert_expiry_days, 14);

        let settings = Settings {
            notifications: Notifications {
                enabled: true,
                methods: Vec::new(),
                methods_migrated: true,
                webhook_url: "https://ntfy.sh/justdns".to_owned(),
                webhook_format: WebhookFormat::Telegram,
                telegram_chat_id: "12345".to_owned(),
                on_node_down: true,
                on_update: false,
                on_cert_expiry: true,
                on_device_spike: true,
                on_watched_geo: false,
                on_phishing: false,
                on_sync_outage: false,
                sync_outage_minutes: 30,
                cert_expiry_days: 7,
                spike_blocked_threshold: 250,
                spike_window_mins: 5,
            },
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"notifications\":{"), "{json}");
        assert!(json.contains("\"webhookFormat\":\"telegram\""), "{json}");
        assert!(json.contains("\"telegramChatId\":\"12345\""), "{json}");
        assert!(json.contains("\"spikeBlockedThreshold\":250"), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
    }

    #[test]
    fn legacy_webhook_becomes_a_method_once() {
        // A configuration written before methods existed: only the legacy fields.
        let mut old = Notifications {
            enabled: true,
            webhook_url: "https://hooks.example/abc".to_owned(),
            webhook_format: WebhookFormat::Slack,
            ..Default::default()
        };
        old.normalize();
        assert_eq!(old.methods.len(), 1);
        let first = &old.methods[0];
        assert_eq!(first.kind, MethodKind::Webhook);
        assert!(first.enabled);
        assert_eq!(first.webhook.url, "https://hooks.example/abc");
        assert_eq!(first.webhook.format, WebhookFormat::Slack);

        // Deleting that method must not resurrect it from the legacy fields.
        old.methods.clear();
        old.normalize();
        assert!(old.methods.is_empty());
        assert!(old.webhook_url.is_empty());
    }

    #[test]
    fn first_webhook_method_is_mirrored_for_older_nodes() {
        let mut cfg = Notifications {
            enabled: true,
            methods_migrated: true,
            methods: vec![
                Method {
                    id: "m2".to_owned(),
                    enabled: true,
                    kind: MethodKind::Mail,
                    mail: MailMethod {
                        host: "smtp.example.net".to_owned(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                Method {
                    id: "m1".to_owned(),
                    enabled: true,
                    kind: MethodKind::Webhook,
                    webhook: WebhookMethod {
                        format: WebhookFormat::Discord,
                        url: "https://discord.example/hook".to_owned(),
                        telegram_chat_id: String::new(),
                    },
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        cfg.normalize();
        // The mail method comes first in the list, but only a webhook can be mirrored.
        assert_eq!(cfg.webhook_url, "https://discord.example/hook");
        assert_eq!(cfg.webhook_format, WebhookFormat::Discord);

        // With the webhook gone the legacy field is cleared, so an older node
        // stops rather than keeps posting to a target that is no longer wanted.
        cfg.methods.retain(|m| m.kind == MethodKind::Mail);
        cfg.normalize();
        assert!(cfg.webhook_url.is_empty());
    }

    #[test]
    fn active_methods_follow_both_switches() {
        let method = |id: &str, on: bool| Method {
            id: id.to_owned(),
            enabled: on,
            ..Default::default()
        };
        let mut cfg = Notifications {
            enabled: true,
            methods_migrated: true,
            methods: vec![method("a", true), method("b", false), method("c", true)],
            ..Default::default()
        };
        let ids: Vec<_> = cfg.active_methods().map(|m| m.id.clone()).collect();
        assert_eq!(ids, ["a", "c"]);

        // Master switch off: nothing sends, whatever the single switches say.
        cfg.enabled = false;
        assert_eq!(cfg.active_methods().count(), 0);
    }

    #[test]
    fn provider_templates_cover_every_name_but_custom() {
        for provider in MailProvider::all() {
            let template = provider.template();
            if *provider == MailProvider::Custom {
                assert!(template.is_none());
                continue;
            }
            let template = template.expect("known provider has a template");
            assert!(!template.host.is_empty());
            // A provider that templates port 465 must mean implicit TLS, and 587
            // must mean STARTTLS — a mismatched pair would never connect.
            match template.port {
                465 => assert_eq!(template.security, MailSecurity::Tls),
                587 => assert_eq!(template.security, MailSecurity::Starttls),
                other => panic!("unexpected submission port {other}"),
            }
        }
    }

    #[test]
    fn cluster_defaults_unset_and_round_trips() {
        // No primary designated by default — every node stays writable.
        assert!(Settings::default().cluster.primary_node_id.is_empty());
        assert_eq!(Settings::default().cluster.primary_set_at_ms, 0);

        let settings = Settings {
            cluster: Cluster {
                primary_node_id: "node-abc".to_owned(),
                primary_set_at_ms: 1_700_000_000_000,
                ..Default::default()
            },
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"cluster\":{"), "{json}");
        assert!(json.contains("\"primaryNodeId\":\"node-abc\""), "{json}");
        assert!(json.contains("\"primarySetAtMs\":1700000000000"), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
    }

    #[test]
    fn older_config_without_cluster_loads_with_defaults() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"ipv6":true}"#).unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert!(store.get().cluster.primary_node_id.is_empty());
        assert_eq!(store.get().cluster.primary_set_at_ms, 0);
    }

    #[test]
    fn older_config_with_primary_but_no_set_at_loads_zero() {
        // A config written before the set-at field existed carries only the id; it
        // must load with set_at 0 so it is never confused with a fresh designation.
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"cluster":{"primaryNodeId":"node-xyz"}}"#).unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert_eq!(store.get().cluster.primary_node_id, "node-xyz");
        assert_eq!(store.get().cluster.primary_set_at_ms, 0);
    }

    #[test]
    fn older_config_without_notifications_loads_with_defaults() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"ipv6":true}"#).unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert!(!store.get().notifications.enabled);
    }

    #[test]
    fn older_config_without_encrypted_dns_loads_with_defaults() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"ipv6":true}"#).unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        let encrypted = store.get().encrypted_dns;
        assert!(!encrypted.dot_enabled && !encrypted.doh_enabled);
        assert_eq!(encrypted.cert_source, CertSource::SelfSigned);
    }

    #[test]
    fn require_mfa_defaults_off_and_round_trips() {
        assert!(!Settings::default().require_mfa);
        // A file written before this field existed loads with the default.
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"ipv6":true}"#).unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert!(!store.get().require_mfa);

        let settings = Settings {
            require_mfa: true,
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"requireMfa\":true"), "{json}");
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
    }

    #[test]
    fn set_publishes_the_block_null_ip_flag_live() {
        let (_dir, path) = temp_path();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        let flag = store.block_null_ip_flag();
        // Default is null-ip, so the flag starts true.
        assert!(flag.load(Ordering::Relaxed));

        let mut next = store.get();
        next.block_response = BlockResponse::NxDomain;
        store.set(next).unwrap();
        assert!(!flag.load(Ordering::Relaxed), "flag follows the setting");
    }

    #[test]
    fn block_ttl_defaults_and_follows_the_setting() {
        assert_eq!(Settings::default().block_ttl_secs, 10);
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"ipv6":true}"#).unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert_eq!(store.get().block_ttl_secs, 10);
        let ttl = store.block_ttl_value();
        assert_eq!(ttl.load(Ordering::Relaxed), 10);

        let mut next = store.get();
        next.block_ttl_secs = 60;
        store.set(next).unwrap();
        assert_eq!(ttl.load(Ordering::Relaxed), 60);
        let json = serde_json::to_string(&store.get()).unwrap();
        assert!(json.contains("\"blockTtlSecs\":60"), "{json}");
    }

    #[test]
    fn set_publishes_the_query_log_flag_live() {
        let (_dir, path) = temp_path();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        let flag = store.query_log_flag();
        // Default records queries, so the flag starts true.
        assert!(flag.load(Ordering::Relaxed));

        let mut next = store.get();
        next.query_log = false;
        store.set(next).unwrap();
        assert!(!flag.load(Ordering::Relaxed), "flag follows the setting");
    }

    #[test]
    fn concurrent_updates_never_lose_a_change() {
        let (_dir, path) = temp_path();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let store = store.clone();
                std::thread::spawn(move || {
                    for _ in 0..25 {
                        store.update(|s| s.backup_sync.last_run_ms += 1).unwrap();
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(store.get().backup_sync.last_run_ms, 200);
        // Disk matches memory and no temp files are left behind.
        let reloaded = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        assert_eq!(reloaded.get().backup_sync.last_run_ms, 200);
        let leftovers = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
            .count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn set_runs_the_on_change_callback_with_the_new_settings() {
        use std::sync::atomic::AtomicU8;

        let (_dir, path) = temp_path();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();

        // The callback records the profile it was handed, so the test can see it
        // ran with the just-set settings rather than the old ones.
        let seen = Arc::new(AtomicU8::new(0));
        let sink = seen.clone();
        store.on_change(move |settings| {
            let code = match settings.speed_profile {
                SpeedProfile::Privacy => 1,
                SpeedProfile::Balanced => 2,
                SpeedProfile::Speed => 3,
            };
            sink.store(code, Ordering::Relaxed);
        });

        let mut next = store.get();
        next.speed_profile = SpeedProfile::Speed;
        store.set(next).unwrap();

        assert_eq!(
            seen.load(Ordering::Relaxed),
            3,
            "callback saw the new profile"
        );
    }

    #[test]
    fn geo_watch_defaults_empty_and_round_trips() {
        assert!(Settings::default().geo_watch.countries.is_empty());
        assert!(Settings::default().geo_watch.asns.is_empty());
        assert!(!Settings::default().notifications.on_watched_geo);

        let mut settings = Settings {
            geo_watch: GeoWatch {
                countries: vec!["ru".to_owned(), "cn".to_owned()],
                asns: vec![13335],
            },
            ..Default::default()
        };
        settings.notifications.on_watched_geo = true;
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("geoWatch") && json.contains("onWatchedGeo"));
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.geo_watch.countries, vec!["ru", "cn"]);
        assert_eq!(back.geo_watch.asns, vec![13335]);
        assert!(back.notifications.on_watched_geo);

        // An older config without the fields still loads them as empty/off.
        let legacy: Settings = serde_json::from_str(r#"{"instanceName":"Old"}"#).unwrap();
        assert!(legacy.geo_watch.countries.is_empty());
        assert!(!legacy.notifications.on_watched_geo);
    }

    #[test]
    fn backup_sync_defaults_off_and_round_trips() {
        let defaults = Settings::default().backup_sync;
        assert!(!defaults.enabled);
        assert_eq!(defaults.protocol, BackupProtocol::Smb);
        assert_eq!(defaults.interval_hours, 24);
        assert_eq!(defaults.keep, 14);
        assert!(defaults.last_run_ms == 0 && !defaults.last_ok);

        let settings = Settings {
            backup_sync: BackupSync {
                enabled: true,
                protocol: BackupProtocol::Nfs,
                host: "192.168.20.40".to_owned(),
                share: "backups".to_owned(),
                backup_password: "pw".to_owned(),
                interval_hours: 12,
                keep: 7,
                ..Default::default()
            },
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("backupSync") && json.contains("intervalHours"));
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.backup_sync.protocol, BackupProtocol::Nfs);
        assert_eq!(back.backup_sync.keep, 7);
        assert!(back.backup_sync.enabled);

        // An older config without the field still loads it off, with defaults.
        let legacy: Settings = serde_json::from_str(r#"{"instanceName":"Old"}"#).unwrap();
        assert!(!legacy.backup_sync.enabled);
        assert_eq!(legacy.backup_sync.interval_hours, 24);
    }

    #[test]
    fn modules_default_off_and_round_trip() {
        let defaults = Settings::default().modules;
        assert!(!defaults.privacy.enabled, "modules ship off");
        assert_eq!(
            defaults.privacy.chaff_intensity, 15,
            "gentle base rate when first enabled"
        );

        let settings = Settings {
            modules: Modules {
                privacy: PrivacyModule {
                    enabled: true,
                    chaff_intensity: 40,
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("modules") && json.contains("chaffIntensity"));
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert!(back.modules.privacy.enabled);
        assert_eq!(back.modules.privacy.chaff_intensity, 40);

        // An older config without the field still loads the module off.
        let legacy: Settings = serde_json::from_str(r#"{"instanceName":"Old"}"#).unwrap();
        assert!(!legacy.modules.privacy.enabled);
        assert_eq!(legacy.modules.privacy.chaff_intensity, 15);
    }

    #[test]
    fn phishing_defaults_off_and_round_trips() {
        let defaults = Settings::default().phishing;
        assert!(!defaults.enabled);
        assert!(!defaults.nrd_enabled);
        assert!(!defaults.online_check, "online check is opt-in");
        assert_eq!(defaults.homoglyph_mode, PhishingMode::Warn);
        assert_eq!(defaults.nrd_mode, PhishingMode::Warn);
        assert_eq!(defaults.nrd_window, NrdWindow::Days30);
        assert_eq!(defaults.online_trigger, OnlineTrigger::OnSuspicion);
        assert!(defaults.brands.is_empty() && defaults.disabled_builtin_brands.is_empty());
        assert!(!Settings::default().notifications.on_phishing);

        let mut settings = Settings {
            phishing: Phishing {
                enabled: true,
                homoglyph_mode: PhishingMode::Block,
                brands: vec!["meine-firma.at".to_owned()],
                disabled_builtin_brands: vec!["netflix".to_owned()],
                nrd_enabled: true,
                nrd_mode: PhishingMode::Warn,
                nrd_window: NrdWindow::Days14,
                online_check: true,
                online_trigger: OnlineTrigger::EveryUnknown,
            },
            ..Default::default()
        };
        settings.notifications.on_phishing = true;

        let json = serde_json::to_string(&settings).unwrap();
        // camelCase field, lowercase mode, kebab-case trigger on the wire.
        assert!(json.contains("\"phishing\":{"), "{json}");
        assert!(json.contains("\"homoglyphMode\":\"block\""), "{json}");
        assert!(json.contains("\"nrdWindow\":\"days14\""), "{json}");
        assert!(
            json.contains("\"onlineTrigger\":\"every-unknown\""),
            "{json}"
        );
        assert!(json.contains("\"onPhishing\":true"), "{json}");

        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
    }

    #[test]
    fn older_config_without_phishing_loads_with_defaults() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, r#"{"ipv6":true}"#).unwrap();
        let store = ConfigStore::load(&path, Settings::default(), sealer()).unwrap();
        let phishing = store.get().phishing;
        assert!(!phishing.enabled && !phishing.nrd_enabled && !phishing.online_check);
        assert!(!store.get().notifications.on_phishing);
    }

    #[test]
    fn older_config_without_forwarding_loads_with_defaults() {
        // A v0.52 file: modules carry only privacy, no forwarding block at all.
        let json = r#"{"blockAdsTrackers":true,"modules":{"privacy":{"enabled":true,"chaffIntensity":15}}}"#;
        let settings: Settings = serde_json::from_str(json).unwrap();
        assert!(settings.modules.privacy.enabled);
        assert!(!settings.modules.conditional_forwarding.enabled);
        assert!(settings.forwarding.rules.is_empty());
    }

    #[test]
    fn forward_rule_round_trips_in_camel_case_with_defaults() {
        let json = r#"{"forwarding":{"rules":[{"id":"r1","kind":"network","network":"192.168.20.0/24","targets":[{"protocol":"dot","address":"10.0.0.53","serverName":"dns.lan"}]}]},"modules":{"conditionalForwarding":{"enabled":true}}}"#;
        let settings: Settings = serde_json::from_str(json).unwrap();
        assert!(settings.modules.conditional_forwarding.enabled);
        let rule = &settings.forwarding.rules[0];
        assert_eq!(rule.kind, ForwardKind::Network);
        assert!(rule.enabled && rule.filter && rule.names_in_log && !rule.dnssec);
        assert_eq!(rule.targets[0].protocol, ForwardProtocol::Dot);
        assert_eq!(rule.targets[0].server_name.as_deref(), Some("dns.lan"));
        let out = serde_json::to_string(&settings).unwrap();
        assert!(out.contains("\"namesInLog\":true"), "{out}");
        assert!(
            out.contains("\"conditionalForwarding\":{\"enabled\":true}"),
            "{out}"
        );
        let back: Settings = serde_json::from_str(&out).unwrap();
        assert_eq!(back, settings);
    }
}
