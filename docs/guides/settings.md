# Settings

*A German version of this guide is in [settings.de.md](settings.de.md).*

The **Settings** page is where you set JustDNS's global behaviour — the baseline that
applies to your whole network. (To make exceptions per device or group, see
[policies](policies.md).) Changes are saved automatically a moment after you make
them, on top of the latest stored settings; only what you changed is sent, so a save
never resets other settings.

The page has a category list on the left, grouped into **General** and
**DNS**, with a search field above it. At the bottom of the list sits the **Expert
mode** switch (a per-browser preference): it reveals the technical categories
**Encryption**, **Network**, **Cache** and **Logging**, and the **Selection mode** of
the upstream resolvers.

## Protection

*What is filtered for every device on the network.*

- **Name of this instance**: a label shown in the top bar, handy if you run more
  than one JustDNS. Display only; it does not affect filtering. Default: JustDNS.
- **Time zone for schedules**: the time zone in which [schedule](schedules.md)
  windows are evaluated. Default: UTC.
- **Enforce safe search**: force Google, YouTube, Bing and DuckDuckGo to their
  filtered endpoints, network-wide. Off by default.
- **Uncloak CNAME tracking**: block a query when the name itself is allowed but its
  CNAME target is on a configured block list (own list or subscription). Some trackers
  hide on a first-party-looking subdomain (for example `metrics.shop.com`) whose CNAME
  points at the tracker, so the queried name is on no block list and slips through;
  this closes that gap. Without a block list nothing happens. On by default. It only inspects the records an answer already carries, so it adds no extra
  lookup.
- **Answer for blocked domains**: what a blocked name answers with:
  - **Null IP (0.0.0.0)** (`0.0.0.0` / `::`): the default; the device gets a dead
    address.
  - **NXDOMAIN**: the device is told the name does not exist.

  Most setups are fine with Null IP; see the technical note for when NXDOMAIN helps.

> Only configured lists block, without a list everything resolves. Your block lists
> and feed subscriptions are under [Lists](lists.md).

## Module web server

The shared web server on ports 80 and 443 that [JustHome](justhome.md) serves its pages
on and [JustPort](justport.md) its reverse proxy.

- **This node's IPv4** and **This node's IPv6**: the address this node answers its module
  names with. Detected during setup; you only need to enter it when the node has several
  network cards or sits behind Docker.
- **Behind your own reverse proxy**: this node then serves plain HTTP and trusts the
  `X-Forwarded-Host` and `X-Forwarded-For` headers. Only switch it on with a proxy
  actually in front.
- **Certificate**: which certificate from the [store](certificates.md) is served on port
  443. With no selection JustDNS uses the default certificate.

In a cluster the address stays node-local, the certificate selection is shared.

## Backup & restore

**Download backup** saves the whole configuration to an encrypted file, **Restore
from backup** brings one back, and **Automatic backup** copies backups to a share on a
schedule. See [Backup & restore](backup.md).

## Notifications

**Send notifications** pushes webhook alerts (generic JSON, ntfy, Slack, Discord or
Telegram) for **Node down / back up**, **Update available**, **Certificate expiring**,
**Device traffic spike** and **Watched country/network contacted**. See
[Notifications & alerts](notifications.md).

## Modules

The switches for all modules live in their own tab **Modules → Overview** (admins only). Below it the pages of the switched on Just* modules appear (JustHome, JustPort, JustZone, JustConnect, JustACME). A switch saves right away.

Opt-in feature sets that stay dormant until switched on. The **Privacy** module makes
cross-device tracking profiles visible and can generate DNS noise against profiling;
once on, it links to its page. See [Privacy dashboard](privacy-trackers.md). The **Conditional Forwarding** module sends zones and networks to your own DNS servers; once on, its page appears in the menu. See [Conditional forwarding](conditional-forwarding.md). The **JustHome** module builds start pages for your home network under their own address. See [JustHome](justhome.md). The **JustPort** module gives services in your home network short names like `kino.justdns` instead of IP and port. See [JustPort](justport.md). The **JustZone** module answers your own zones with wildcards, TTL per entry and CNAME. See [JustZone](justzone.md). The **JustACME** module gets certificates from Let's Encrypt or ZeroSSL via DNS-01 and renews them, auto renew switchable per certificate. See [JustACME](justacme.md).

## Upstream resolvers

- **Resolve yourself**: **Recursive resolution** asks the root servers and the
  responsible name servers directly instead of forwarding to upstream resolvers.
  **Fall back to upstreams on errors** (off by default) lets the resolvers below step in
  when resolving yourself fails. See [Recursive resolution](recursive-dns.md).
- **Use my own resolvers**: switch this on to use your own resolvers instead of the
  profile's servers. Each entry has a transport (plain DNS, DNS-over-TLS (DoT) or
  DNS-over-HTTPS (DoH)):
  - **Plaintext**: IP address, e.g. `9.9.9.9`.
  - **DoT**: hostname, optionally with a port, e.g. `dns.quad9.net` or
    `dns.example.net:8853`.
  - **DoH**: URL including its path, e.g. `https://dns.quad9.net/dns-query` or
    `https://dns.example.net/custom-path`. Without a path `/dns-query` is used.

  For DoT and DoH the IP is optional. Without it JustDNS resolves the hostname
  itself (bootstrap), through the profile servers or `JUSTDNS_UPSTREAMS`, never
  through the listed server itself. The addresses are checked again every 30
  minutes and on every change, up to two IPs per hostname are used (IPv6 only when there is no IPv4). While a
  hostname is not resolved yet the entry is skipped; if no entry is usable, the
  profile servers stay active. **Test** works without an IP too.
