# JustDNS Handbook

Step-by-step guides for everything JustDNS can do, in plain language. A German
version of this page is kept alongside it in [README.de.md](README.de.md).

Each guide explains **what a feature is**, **how to use it click by click**, and —
where a feature is more technical — adds a clearly marked **"For the technically
curious"** section with the mechanism and the edge cases, pitched at someone
comfortable with networking and DNS.

New to JustDNS? Start with [First-run setup](guides/setup.md), then
[The overview](guides/overview.md).

## Guides

| Guide | What it covers |
| --- | --- |
| [First-run setup](guides/setup.md) | The setup wizard, your admin account, logging in |
| [The overview](guides/overview.md) | The live dashboard: counters, graph, top clients |
| [The query log](guides/query-log.md) | What was asked, by which device, how it was answered |
| [Why a query was blocked (decision trace)](guides/decision-trace.md) | The reason tag and per-query trace of the stages that decided a block, with a one-click jump to the rule |
| [Privacy dashboard](guides/privacy-trackers.md) | See which companies each device talks to, with tracker lookups attributed to the organisation behind them |
| [Country & network of answers (GeoIP)](guides/geoip.md) | See the country and network (ASN) behind every answer, offline |
| [World map & watched networks](guides/world-map.md) | A world map of where your devices phone home; watch a country or network to flag and alert on it |
| [DNSSEC validation](guides/dnssec.md) | Check answer signatures and refuse tampered replies |
| [Recursive resolution](guides/recursive-dns.md) | Resolve from the root servers yourself instead of forwarding to an upstream, with optional fallback |
| [Phishing protection](guides/phishing.md) | Catch lookalike domains (confusable characters, Punycode) and newly registered domains, and warn or block as you choose |
| [Block & allow lists](guides/lists.md) | Subscribe to block lists, allow or block single domains |
| [Blocked services](guides/blocked-services.md) | Block whole services (TikTok, YouTube, …) with one switch, globally or per scope |
| [Conditional forwarding](guides/conditional-forwarding.md) | Send zones and networks to your own DNS servers (router, company, Tailscale), with names in the log |
| [JustHome](guides/justhome.md) | Start pages for your home network with their own address, designed right on the page, dock, login and reachability |
| [JustPort](guides/justport.md) | Short names like kino.justdns instead of IP and port: redirect for web pages, SRV for Minecraft |
| [JustZone](guides/justzone.md) | Your own zones with wildcards, TTL per entry and CNAME, unknown names passed on or NXDOMAIN |
| [JustACME](guides/justacme.md) | Real certificates from Let's Encrypt or ZeroSSL via DNS-01 (Cloudflare, deSEC, Hetzner, RFC 2136), wildcards included, auto renew per certificate |
| [JustConnect](guides/justconnect.md) | SSH to your devices in the browser, rights per JustDNS user, stored keys, host key check |
| [JustDHCP](guides/dhcp.md) | The built-in DHCPv4 server: multiple pools, fixed assignments, leases, DNS registration and events |
| [JustGeo](guides/justgeo.md) | Block DNS responses by country: world map, presets, CDN protection, GeoIP database with auto-update |
| [JustSpeed](guides/justspeed.md) | Periodic and manual speed tests with download, upload, latency, schedule and notification |
| [Devices](guides/devices.md) | Give your network's clients friendly names |
| [Theme](guides/design.md) | Four colour worlds for the interface, switched with one click, plus light and dark |
| [Per-device & per-group policies](guides/policies.md) | Give a device or a group its own filtering rules |
| [Schedules](guides/schedules.md) | Pause or tighten filtering on a recurring weekly timetable |
| [DNS rewrites & address objects](guides/rewrites.md) | Answer your own names from fixed addresses |
| [Encrypted client DNS (DoT & DoH)](guides/encrypted-dns.md) | Let your devices reach JustDNS over DNS-over-TLS and DNS-over-HTTPS |
| [Certificates](guides/certificates.md) | The named TLS certificate store that DoT, DoH and the module web server draw from |
| [Settings](guides/settings.md) | Resolvers, speed, block response, Safe Search, logging and more |
| [Users, roles & two-factor](guides/users-roles-mfa.md) | Add accounts, set what each may change, protect sign-ins with MFA, and create API tokens for integrations |
| [Browser hardening](guides/browser-hardening.md) | The HTTP security headers the dashboard sends, on by default |
| [Health](guides/health.md) | Container RAM, disk, DNS, version and updater of every node at a glance |
| [System & diagnostics](guides/system-logs.md) | Support bundle, current problems, timeline, reproduce an error and the diagnostic log |
| [Home Assistant](guides/home-assistant.md) | Show and control JustDNS in Home Assistant with the HACS integration and an API token |
| [Prometheus metrics](guides/metrics.md) | Expose operational figures at `/metrics` for an external monitoring stack |
| [Scheduled reports](guides/reports.md) | Daily or weekly summaries of DNS activity, viewed in-app and downloaded as HTML or CSV |
| [Notifications & alerts](guides/notifications.md) | Webhook alerts for a node going down, an update, an expiring certificate, a device spike or a watched country or network |
| [Import from Pi-hole and AdGuard](guides/uebernahme.md) | Bring blocklist subscriptions, block and allow rules and devices over from an existing install, live or from a file; it only adds, and never accounts or passwords |
| [Backup & restore](guides/backup.md) | Save your whole configuration to a file and bring it back |
| [JustDNS on the Raspberry Pi](guides/raspberry-pi.md) | Installing on a Pi with a 64-bit OS, which models fit |
| [JustDNS in an LXC without Docker](guides/lxc.md) | Installing as a systemd service in a Debian LXC, paths, updates, DHCP and port 53 |
| [Updating JustDNS](guides/updates.md) | Check GitHub and update in one click, with an automatic backup |
| [High availability](guides/high-availability.md) | Run up to eight nodes that stay in sync, so any one of them can answer |
| [Encryption at rest](guides/secrets-at-rest.md) | Your accounts and secret settings are encrypted on disk, automatically — a stolen volume or backup is useless without the key |
| [Installation](guides/installation.md) | Docker, Raspberry Pi, Unraid, Proxmox or NAS: the right path for your setup |
| [JustDNS in Docker](guides/docker.md) | Images, volumes, ports, Compose options and security settings |
| [Statistics](guides/stats.md) | Queries, cache ratio, blocks, upstream queries and latency over time |
| [Extended adblock syntax](guides/extended-syntax.md) | Exceptions with `@@` plus `$important`, `$dnstype` and `$denyallow` in blocklists |
| [JustDHCP](guides/dhcp.md) | The built-in DHCPv4 server: several pools, fixed assignments, leases and events |
| [JustConnect scripts](guides/justconnect-scripts.md) | Run commands on several servers at once and compare the results |
| [MCP connector](guides/mcp.md) | Give external tools read-only access |
| [Reset password and MFA](guides/password-reset.md) | Get back in from the command line or an environment variable |

## How filtering fits together

JustDNS answers every DNS question your network asks. For each question it walks a
short, fixed pipeline:

1. **Local rewrites** — if you defined your own answer for a name (see
   [rewrites](guides/rewrites.md)), it is returned straight away.
2. **Filtering**: the name is checked against the policy that applies to the
   client that asked. An **allow** always wins over a **block**. Which lists and
   rules apply depends on the client (see
   [policies](guides/policies.md)); by default every client gets the
   **global default policy** you set under [Lists](guides/lists.md). [Phishing protection](guides/phishing.md) in block
   mode refuses the name here too.
3. **Safe Search**: search engines are steered to their filtered endpoints.
4. **Cache & upstream** — anything not answered above is looked up at your
   resolvers and the answer is cached for next time.
5. **Answer checks:** a resolved answer is blocked after all when its CNAME
   points at a name on a configured block list (CNAME uncloaking) or one of its addresses is on a
   response-IP list.

The cache only ever holds real upstream answers, which are the same for everyone,
so per-device filtering costs nothing in speed.

To install or tune JustDNS through environment variables, see
[Running JustDNS in Docker](docker.md).
