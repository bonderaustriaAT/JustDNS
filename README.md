<p align="center"><img src="docs/assets/logo.svg" width="120" alt="JustDNS logo"></p>

<h1 align="center">JustDNS</h1>

**See which companies your devices phone home to, then block them. Self-hosted DNS, no cloud.**

<p align="center">
  <a href="https://www.justdns.justfuture.at"><img src="https://img.shields.io/badge/Website-www.justdns.justfuture.at-0e1a1a?style=for-the-badge&labelColor=3fd69a" alt="JustDNS website"></a>
  <a href="https://discord.gg/nbGQkjyz8B"><img src="https://img.shields.io/badge/Discord-Join_the_community-5865F2?style=for-the-badge&logo=discord&logoColor=white" alt="JustDNS on Discord"></a>
</p>

[![Release](https://img.shields.io/github/v/tag/bonderaustriaAT/JustDNS?label=release&sort=semver&color=2ea043)](https://github.com/bonderaustriaAT/JustDNS/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/bonderaustriaAT/JustDNS/image.yml?event=push&label=build)](https://github.com/bonderaustriaAT/JustDNS/actions/workflows/image.yml)
[![Container](https://img.shields.io/badge/container-ghcr.io-2496ED?logo=docker&logoColor=white)](https://github.com/bonderaustriaAT/JustDNS/pkgs/container/justdns)
[![License](https://img.shields.io/badge/license-AGPL--3.0-blue)](LICENSE)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-dea584?logo=rust&logoColor=white)](https://www.rust-lang.org)

*Read this in German: [README.de.md](README.de.md).*

JustDNS is a filtering DNS resolver you run yourself. Point your router at it and
every device's lookups pass through one place. What sets it apart: it does not
just list the domains it blocked, it attributes them to the **companies behind the
names** in plain language (this TV reached Google 240 times today), and shows on an
offline world map where answers resolve. Your block lists decide what gets blocked,
your chosen resolvers answer the rest over an encrypted connection, and nothing
leaves your box: no accounts, no cloud.

> Status: actively developed. Settings and details can still change between
> versions; the [changelog](CHANGELOG.md) lists every change.

<p align="center">
  <img src="docs/assets/dashboard.jpg" alt="The JustDNS overview: a 24-hour day clock of allowed and blocked queries, the busiest devices and the most blocked domains" width="820">
</p>

<p align="center">
  <img src="docs/assets/privacy-dashboard.jpg" alt="The privacy dashboard: which companies each device contacts, the blocked share, and a per-device breakdown" width="820">
</p>

<p align="center">
  <img src="docs/assets/world-map.jpg" alt="An offline world map shading each country by how many answers resolved into it, with the networks (ASNs) behind them" width="820">
</p>

## Highlights

- **See which companies your devices talk to.** A privacy dashboard attributes
  every lookup to the company behind it (advertising, analytics, social,
  fingerprinting), with a per-device breakdown and a world map of where answers
  resolve. One click blocks a company everywhere, or for a single device. It also
  ships a **DACH tracker list** (INFOnline/IVW, ÖWA) that international lists barely
  cover.
- **Blocks ads, trackers and malware** with block lists you pick, such as the curated
  [Hagezi](https://github.com/hagezi/dns-blocklists) lists from the catalogue. Nothing
  is blocked until you turn a list on. Add your own allow/block entries or list
  subscriptions any time, and give any **device or group** its own rules on top.
- **Blocks bad answers, not just bad names.** A response-IP list refuses any answer
  that resolves to a known-bad address (IPv4 and CIDR), so a name whose address is
  malicious is stopped even when the name itself is on no list. Ships the **JustDNS
  Threat-IPs** list from our own honeypot network, and takes your own IP lists by URL.
- **Phishing protection.** Real-time detection flags phishing domains and blocks
  them before the page loads. A page-analysis engine inspects landing pages on demand
  and shows a risk breakdown.
- **Runs as a cluster, not a single point of failure.** Mesh **up to eight equal
  nodes** that stay in sync — change anything on any node and it flows to the rest.
  Take one down to reboot or update and the network never notices, and a **rolling
  cluster update** moves every node to a new version one at a time, with no DNS
  outage. Off by default; turn it on when you want it.
- **Private by default.** Ships with privacy-friendly EU resolvers (DNS4EU,
  Quad9) over **DNS-over-TLS**, raced for speed. Swap in your own resolvers —
  plaintext, DoT or DoH — or pick a **Privacy / Balanced / Speed** profile.
- **Fast.** A response cache with pre-fetching and serve-stale, plus warm
  encrypted connections, keeps repeat lookups near-instant.
- **Local rewrites.** Answer your own names from fixed addresses (A / AAAA) —
  handy for a NAS, a homelab box or split-horizon setups.
- **Local DNS zones.** JustZone serves full forward and reverse zones from your
  node, with SOA, NS, A, AAAA, CNAME, MX, TXT and SRV records.
- **Safe Search.** Force Google, YouTube, Bing and DuckDuckGo to their filtered
  endpoints, network-wide.
- **Conditional forwarding.** Route queries for selected domains to a different
  resolver — useful for split-DNS with an internal Active Directory or VPN.
- **See everything.** A live dashboard and a searchable query log (what was
  asked, by which device, how it was answered, and what it resolved to).
  Statistics and reports break down traffic by hour, device, domain and answer
  type. An audit log records every configuration change.
- **Schedules.** Time-based rules that enable or disable protection, block lists
  or services on a schedule — homework time, bedtime, office hours.
- **Modules.** JustHome turns each device's start page into a customisable
  launch pad. JustPort is a built-in reverse proxy with per-host TLS (local CA)
  and access control. JustConnect opens SSH sessions in the browser.
  JustACME obtains and renews certificates via ACME (DNS-01).
- **Home Assistant.** A HACS integration shows queries, blocks and node state in Home
  Assistant and adds a protection switch, pause buttons and services for automations,
  signed in with a revocable API token. See [Home Assistant](docs/guides/home-assistant.md).
- **Per-device & per-group policies.** Give a single device or a whole group its
  own block lists and allow/block rules. Rules stack — global default → group →
  device — so you only set what differs.
- **Hardened for real use.** DNSSEC validation, user accounts with **roles and
  TOTP two-factor**, and every secret (password hashes, TOTP keys, recovery codes)
  **encrypted at rest**. A named TLS certificate store serves the dashboard, the
  module web server and encrypted DNS.
- **Health & system page.** Live RAM, storage and uptime at a glance, with the
  one-click updater and system logs.
- **Guided setup.** A first-run wizard walks you through the admin account,
  resolvers and log retention. Interface in **German and English**.

## A look inside

<table>
  <tr>
    <td width="33%" valign="top">
      <img src="docs/assets/query-log.jpg" alt="The query log with source filters"><br>
      <sub><b>Query log</b>: every lookup, which device asked and how it was answered, with live filters.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/blocked-services.jpg" alt="The blocked-services catalogue"><br>
      <sub><b>Blocked services</b>: switch off whole services (TikTok, YouTube, …) globally or per device.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/devices.jpg" alt="The devices page with each device's blocked share of the last 24 hours"><br>
      <sub><b>Devices</b>: every device with its lookups and its blocked share of the last 24 hours.</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <img src="docs/assets/lists.jpg" alt="The curated block lists with today's hits per active list"><br>
      <sub><b>Block lists</b>: curated lists switched on with one click, each active list shows its hits today.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/lists-presets.jpg" alt="The ready-made lists catalogue"><br>
      <sub><b>Ready-made lists</b>: a curated catalogue of block lists — Hagezi, Threat-IPs, NRD, DACH — enabled with one click.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/rewrites.jpg" alt="DNS rewrites pointing local names to fixed addresses"><br>
      <sub><b>DNS rewrites</b>: answer your own names from fixed addresses — NAS, printer, homelab.</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <img src="docs/assets/modules.jpg" alt="The modules page listing JustHome, JustPort, JustZone, JustConnect and more"><br>
      <sub><b>Modules</b>: JustHome, JustPort, JustZone, JustConnect and JustACME — each enabled when you need it.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/protection.jpg" alt="The protection page with Privacy, DNSSEC, Phishing and Blocked services tabs"><br>
      <sub><b>Protection</b>: privacy dashboard, DNSSEC validation, phishing protection and blocked services in one place.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/settings-notifications.jpg" alt="The notifications settings section"><br>
      <sub><b>Notifications</b>: webhook alerts for a node down, an update, an expiring certificate, a device spike or a watched country or network.</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <img src="docs/assets/health.jpg" alt="The system and diagnostics page"><br>
      <sub><b>System & diagnostics</b>: update channel, version check and support bundle.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/ha.jpg" alt="The high-availability settings"><br>
      <sub><b>High availability</b>: mesh up to eight equal nodes — change anything on any node and it flows to the rest.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/dashboard-dark.jpg" alt="The overview in the dark theme"><br>
      <sub><b>Dark theme</b>: light and dark theme, following the system or set by hand.</sub>
    </td>
  </tr>
</table>

## How it compares

JustDNS plays in the same space as Pi-hole, AdGuard Home, Node64 and Numa. Here
is where it differs. Node64 is a multi-purpose home server; DNS64 is one of its
modules and requires a separate Node64 installation. Numa is a Rust-based DNS
resolver with caching, ad blocking and a local service proxy (.numa domains).

| | **JustDNS** | **Pi-hole** | **AdGuard Home** | **Node64 DNS64** | **Numa** |
|---|---|---|---|---|---|
| **Visibility & control** | | | | | |
| Company privacy dashboard + world map | ✅ | ❌ | ❌ | ❌ | ❌ |
| Block companies with one click | ✅ global or per device | ❌ | ❌ | ❌ | ❌ |
| Phishing detection + page analysis | ✅ real-time | ❌ | ❌ | ❌ | ❌ |
| Response-IP blocklists (IPv4 + CIDR) | ✅ + own threat IPs | ❌ | ❌ | ❌ | ❌ |
| **DNS filtering** | | | | | |
| Blocklist catalogue | ✅ | ✅ | ✅ | ✅ | ⚠️ Hagezi Pro fixed |
| Per-device / group rules | ✅ | ⚠️ limited | ✅ | ✅ | ⚠️ CIDR, config only |
| Schedules (time-based rules) | ✅ | ❌ | ✅ | ❌ | ❌ |
| Encrypted upstream (DoT/DoH) | ✅ default | ⚠️ add-on | ✅ | ✅ | ✅ DoT/DoH/ODoH |
| DNSSEC validation | ✅ | ✅ | ✅ | ✅ | ⚠️ recursive only |
| Local DNS zones (SOA, MX, SRV) | ✅ JustZone | ❌ | ❌ | ✅ | ❌ |
| DHCP server | ✅ | ✅ | ✅ | ✅ | ❌ |
| **High availability** | | | | | |
| Native multi-node HA | ✅ mesh, up to 8 nodes | ⚠️ third-party | ❌ | ✅ | ❌ |
| Rolling update, no DNS outage | ✅ | ❌ | ✅ | ✅ | ❌ |
| **Security** | | | | | |
| Users + roles + TOTP | ✅ | ⚠️ single password | ❌ | ✅ | ⚠️ token, no roles |
| Secrets encrypted at rest | ✅ | ❌ | ❌ | ✅ | ❌ |
| **Built-in modules** | | | | | |
| Reverse proxy + local CA | ✅ JustPort | ❌ | ❌ | ✅ | ⚠️ .numa proxy + local CA |
| SSH in the browser | ✅ JustConnect | ❌ | ❌ | ❌ | ❌ |
| ACME / Let's Encrypt | ✅ JustACME | ❌ | ❌ | ✅ | ❌ |
| Home Assistant integration | ✅ | ❌ | ✅ | ✅ | ❌ |
| **Platform** | | | | | |
| Full German UI + handbook | ✅ | ⚠️ partial | ⚠️ partial | ✅ | ❌ |
| One-click update | ✅ | ⚠️ CLI | ✅ | ✅ | ❌ |
| Open source | ✅ AGPL-3.0 | ✅ EUPL | ✅ GPL-3.0 | ✅ Apache-2.0 | ✅ MIT |
| Cloud-free, no account needed | ✅ | ✅ | ✅ | ⚠️ optional ipv64 key | ✅ |

All five are solid projects. Pi-hole and AdGuard Home have the biggest
communities and the longest track records. Numa is a lightweight Rust single
binary aimed at developers and local service routing. Reach for JustDNS when you
want **native HA with failover across up to eight nodes**, real accounts and 2FA,
encrypted secrets, and a fully German interface out of the box.

## Quick start (Docker)

The recommended install is the two-container bundle in [`deploy/`](deploy): the
**resolver + web UI**, plus a tiny **updater sidecar** that gives you one-click
updates from the dashboard. The main process never touches the Docker socket — only
the sidecar does — so updating stays safe. Both images are pulled from the public
GitHub Container Registry, so there is nothing to build.

**Prerequisite:** Docker Engine with the Compose plugin. If it is not installed yet,
follow the official guide for your system:
[Debian](https://docs.docker.com/engine/install/debian/),
[Ubuntu](https://docs.docker.com/engine/install/ubuntu/),
[other Linux distributions](https://docs.docker.com/engine/install/).
Afterwards see [post-installation steps](https://docs.docker.com/engine/install/linux-postinstall/)
(run Docker without `sudo`, start on boot). Check with `docker compose version`.

From a checkout of this repository:

```bash
cd deploy
cp .env.example .env     # optional: pin a version, set a metrics token
docker compose up -d
```

The `docker-compose.yml` in the repository root is the same file (with the updater), so
`docker compose up -d` works there too. Use only one of the two, both are named `justdns`.

No checkout? Grab the two files straight from GitHub and start them anywhere:

```bash
mkdir justdns && cd justdns
curl -fsSL https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/docker-compose.yml -o docker-compose.yml
curl -fsSL https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/.env.example -o .env
docker compose up -d
```

Then open **https://<your-host>:9443** and the setup wizard takes it from there. New
installs serve the dashboard over HTTPS; the self-signed certificate causes a browser
warning once, **http://<your-host>:8080** redirects there. Point a device's DNS (or your
router's) at the host's IP to start using it. Open the wizard directly from your local
network: first-run setup is refused through a reverse proxy unless you set
`JUSTDNS_TRUST_PROXY_SETUP=true`.

State (the query log, your configuration, accounts, lists, devices, schedules and
caches) lives in the `justdns-data` volume; the at-rest encryption key lives in its
own `justdns-keys` volume. Both survive restarts and updates; back up the key volume
separately. From here on, updating is one click on the dashboard's *System* page: the
updater checks that the new version starts healthy and rolls back to the previous one
if not. See [Updating JustDNS](docs/guides/updates.md).

> **Single container (no in-app updates).** If you only want the resolver and will
> update it yourself, run just the one image — but then the dashboard's one-click
> update is unavailable, because it needs the sidecar:
>
> ```bash
> docker run -d --name justdns -p 53:53/udp -p 53:53/tcp -p 8080:8080/tcp -p 9443:9443/tcp -v justdns-data:/data -v justdns-keys:/keys ghcr.io/bonderaustriaat/justdns:latest
> ```

### Docker Hub

The resolver image is also published to Docker Hub at
[`bonderosa/justdns`](https://hub.docker.com/r/bonderosa/justdns). It is mirrored
from the same build (identical digest), so you can pull from whichever registry you
prefer. Single container:

```bash
docker run -d --name justdns -p 53:53/udp -p 53:53/tcp -p 8080:8080/tcp -p 9443:9443/tcp -v justdns-data:/data -v justdns-keys:/keys docker.io/bonderosa/justdns:latest
```

To use Docker Hub with the two-container bundle, point the app image at it in your
`.env`:

```bash
JUSTDNS_IMAGE=docker.io/bonderosa/justdns
```

The updater sidecar stays on the GitHub Container Registry, and one-click updates
keep working: the updater reads GitHub release tags and pulls the matching app image
from whichever registry `JUSTDNS_IMAGE` names.

ghcr.io stays the primary registry and the default. Docker Hub applies a pull rate
limit to anonymous users (currently 100 pulls per 6 hours per IP address); that is
ample for a normal install, and signing in with a free Docker ID raises it to 200.

### Raspberry Pi

JustDNS runs on the Raspberry Pi with a **64-bit operating system** (Raspberry Pi
OS Lite (64-bit)). The images are published for `linux/amd64` and `linux/arm64`,
Docker pulls the matching variant by itself, and the one-click update works as
everywhere else. A 32-bit system is not supported.

| Model | Verdict |
|---|---|
| Pi 5, Pi 500, CM5 | Recommended |
| Pi 4, Pi 400, CM4 (2 GB and up) | Recommended |
| Pi 4 (1 GB), Pi 3 B, Pi 3 B+ | Works, but tight; for small households |
| Pi Zero 2 W | Not supported, too little RAM (512 MB) |
| Pi 1, Zero, Zero W, Pi 2 B v1.1 | Not possible, no 64-bit |

Step by step from a blank Pi to a running filter:
[JustDNS on the Raspberry Pi](docs/guides/raspberry-pi.md).

## Configuration

Everything is configurable from the web UI after setup. A few things are set at
startup through environment variables:

| Variable | Default | What it does |
|---|---|---|
| `JUSTDNS_LISTEN` | `[::]:53` | Address/port the DNS server listens on (dual-stack in the container) |
| `JUSTDNS_WEB_LISTEN` | `0.0.0.0:8080` | Address/port for the web UI and API (redirects to HTTPS) |
| `JUSTDNS_WEB_HTTPS_LISTEN` | `0.0.0.0:9443` | Dashboard over HTTPS, on by default for new installs |
| `JUSTDNS_IPV6` | `false` | Answer AAAA (IPv6) queries |
| `JUSTDNS_CACHE_CAPACITY` | `10000` | Max cached responses |
| `JUSTDNS_UPSTREAMS` | *(EU defaults)* | Comma-separated plain resolvers (`ip` or `ip:port`) to use instead of the shipped ones, handy to point at a local resolver |
| `JUSTDNS_DNSSEC` | `false` | Validate DNSSEC on upstream answers (the compose file sets `true`) |
| `JUSTDNS_TRUST_PROXY_SETUP` | `false` | Allow the first-run setup through a reverse proxy |

Every supported variable, with its default, is listed in
[Running JustDNS in Docker](docs/docker.md#configuration).

The DNS server binds a single address. The image sets `[::]:53` (dual-stack),
which listens on both IPv4 and IPv6 at once. To restrict it to one interface,
set `JUSTDNS_LISTEN` to that interface's address, for example
`192.168.1.5:53`. Only one bind address is supported, so it is either the
wildcard (all interfaces) or one specific address.

Persistent state lives under `/data` in the image (`JUSTDNS_DATA_DIR`): database,
`config.json`, accounts, lists, devices, schedules, audit log, reports, certificates
and HA state, plus a data format marker (`.justdns-format`). The master key lives
under `/keys`. The config file is the source of truth once set: the environment only
seeds the first run, and saving a setting changes only the fields that were sent.

## Building from source

Requires a Rust toolchain (edition 2024, rustc ≥ 1.85) and Node.js for the web
UI. The UI is built first and embedded into the binary:

```bash
npm --prefix crates/justdns-web/ui ci
npm --prefix crates/justdns-web/ui run build
cargo build --release --bin justdns
```

The release binary is self-contained (TLS roots are compiled in). Or just use
the `Dockerfile`, which does both stages for you.

## How it works

Each query runs through a single pipeline: a local **rewrite** wins first, then
the **block** check (a name blocked by the policy or by phishing protection is
refused before any lookup), then **Safe Search**, the **cache**, and finally the
**upstream** resolvers over your chosen transport. Resolved answers are checked once
more: a CNAME pointing at a name on one of your block lists and an answer address on a response-IP
list are blocked too.
Every handled query is recorded to a local DuckDB log that feeds the dashboard —
and never leaves the machine.

## Guides

Step-by-step guides for every feature, in plain language (German and English),
live in the **[handbook](docs/README.md)** ([Deutsch](docs/README.de.md)). New to
JustDNS? Start with [first-run setup](docs/guides/setup.md), then
[the overview](docs/guides/overview.md).

## Changelog

What's new in each version: [CHANGELOG.md](CHANGELOG.md)
([Deutsch](CHANGELOG.de.md)).

## Community

Questions, ideas or just want to see what others run? Join us on
[Discord](https://discord.gg/nbGQkjyz8B). The link is also in the footer of the
dashboard and on the login page.

You can also send questions or suggestions by mail to
[justdns@justfuture.at](mailto:justdns@justfuture.at).

## Help wanted

JustDNS is a young project and we'd genuinely love a hand. Whether it's fixing a
bug, building a feature, sharpening the docs or adding a translation —
contributions are very welcome. Browse the
[open issues](https://github.com/bonderaustriaAT/JustDNS/issues), open a new one
to float an idea, or read [CONTRIBUTING.md](CONTRIBUTING.md) to get started. Not a
coder? A star, a bug report or plain feedback helps just as much. 😉

## License

[AGPL-3.0-or-later](LICENSE). Contributions are accepted under the same license;
see [CONTRIBUTING.md](CONTRIBUTING.md).