- **Speed profile** (shown while your own resolvers are off): one switch that
  balances privacy against speed: **Privacy**, **Balanced** (recommended) or
  **Speed**. It picks the resolvers and how eagerly answers are cached. Below it,
  **Resolvers in this profile** lists the servers in use, tagged DoT or plaintext.
- **Selection mode** (expert mode): how one of the configured resolvers is chosen:
  **Fastest answer (racing)** (the default), **In order (fallback)**,
  **Load-balanced** or **Rule-based**. Leave it on the default unless you know you
  want something else.

## Encryption

*Expert mode.* Two groups:

- **Your devices → JustDNS**: let your devices reach JustDNS over
  **DNS-over-TLS (DoT)** and **DNS-over-HTTPS (DoH)**, with a **Hostname** and a
  certificate for each. See [Encrypted client DNS](encrypted-dns.md).
- **JustDNS → upstream resolvers**: **Encrypt upstream** talks to your resolvers over
  DNS-over-TLS instead of plain DNS, so your lookups are private in transit. On by
  default.

## Network

*Expert mode.*

- **Private networks only**: refuse DNS queries from public IP addresses. When
  enabled, JustDNS only answers queries from private ranges (10.0.0.0/8,
  172.16.0.0/12, 192.168.0.0/16, loopback, link-local, IPv6 ULA). Prevents the
  instance from being abused as an open resolver, which is required in the EU when
  the DNS port is reachable from the internet. On for a fresh install. An existing
  install keeps its own setting, so a deliberately public resolver does not go dark
  after an update.
- **Listen on IPv6**: binds every listener on `[::]` (dual-stack) instead of
  `0.0.0.0`, so IPv6-only devices on the network can reach JustDNS directly.
  The container must be reachable over IPv6. The default compose file uses
  `network_mode: host`, which covers this.
  Restart required. Explicit `JUSTDNS_*_LISTEN` environment variables take
  precedence.
- **IPv6 (AAAA answers)**: whether JustDNS answers AAAA (IPv6) queries. Off by
  default, so devices use IPv4.
- **Metrics token (Prometheus)**: the token that switches on `GET /metrics`. See
  [Prometheus metrics](metrics.md).

## Cache

*Expert mode.*

- **TTL of blocked answers**: how long devices cache a block answer, default 10
  seconds, allowed 0 to 3600. Applies to 0.0.0.0 or ::, NXDOMAIN and empty answers
  (NODATA). Empty answers and NXDOMAIN carry a SOA record with this
  value as its minimum, so they are not cached longer either. Short means an allow or
  pause takes effect on devices almost at once.
- **DNS cache size**: how much memory the DNS cache may use, default 64 MB,
  allowed 8 to 1024 MB. More cache means fewer upstream queries and faster
  answers, but costs RAM. A change requires a restart. Overridden by the
  environment variable `JUSTDNS_CACHE_CAPACITY` when set.
- **Clear DNS cache**: drop every cached answer now, so the next lookup for each
  name is fresh. Useful after changing lists or resolvers.

## Logging

*Expert mode.*

- **Query log**: whether JustDNS records each lookup (needed for the
  [query log](query-log.md) page and the statistics). On by default.
- **Retention**: how many days of history to keep (1 to 365, default 7) before old
  entries are dropped.
- **Active window**: how long after its last query a device still counts as "active"
  on the [Devices](devices.md) page (in minutes, default 5).

---

## For the technically curious

**Block response.** Null IP (`0.0.0.0` / `::`) returns a valid-but-dead A/AAAA answer,
so clients fail fast without a lookup error. NXDOMAIN signals "no such name", which
some clients and browsers handle more gracefully (no connection attempt at all), but
can make a few apps retry or behave oddly. Both are valid; Null IP is the safe
default.

**Speed profile vs. selection mode.** The speed profile is the single knob most people
use: it selects a resolver pool and cache aggressiveness (pre-fetching, serve-stale).
The selection mode (`upstreamMode`) is the finer control over *how* multiple
resolvers are used, racing them and taking the first answer (lowest latency),
fallback ordering, balancing, or rule-based selection. `encryptUpstream` upgrades the
built-in pool to DoT; `customUpstreams` replaces the pool entirely with your own
entries, each with its own transport (plain / DoT / DoH), port and optional TLS server
name. A `JUSTDNS_UPSTREAMS` environment variable pins the pool instead, and the
profile then only tunes the cache.

**The cache.** Only genuine upstream answers are cached, and they are
client-independent, which is what lets per-client [policies](policies.md) share one
cache. Filtering, rewriting and Safe Search all run before the cache, so a blocked or
rewritten name never pollutes it. "Clear DNS cache" empties it immediately; a profile
change or a resolver change does not retroactively rewrite cached entries, so clear
the cache if you want an instant clean slate.

**Saving.** The page collects changes for a moment and sends only the changed fields
on top of the latest stored settings (re-read when older than a few seconds). The
server changes only the fields a request carries and keeps everything else, so a
save from one browser tab cannot switch off a setting changed elsewhere.

**Persistence.** All settings live in `config.json` on the `/data` volume, encrypted
with the master key from `/keys`, and are loaded on startup. Environment variables
such as `JUSTDNS_IPV6` only seed the file on the first start. Unknown fields are
ignored, so a config written by a newer or older build still loads, which is how
retired fields from earlier versions are silently dropped without breaking your file.
