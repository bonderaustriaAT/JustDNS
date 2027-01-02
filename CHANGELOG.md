# Changelog

What's new in JustDNS, in plain language. A German version of this file is kept
alongside it in [CHANGELOG.de.md](CHANGELOG.de.md). Dates are year-month-day.

## [1.4.0-rc3] - 2027-01-02 (Beta)

### Bugfix
- Cluster VIP: added missing libc dependency for arm64 build

## [1.4.0-rc1] - 2027-01-02 (Beta)

### Cluster
- Virtual cluster DNS address (VIP): nodes automatically elect a VIP holder, clients can use a single DNS address for the entire cluster. Separately activatable, mesh is not affected
- VIP failover when the active node goes down, quorum from 3 nodes, priority configurable per node

### Web
- HTTP/3 (QUIC): dashboard is served over HTTP/3 automatically when HTTPS is active. Browsers upgrade via Alt-Svc header, same port (UDP alongside TCP). Disable with JUSTDNS_DISABLE_H3=1

### Security
- Dependencies updated: idna, glob, minimatch (5 Dependabot alerts resolved)

### Lists
- Dry run no longer waits for a running list refresh

## [1.3.4] - 2027-01-01

### Security
- List subscriptions: public feed URLs that redirect or DNS-rebind to local/private addresses are now blocked on every hop. Admin LAN mirrors (private URLs entered directly) are not affected. Reported by Ugur Celik (ucsurf), GitHub @ucsurf

## [1.3.3] - 2026-12-31

### General
- Small New Year surprise on the first login of the new year

### Lists
- Hagezi blocklists fall back automatically when the primary mirror is down: dnsbunker and GitHub are available as fallbacks
- Subscriptions in AdGuard format are no longer refused as empty: lines with options did not count as rules, so the check discarded such lists with "no rules recognised"
- Rules with options from subscriptions now take effect when filtering. $important, $dnstype and @@ exceptions were read and displayed, but not consulted while resolving
- Rules JustDNS cannot carry out in full are skipped entirely instead of applied in part: an unknown record type, mixed notation such as $dnstype=A|~AAAA and an invalid $denyallow value used to act more widely than the rule says
- Large subscriptions need less memory while being read and are read only once per refresh

### JustHome
- Portals can now be reachable under a custom domain with a public certificate (JustACME), not just under .justdns with the local CA
- Domain input and certificate picker in the portal settings
- Custom domain and local certificate are mutually exclusive
- Collision checks against other portals, JustPort entries and manual rewrites

## [1.3.2] - 2026-12-31

### General
- Preset lists update again: existing subscriptions kept their old GitHub address after the move to the GitLab mirror and reported "HTTP 404"
- A preset subscription's address now always follows the catalogue, including future moves of the source

## [1.3.1] - 2026-12-31

### General
- Hagezi lists switched to GitLab mirror (GitHub account suspended, all URLs 404)
- Updated 20 dependencies to current versions (incl. tokio, axum, hyper, rustls, serde, chrono, ring)

### JustConnect
- Terminal color scheme adapts to all 4 skins (Horizont/Nacht/Bernstein/Kontrast) + light/dark
- Script editor with syntax highlighting (CodeMirror, Shell/Bash)
- Duplicate host, favorites/pinning, host tags, drag-and-drop, bulk actions
- Keyboard shortcut Ctrl+N for new connection
- Script deletion confirmation dialog, scrollback 10,000 lines
- Context menu via keyboard (Shift+F10), screen reader access
- All ConnectScripts strings translated (DE+EN, 54 keys)
- Script runner cleanup (duplication removed), host key TOFU, cron validation, WS limit
- Cron scheduler: scripts run automatically on schedule
- Script run history: last 25 runs per script persisted
- SSH agent forwarding: per-host toggle
- Keyboard-interactive auth: 2FA challenges in terminal dialog
- Session recording: optional per-host recording (asciicast v2), playback/download
- SFTP file manager: browse directories, upload/download, rename, delete
- RDP session backend: ironrdp integration, TLS/NLA, frame decode, FastPath input (UI follows)

### JustDHCP
- Disabling via module page now correctly stops the DHCP server
- Static leases: manually create, edit, delete
- Lease table sortable (IP, MAC, hostname, pool, assigned, expiry)
- Event log time filter (from/to), MAC vendor detection (250+ manufacturers)
- Auto-refresh / live toggle (5s), notifications (pool >90%, IP conflict, new device)
- Lease export as CSV

### JustPort (Reverse Proxy)
- HTTP/2 upstream: auto-negotiation via ALPN, fallback to HTTP/1.1
- Load balancing: round-robin, weighted, least-connections, IP-hash
- Path-based routing: prefix and exact match
- Rate limiting: per IP and optional global limit per entry
- Redirects: HTTP to HTTPS, domain redirects
- Response cache: respects Cache-Control, manual override per entry
- Access log: dedicated view at /justport/log

### JustZone
- New column "Last used": shows when a DNS query last matched each entry
- Timestamp survives restarts (flushed every 5 minutes and on shutdown)

### Statistics
- Allowed breakdown shows cache and local hits separately

### Reverse Proxy
- Warning "target is an internal address" now logged once on config load instead of on every request

## [1.3.1-rc6] - 2026-12-30 (Beta)

### JustDHCP
- Disabling via module page now correctly stops the DHCP server
- Static leases: manually create, edit, delete
- Lease table sortable (IP, MAC, hostname, pool, assigned, expiry)
- Event log time filter (from/to)
- MAC vendor detection (250+ manufacturers)
- Auto-refresh / live toggle (5s interval)
- Notifications: pool >90%, IP conflict, new device
- Lease export as CSV

### JustConnect
- Terminal color scheme adapts to all 4 skins (Horizont/Nacht/Bernstein/Kontrast) + light/dark
- Script editor with syntax highlighting (CodeMirror, Shell/Bash)
- Duplicate host: context menu entry to copy a host with all fields
- Favorites/pinning: star icon on hosts, favorites sorted to the top of the tree
- Host tags: filter the tree by freely assigned labels
- Drag and drop: move hosts between folders, reorder terminal tabs
- Bulk actions: delete or move multiple hosts at once
- Keyboard shortcut Ctrl+N for new connection
- Script deletion now requires confirmation dialog
- Scrollback increased to 10,000 lines
- Context menu reachable via keyboard (Shift+F10)
- Script list accessible to screen readers (role="button")
- All ConnectScripts strings translated (DE+EN, 54 keys)
- Script runner: code duplication removed (3 function pairs merged)
- Host key TOFU for script runs (no more blind accept on first contact)
- Cron expression validated on save
- WebSocket output limit 10 MB per interactive session
- Cron scheduler: scripts run automatically on schedule (new background task)
- Script run history: last 25 runs per script persisted, clock button in UI
- SSH agent forwarding: per-host toggle, forwards SSH agent
- Keyboard-interactive auth: 2FA challenges in terminal dialog
- Session recording: optional per-host recording (asciicast v2), playback/download in UI
- SFTP file manager: browse directories, upload/download files, rename, delete (new tab next to terminal)
- RDP session backend: ironrdp integration, TLS/NLA, frame decode, FastPath input (UI integration follows)
- Object limits added to documentation (folders 100, hosts 1000, credentials 500 etc.)
- Script parameter details documented (default value, required flag)

## [1.3.1-rc4] - 2026-12-30 (Beta)

### JustPort (Reverse Proxy)
- HTTP/2 upstream: auto-negotiation via ALPN, fallback to HTTP/1.1
- Load balancing: round-robin, weighted, least-connections, IP-hash
- Path-based routing: prefix and exact match, longest prefix wins
- Rate limiting: per IP and optional global limit per entry, fully configurable
- Redirects: automatic HTTP to HTTPS, domain redirects (old domain to new)
- Response cache: respects Cache-Control, manual override per entry (TTL, max body)
- Access log: dedicated log view at /justport/log (host filter, status colors, latency)

## [1.3.1-rc3] - 2026-12-29 (Beta)

### JustZone
- New column "Last used": shows when a DNS query last matched each entry
- Timestamp survives restarts (flushed every 5 minutes and on shutdown)

### Statistics
- Allowed breakdown shows cache and local hits separately

## [1.3.1-rc2] - 2026-12-28 (Beta)

### Reverse Proxy
- Warning "target is an internal address" now logged once on config load instead of on every HTTP request

## [1.3.1-rc1] - 2026-12-28 (Beta)

### General
- Updated 20 dependencies to current versions (incl. tokio, axum, hyper, rustls, serde, chrono, ring, maxminddb, rust-embed, zip)

## [1.3.0] - 2026-12-27

### Custom lists (new)
- Create your own named allow and block lists, with colour and emoji
- Entry editor: add, remove, toggle and annotate domains directly inside a list
- Search field in the entries modal, filters live by domain and note
- Export and import lists as .justlist files
- Subscribe to lists by URL, auto-refresh every 6 hours, local changes are kept
- Assign lists per client or group
- Query log: add a domain to a list directly
- Your own allows also hold against phishing, NRD, CNAME uncloaking and threat IPs
- The old custom rules section has been replaced

### OIDC sign-in (new)
- External identity providers (Keycloak, Authentik, Authelia and others) for sign-in via OpenID Connect
- Providers are set up under Users, the sign-in page shows the buttons by itself
- A local admin stays mandatory and always reachable
- Role mapping: OIDC groups can map automatically to Admin, Editor or Viewer
- Providers are distributed to all nodes in a cluster automatically
- An unreachable provider no longer slows down local sign-in

### Admin audit log
- IP address and browser identification recorded on sign-in
- Node id on every entry, follower entries move to the primary node in a cluster
- Filter by user, action and outcome, 50 entries per page
- Expandable detail with IP, browser identification and node, plus CSV export
- New actions: DNS cache clear, GeoIP database reload, protection pause with duration

### Theme
- Four colour worlds: Horizon, Night, Amber and Contrast, each in light and dark
- Swatch picker in the user menu and in the More tab, one click switches at once
- Contrast world without glass or glow, with hard lines and maximum text contrast
- Light and dark stay a separate choice
- The choice applies per browser and is not part of a backup

### Statistics
- Fourth donut card Blocked share: how many percent of all queries in the selected range were blocked
- The donut row uses four columns on wide screens, two below that
- On narrow cards the legend moves below the ring, so names are fully readable again

### Account and settings
- The user list shows where an account comes from (local or OIDC)
- Long user names are no longer truncated in the list
- OIDC provider admin with a two-column form, provider icon and status

### JustSpeed
- Upload was reported far too high, especially on lines with a weak upload
- The measurement now follows the methodology of the RTR-Netztest: three connections, a 2 second pretest, a 7 second measurement window
- For the upload, only data confirmed by the far end is counted
- A test run therefore takes about 25 instead of 30 seconds
- Note: older history entries come from the previous measurement, new values come out lower

### Security
- Feed downloads capped at 256 MB total and 1 MB per line
- DHCP: random ids via the operating system generator instead of timestamps
- DHCP: rate limit 10 packets/s per MAC address, table capped at 4096
- HA: warning logged when a peer connects without TLS, loopback and IPv6-mapped-IPv4 rejected in peer URLs
- SSH: unknown host keys logged with fingerprint, stderr capped at 512 KB
- DNS TCP: oversized responses (over 64 KB) cleanly rejected instead of truncated
- DNS: IPv4-mapped-IPv6 addresses covered by the response IP check, rate limit table capped at 16384 entries
- DNS proxy: internal target addresses detected and warned about
- Schedules: at most 256 entries
- Import: YAML depth guard counts correctly, SQLite import streams rows instead of loading all into memory
- ACME: TXT records no longer double-quoted for Cloudflare
- Connection error messages no longer expose internal details

### Improved
- DNS: the pipeline reliably cleans up in-flight queries on a panic
- DNS: the TLS certificate swap is atomic, no brief race window
- DNS: DoH POST body processed without an extra copy, fingerprint uses a single buffer
- GeoIP: multicast and reserved addresses are no longer classified as global
- Lists: the lock is released earlier when merging
- DHCP: configuration written atomically
- Config: hour values clamped to 0 to 23, cache size to 8 to 4096 MB

### Guides
- New: quickstart, DNS setup, glossary and FAQ, in German and English
- New: guides for custom lists and for the theme
- Corrected outdated version numbers, missing sections and language errors

### Update notes
- Existing allows and blocks move automatically into the lists My Allows and My Blocks, an info banner appears on first open
- Custom lists are lost when reverting to an older version
- JustDHCP and the import from Pi-hole and AdGuard stay marked as Beta

## [1.2.0] - 2026-12-24

### JustGeo (new)
- New module: block DNS responses by country (geo-blocking on response level)
- World map with click-to-block, country search, country tags
- Three presets: Common Threats, Restricted Regions, DACH + EU only
- CDN protection: Cloudflare, Google, Akamai, CloudFront, Azure automatically allowed
- GeoIP database live reload without restart, daily auto-check, status in UI
- Query log badge with country flag and "JustGeo" as source
- Expandable country list with search and blocked/allowed status
- Presets as toggle (on/off, deselectable) with description
- Private/loopback IPs no longer checked against GeoIP
- JustGeo only reachable via Modules page
- IPv4 and IPv6

### JustSpeed (new)
- New module: periodic and manual speed tests (download, upload, latency, jitter, packet loss).
- Automatic server selection via GeoIP and latency pre-test using LibreSpeed servers, custom server optional.
- Schedule: freely configurable weekdays and times, tests run only on the primary node.
- Expected speed and threshold configurable, notification when speed drops below.
- Live values while a test runs: phase, progress bar and continuously updated values.
- Measurement over 6 parallel download and 4 upload connections, ramp-up phase excluded.
- Server selection checks the latency of every server on the LibreSpeed list in parallel.
- The location lookup at ip-api.com is gone, your public IP no longer goes to that service.
- Consent dialog explains which data is sent to external services.
- Results stored for 365 days, distributed across all cluster nodes.

### JustDHCP (Beta Module)
- DNS registration: when a device gets an address, JustDHCP adds it under its hostname in the zone dhcp (e.g. laptop.dhcp). Record removed on release, expiry, deletion or hostname change.
- Devices can renew their address, server puts its own address into the reply.
- Configured interface is actually used, with several networks only the chosen one is answered on.
- Conflict detection really checks addresses. Addresses in use are skipped and blocked for an hour.
- In a cluster only the primary node hands out addresses.
- Bridge mode: DHCP can no longer be switched on, reason shown on the page and on the Health page.
- Gateway only sent when it fits the pool's network.
- Leases saved within seconds instead of every five minutes, power-cut safe.
- Events named in German and English, new Conflict entry.

### JustConnect
- Copy and paste in the terminal: Ctrl+Shift+C/V, on a Mac Cmd+C/V.
- Right-clicking selected text copies it, right-clicking a word selects it.

### JustHome
- Portal designer: upload your own image as a tile icon, even when an icon is already set.
- Portal designer: replace or remove a background photo.

### Query log
- Detail panel is now collapsible: toggle button in the toolbar, table takes the full width when collapsed.
- Panel reopens automatically when clicking a row.
- Domain column wider, domains are cut off less often.

### Administration
- MFA reset via CLI: `justdns clear-mfa <user>` removes TOTP and recovery codes without changing the password.
- `justdns reset-password --clear-mfa` resets password and MFA at the same time.
- MFA reset via environment variable: `JUSTDNS_CLEAR_MFA=user` removes MFA on container start (Docker).

### Installation (Beta)
- No changes, notice kept.

### System
- Changelog on the update page displayed in the selected UI language (DE or EN).

## [1.1.0] - 2026-12-21

### JustDHCP (Beta Module)
- Multiple DHCP pools with per-pool options (subnet, gateway, DNS, NTP, domain, lease duration).
- Exclude ranges within a pool.
- Pool selection by giaddr (relay/VLAN), vendor class, first-free.
- PXE/TFTP boot (next-server, boot-filename) per pool.
- Vendor/client class matching for device-specific assignment.
- Option 82 relay agent info (DHCP relay support).
- Conflict detection: ICMP ping before allocation, declined IPs temporarily blocked.
- DNS integration: A records in zone "dhcp" auto-created/removed on lease grant/expiry.
- Event log: Discover/Offer/Ack/Release/Decline/Expire/Conflict (ring buffer 10k).
- HA failover: leases synced between cluster nodes (collection dhcpLease).
- Convert dynamic leases to static assignments.
- Backward-compatible config migration (single pool to multi pool).
- UI: accordion pool cards with utilization bars, lease search/filter, color-coded event log.

### Installation (Beta)
- JustDNS now also runs in a Debian LXC without Docker, as a systemd service. Guide: [LXC without Docker](docs/guides/lxc.md).
- Archive per architecture with checksums on every release.
- One-click updates with rollback if the service does not come up.
- Installer pulls in `smbclient` and `curl`; `JUSTDNS_SKIP_DEPS=yes` skips this.

### Filtering and lists
- Blocking a host from the query log removes it from the allow list, allowing removes it from the block list.
- Fixed redirects for URL subscriptions (up to 5 hops, SSRF guard checks each target).
- User-Agent header set (avoids CDN 403 errors).
- Error reason for failed updates shown directly instead of tooltip only.
- Specific error messages: HTTP status + URL, DNS/TLS/timeout classified, line count on 0 rules.
- Removed size limit (64 MiB) for custom lists, arbitrarily large lists are now supported.

### Certificates
- HA sync no longer overwrites the default certificate.
- SAN entries (IPs) in default cert correct.
- Standard cert now includes local IP addresses as SAN on CA reissue; dashboard reachable by IP (Safari fix).

### Authentication
- Logout reliably clears session and remember cookies even with HTTP/HTTPS mix.
- Invalid remember cookies are removed on the next page load.

### Administration
- Password reset via CLI: `justdns reset-password <user>` sets a new password, `justdns list-users` lists all accounts.
- Password reset via environment variable: `JUSTDNS_RESET_PASSWORD=user:password` resets the password on container start (Docker).

### Settings
- DNS cache size configurable (8 to 1024 MB), default remains 64 MB.

### Updater
- A declined port is removed from the override file so `docker compose up` no longer fails on the same port.

### JustHome
- Custom background photo upload works again (CSP fix, including designer view).

### Health
- LXC recognised as a container. Memory and disk show container figures instead of host.
- Restart note only shown when actually needed.

### Backup
- NFS note no longer blames Raspberry Pi or arm64.

## [1.0.0] - 2026-12-17

First stable release. Consolidates all betas since v0.59.0.

### JustDHCP (Beta Module)
- DHCPv4 server as a standalone module.
- Address pool, static leases, lease table.
- Automatic interface detection, manual override.
- HA: lease persistence and failover preparation.
- UI design A: status cards, pool meter, dedicated icon.

### Blocked Services
- Catalogue expanded to 176 services in 17 categories.
- New category AI Services: ChatGPT, Claude, Google Gemini, Microsoft Copilot, Perplexity, Mistral, DeepSeek, Midjourney, Stability AI, Poe, Character.AI, ElevenLabs, Suno and more.
- 112 service icons from simple-icons (previously 16).

### Filtering
- Extended adblock syntax: `@@` exceptions, `$important`, `$dnstype`, `$denyallow`.
- Priority: `$important` rules override exceptions.
- Subscription lists automatically parsed for extended rules.

### Query Log
- Hide domains: enter multiple domains as tags, suffix match.
- Filter by block list (dropdown, also in export).
- Transport per query visible (DoT/DoH badge), filterable.
- Cluster-wide purge with selectable time range.

### Network + Docker
- `network_mode: host` as default, real client IPs (IPv4+IPv6).
- Installation guide for Docker, Raspberry Pi, Unraid, Proxmox, NAS.

### Lists
- Export shows list name instead of internal ID.
- Hit badge per list links to the query log.
- Top blocked entries linked.

### General
- JustDHCP UI on dark theme tokens.
- Docs sync action for docs/guides.

## [0.59.2-rc4] - 2026-12-17 (Beta)

### Filtering
- Extended adblock syntax: `@@` exceptions, `$important`, `$dnstype` (A, AAAA, MX etc.), `$denyallow` in block lists.
- Priority: `$important` rules win over exceptions.
- DNS query type is passed through, `$dnstype` filter works live.
- Subscription lists are automatically parsed for extended rules.

## [0.59.2-rc3] - 2026-12-17 (Beta)

### Blocked services
- Catalog expanded from 18 to 159 services in 16 categories (social, video, messaging, gaming, music, streaming, shopping, news, gambling, dating, VPN, email, productivity, education, crypto, adult).

### Lists
- Hit badge per list is now a clickable link: opens the query log filtered to that list.

### Overview + Statistics
- "Most blocked" heading links to the query log (filtered to blocked queries).

## [0.59.2-rc2] - 2026-12-17 (Beta)

### JustDHCP
- Dedicated DHCP icon (network radar) instead of wrong JustConnect icon.
- Nav icon now visible.
- UI redesign: status cards (pool usage, active leases, server status), card layout, pool bar, static/dynamic tags, save/discard buttons.
- Network interface auto-detected and pre-filled.

## [0.59.2-rc1] - 2026-12-16 (Beta)

### JustDHCP (new module)
- Built-in DHCPv4 server: automatically assign IPv4 addresses, gateway and DNS to devices on the network.
- Address pool (start/end IP, subnet, gateway, DNS, domain, lease duration).
- Static assignments (MAC to fixed IP).
- Lease table in the UI: MAC, IP, hostname, expiry, static/dynamic.
- Activatable as a module under Settings > Modules.
- Auto-start: server starts automatically when enabled, stops when disabled.
- Lease persistence: leases saved every 5 minutes and on shutdown, restored on start.
- HA preparation: lease sync interface for cluster replication, failover-ready.

## [0.59.1-rc2] - 2026-12-15 (Beta)

- Query log: transport per query is visible (DoT/DoH tag on the row, transport in the detail) and filterable, several at once. Export and download take the filter along.
- Query log: hide-domains field is now single-line instead of multi-line.
- Docker: network_mode host as default, real client IPs (IPv4+IPv6) in the query log. Bridge mode still available.

## [0.59.1-rc1] - 2026-12-15 (Beta)

- Query log: hide domains, tag input in the filter panel for multiple domains, suffix match. Export respects the filter.

## [0.59.0] - 2026-12-15

Everything from betas 0.58.1-rc1 through 0.58.2-rc2 in one stable release.

- Import: new module, brings blocks, allows, blocklist subscriptions and devices over from Pi-hole (v5 + v6) and AdGuard Home. Live through the API or from a file (teleporter archive, gravity.db, AdGuardHome.yaml). Available in the setup wizard and as its own page.
- Import: preview with counts per area before anything is written, areas can be deselected. It only adds, existing entries stay untouched, duplicates are counted. The report names every skipped entry with a reason and can be downloaded.
- Import: no accounts and no passwords are carried over. Credentials for the source stay in memory and are gone after the run. Entries disabled in the source arrive disabled, wildcards become suffix rules.
- Lists: per-entry switch, single blocks and allows can be turned off without deleting them. The number next to a list counts stored entries, the effective count stands below it. Duplicates are merged, entries without effect are marked.
- Lists: edit subscribed lists (name, URL, kind) after adding them, name field is now required. Upstream hostnames are automatically allowed, dry run no longer counts them as hits.
- Query log: filter by blocklist, dropdown shows subscriptions, presets and the own blocklist. Export now shows the list name instead of the internal ID.
- Query log: live can now be switched on with a filter set. New matches appear at the top, older pages stay put. Live stays off only with a To time set.
- Query log: cluster-wide purge, time range selectable, all nodes confirm the cleanup.
- Statistics: timeline uses the full width, shows queries, cache hits and blocked at once. Every key figure has its own sparkline. New key figure upstream queries. Comparison with the previous period for the four main values. Active clients and median latency are correct for all time ranges.
- Login: "Stay signed in for 30 days" checkbox, signed remember token survives restarts. Only without MFA, password change invalidates. Logging out ends the remember immediately.
- JustConnect: custom scripts for SSH connections with live streaming (SSE), right-click menu, script editor in full-size dialog.
- JustConnect: security advisory in the SSH crypto library fixed (RUSTSEC-2026-0662).
- DNS: DDR discovery (SVCB queries) could be used to bypass filter lists, fixed.
- General: long dialogs on desktop are now scrollable. Dependencies and CI actions updated.

## [0.58.2-rc2] - 2026-12-14 (Beta)

- Query log: filter by blocklist, dropdown shows subscriptions, presets and the own blocklist.
- Query log: export now shows the list name instead of the internal ID.
- Query log: cluster-wide purge, time range selectable, all nodes confirm the cleanup.
- Import: orange (Beta) badge on the import button in the setup wizard.

## [0.58.2-rc1] - 2026-12-13 (Beta)

- Lists: per-entry switch, single blocks and allows can be turned off without deleting them.
- Lists: the number next to a list counts stored entries, the effective number now stands below it as its own sentence. Duplicate names are merged into one row on load, so the displayed count can drop, nothing is lost. Entries without effect stay and are marked.
- Login: logging out now really ends the 30 day remember. Browsers kept the remember cookie before, so a signed out device got back in without a password for up to 30 days.
- Import: new module, brings blocks, allows, blocklist subscriptions and devices over from Pi-hole and AdGuard Home. Live through the API of Pi-hole v6 and AdGuard, or from a file, teleporter archive, gravity.db and AdGuardHome.yaml. Available in the setup wizard and as its own page.
- Import: preview with counts per area before anything is written, areas can be deselected. It only adds, existing entries stay untouched, duplicates are counted. The report names every skipped entry with a reason and can be downloaded.
- Import: no accounts and no passwords are carried over. Credentials for the source stay in memory and are gone after the run.
- Import: entries disabled in the source arrive disabled, wildcards become suffix rules. Allows in JustDNS also cover subdomains, the wizard says so.

## [0.58.1-rc12] - 2026-12-13 (Beta)

- Login: "Stay signed in for 30 days" checkbox, signed remember token survives restarts. Only without MFA, password change invalidates automatically.

## [0.58.1-rc11] - 2026-12-13 (Beta)

- JustConnect: script editor dialog was cut off, content now fills the entire dialog.

## [0.58.1-rc10] - 2026-12-13 (Beta)

- JustConnect: script editor uses the full dialog area, code section grows with the window.

## [0.58.1-rc9] - 2026-12-13 (Beta)

- JustConnect: script editor dialog was cut off, scroll was missing, fixed.

## [0.58.1-rc8] - 2026-12-13 (Beta)

- DNS: DDR discovery (SVCB queries) could be used to bypass filter lists, fixed.
- JustConnect: scripts always returned exit code null, fixed.
- JustConnect: script execution now shows output live line by line (SSE streaming).

## [0.58.1-rc7] - 2026-12-13 (Beta)

- JustConnect: the page crashed after creating a script, fixed.
- JustConnect: the script dialog now uses the display area, the code field grows with it.
- JustConnect: right-clicking a server opens a menu with connect, edit and every script.

## [0.58.1-rc6] - 2026-12-13 (Beta)

- Lists: when editing a list, the name field starts empty if only the URL was stored as the name.

## [0.58.1-rc5] - 2026-12-13 (Beta)

- General: Long dialogs (e.g. script editor) were cut off on desktop, now scrollable.

## [0.58.1-rc4] - 2026-12-13 (Beta)

- Lists: edit subscribed lists (name, URL, kind) without deleting and re-adding.
- Lists: upstream hostnames (DoT/DoH) are automatically allowed so block lists cannot accidentally block your own upstreams. Dry run no longer counts allowed domains as hits.
- JustConnect: custom scripts for SSH connections.

## [0.58.1-rc3] - 2026-12-13 (Beta)

- Lists: Subscribing to your own list by URL now requires a name. Existing subscriptions without a name are kept unchanged.
- Lists: Long names and URLs no longer break the row on narrow devices.
- Statistics: The timeline uses the full width, shows queries, cache hits and blocked at once, and reveals every value for a point in time on hover. Arrow keys work too.
- Statistics: Every key figure has its own small timeline. Active clients and median latency used to show the query timeline.
- Statistics: New key figure Upstream queries, the queries that really went to an upstream.
- Statistics: Queries, blocked, cache hits and upstream queries show the comparison with the previous period.
- Statistics: Active clients and median latency are now correct for periods longer than 24 hours. Both are estimates for the whole period there and marked as such.
- Statistics: If the node does not answer, an error with a retry button appears instead of the hint about an empty period.
- Statistics: Switching the period no longer leaves stale numbers under the new selection.
- Statistics: Blocklists without a name are shortened in the breakdown, the card keeps its width.

## [0.58.1-rc2] - 2026-12-12 (Beta)

- Query log: live can now be switched on with a filter set. New matches appear at the top of the list, older pages you already loaded stay put. Live stays off only with a To time set, because a closed range no longer grows.

## [0.58.1-rc1] - 2026-12-12 (Beta)

- Dependencies: rustls, tokio, hyper, serde, chrono, DuckDB and the dashboard's build tooling brought up to date. No change in behaviour.
- CI: actions moved to current majors (checkout v7, setup-node v7, login-action v4).
- JustConnect: security advisory in the crypto library behind SSH connections fixed (RUSTSEC-2026-0662). The old version could leak private keys through its signing interface.

## [0.58.0] - 2026-12-12

Everything from betas 0.57.11-rc1 and 0.57.12-rc1 through 0.57.12-rc24 in a single stable release.

- **Security hardening**: 16 findings from security audit fixed (4 High, 12 Medium).
- Auth: MFA re-enrollment requires password + TOTP + session binding. MFA disable requires TOTP code. API tokens record last-used timestamp. Token revocation deletes associated sessions.
- DNS: SSRF protection for forwarding targets. EDNS amplification capped. Per-IP UDP buckets and TCP deadline against DNS flooding. Cache byte budget and RRset cap.
- HA: only the primary node may trigger config push, update and drain. Sync key requires at least 32 characters with mixed character classes. Peer auth token now includes method and path (replay protection). Roster URLs validated against metadata/link-local addresses.
- HA cluster: node limit raised from 4 to 8. Auto-eviction after 7 days without sync. UI warning from day 3 offline.
- HA: NodeConfig serde error when reading removed nodes fixed. IP fields read-only in cluster mode.
- HA: cluster rejoin works cleanly (tombstone comparison, handshake timestamp, roster tombstone cleanup).
- HA: peer token binding (401 on path with query part) fixed, affected cluster update and live feed.
- Restart from the UI: health page, cluster restart of multiple nodes, search (Ctrl+K) finds "restart".
- Network: new *Receive IPv6* toggle under Settings > Network > Access. Dual-stack instead of IPv4 only.
- IPv6 dual-stack: container default changed to `[::]:53`, UDP works with `network_mode: host`.
- Updater: large version jumps now run in verified steps instead of a single jump.
- Updater: `/keys` volume pinned, no key loss on `docker compose down && up`.
- Updater: missing ports added at idle, even without a version jump.
- Updater: compose variants (`compose.yaml`, `compose.yml`, `docker-compose.yaml`) detected.
- Updater: registry host derived from `JUSTDNS_UPDATE_IMAGE` instead of hardcoded ghcr.io.
- Update check: Docker registry as primary source instead of GitHub Tags API.
- Notifications: multiple methods at once (webhook and email), individually toggleable. SMTP with STARTTLS/TLS, test email.
- Statistics page: KPI cards with sparklines, time range selector, area chart, donut charts (query types, block reasons, blocklists, cache ratio), top lists.
- Prometheus: new counters `justdns_queries_by_type_total`, `justdns_blocked_by_reason_total`, `justdns_blocked_by_list_total`, `justdns_nrd_hits_total`.
- Certificates: unified JustDNS CA display, fingerprint per certificate, download as `.crt` and `.pem` everywhere.
- Query log: device name search works again. Read errors logged as warning.
- Session cookie: Secure flag set when reverse proxy signals HTTPS (`X-Forwarded-Proto`).
- Lists: subscription URL paths redacted in logs/API.
- Overview: *Most active devices* shows PTR names from conditional forwarding.
- Conditional forwarding: *Names* badge and network rule suggestion.
- One-way gate v0.48.1: ha.json sealed from v0.48.1, warning instead of error on rollback.
- Dependency: serde_json 1.0.157 (RUSTSEC-2026-0650).
- CI: cluster test removed (8 clone tests cover the update path).

## [0.57.12-rc24] - 2026-12-12 (Beta)

- HA: NodeConfig serde error when reading removed nodes fixed (#276).
- HA: IP fields read-only in cluster, change only after leaving the cluster.
- HA: docs for IP changes on single nodes and in cluster added.

## [0.57.12-rc23] - 2026-12-12 (Beta)

- CI: cluster test removed (8 clone tests cover the update path).

## [0.57.12-rc22] - 2026-12-12 (Beta)

- CI: cluster test no longer blocks the release (CI runner network isolation).

## [0.57.12-rc21] - 2026-12-12 (Beta)

- Updater: cluster test uses local registry instead of ghcr.io.

## [0.57.12-rc20] - 2026-12-11 (Beta)

- Updater: cluster test tag detection fixed.

## [0.57.12-rc19] - 2026-12-11 (Beta)

- Updater: failed release (cluster test skipped).

## [0.57.12-rc18] - 2026-12-11 (Beta)

- Updater: failed release (changelog missing).

## [0.57.12-rc17] - 2026-12-11 (Beta)

- Updater: derive registry host from JUSTDNS_UPDATE_IMAGE instead of hardcoded ghcr.io.

## [0.57.12-rc16] - 2026-12-11 (Beta)

- Statistics: sparklines in all KPI cards with gradient fill and endpoint dot.
- Statistics: donut charts redrawn, legend beside chart with percentage.
- Statistics: median shows "< 1 ms" instead of "0.000 ms" for cached responses.
- Statistics: donuts in 3-column row, lists in 2-column row, responsive breakpoints.

## [0.57.12-rc14/rc15] - 2026-12-11 (Beta)

- Bad releases: rc14 was missing the statistics changes, rc15 was missing docs/screenshots. Both superseded by rc16.

## [0.57.12-rc13] - 2026-12-11 (Beta)

- Statistics: KPI cards unified, cache hit card now matches the other cards.
- Statistics: median latency shows appropriate decimal places depending on value.
- Statistics: donut legend shows percentages, long names are truncated cleanly.
- Statistics: selected time range now applies to all sections (timeline, list hits).

## [0.57.12-rc12] - 2026-12-11 (Beta)

- IPv6 dual-stack: container default changed to `[::]:53` (dual-stack), UDP now works with `network_mode: host` without manually setting `JUSTDNS_LISTEN`.
- Update checker: registry-first instead of GitHub tags API as primary version source.
- Statistics page: block list breakdown in donut chart.
- Statistics page: re-render loop fixed (React Error #310).
- Build: stray `#[derive(Deserialize)]` above function removed.
- Session cookie: Secure flag is now set when the reverse proxy signals HTTPS (`X-Forwarded-Proto: https`).

## [0.57.12-rc11] - 2026-12-11 (Beta)

- IPv6 dual-stack: UI switch "receive IPv6" now works in Docker (Dockerfile ENVs were blocking the toggle).
- IPv6 dual-stack: first start with `JUSTDNS_IPV6=true` correctly sets `listenIpv6` in the seed.
- IPv6 dual-stack: start log shows actual listen status.
- Update checker: Docker registry (ghcr.io) as primary source instead of GitHub tags API; GitHub is only queried for changelog and workflow status (0-1 instead of 4-6 calls per check).
- Statistics page: "Block lists" donut chart shows which block list triggered how many blocks.
- New Prometheus counter `justdns_blocked_by_list_total{list="..."}` (24 h, bounded cardinality).

## [0.57.12-rc10] - 2026-12-11 (Beta)

- Statistics page: time window selector (24h, 7d, 14d, 30d, custom range).
- Statistics page: area chart with hover tooltips and axes.
- Statistics page: donut charts for query types, block reasons and cache ratio.
- Statistics page: sparklines in KPI cards.

## [0.57.12-rc9] - 2026-12-11 (Beta)

- Statistics page: new page under Statistics with KPI cards (queries, block rate, cache ratio, active clients, median latency), timeline, query type distribution, block reason breakdown, top blocked domains and top clients.
- New API endpoints `GET /api/stats/query-types` and `GET /api/stats/block-reasons` for time-windowed breakdowns.
- New Prometheus counters `justdns_queries_by_type_total`, `justdns_blocked_by_reason_total` and `justdns_nrd_hits_total`.

- HA cluster: limit raised from 4 to 8 nodes (MAX_PEERS 3 to 7).
- HA cluster: auto-eviction after 7 days without a successful sync. Peer is removed automatically via disconnect(), depart broadcast to all partners. The evicted node sees its tombstone on its next start and enters the detached state.
- HA cluster: UI warning from day 3 offline with countdown to automatic removal.
- HA cluster: home lab recommendation (2 nodes) in the AddNode panel.
- Docs de+en: new 8-node limit, home lab recommendation, auto-eviction explained.

## [0.57.12-rc8] - 2026-12-10 (Beta)

- One-way gate v0.48.1: ha.json is sealed from v0.48.1 on, rolling back to v0.40.0 is no longer possible. A warning is shown instead of an error.
- Cargo.lock corrected, build with `--locked` failed.

## [0.57.12-rc7] - 2026-12-10 (Beta)

- Restart from the UI: a node can be restarted directly on the Health page. In a cluster the primary can restart multiple nodes sequentially or in parallel.
- When a setting (e.g. the IPv6 listener) needs a restart, a banner appears at the top after saving.
- The search (Ctrl+K) finds "Restart" and opens the Health page.
- New API endpoint `GET /api/restart` (pending restarts) and `POST /api/restart` (trigger restart, admin only).
- New peer endpoint `POST /api/ha/restart` (sealed, primary only).
- The sidecar now adds a missing port by itself instead of waiting for the next update: when 80, 443 or 9443 is missing and free on the host, it recreates the container with it while idle: same image, same version, the same path as an update, rollback included if the new one does not turn healthy. Before, the port only went into the override file and waited for a `docker compose up -d`. Each port is tried once; `JUSTDNS_UPDATER_PORTFIX_AUTO=0` turns it off.
- The note about the dashboard over HTTPS now says plainly that a restart is not enough, neither of the container nor of the server: Docker only picks up ports when the container is created. It names `docker compose up -d` instead of just "recreate". Same clarification in the guides.
- Certificates: the picker in the dashboard-over-HTTPS card listed “Default” twice, once as the empty preselection and once as the certificate of that name. Both meant the same certificate. The empty entry is gone, and without a choice of your own the field shows the store default.
- Updater: the volume holding the key for the encrypted files is now pinned down. Older compose files do not mention `/keys`, so Docker mounts an anonymous volume there, and a `docker compose down` followed by `up -d` swaps it for an empty one: the node then refused to start ("master.key missing ... but config.json is sealed with it"). The updater now copies the contents once into the named volume `justdns-keys`, overwriting nothing, and writes the mount into `docker-compose.override.yml`. The old volume is left untouched, and an override file you extended yourself is never changed.
- Updater: a bind or a named volume at `/keys` that no compose file expresses is pinned down the same way, without a copy. Named volumes get their declaration in the override file, without which `docker compose` would refuse the whole project.
- Updater: if the target volume already holds a different key, from a second instance on the same host for example, the change stops and writes nothing; the new `JUSTDNS_KEYS_VOLUME` gives that second instance a volume of its own.
- Updater: rewriting the override file keeps every entry, including port forms of your own (host address, ranges) and mounts of your own.
- Docs: the "encryption at rest" guide covers the change, quotes the error message verbatim and describes the manual route for a node that is already stopped.
- Docs: the instructions for clusters on 0.57.12-rc1 to -rc3 named the wrong way out. A follower cannot update itself; its update card only points at the main node. The way is: all of it from the main node under Settings > High availability, **Update** per node there, followers first one at a time, then the main node. **Update now** on the main node is the cluster update and still stops on these three releases.
- Updater: large version jumps now run in verified steps instead of one leap. The updater pulls the next compatible intermediate version, checks it and only then moves on. If a step fails, it stops and rolls back. The step path comes from a manifest each version ships; without it, the update runs in one step as before.
- Notifications: multiple methods at the same time (e.g. webhook and email), individually togglable. Mail delivery via SMTP with STARTTLS/TLS, test mail from the UI. Existing webhook settings are kept.
- Cluster rejoin: a node that left the cluster can now rejoin cleanly. Three issues fixed: the tombstone comparison was too strict (>= instead of >), the join handshake carried the old timestamp, and roster tombstones were never pruned (now after 30 days).
- Updater: resolved conflict markers in the sidecar entrypoint that were left over from the merge of the port and key changes.

## [0.57.12-rc6] - 2026-12-10 (Beta)

- The tag step in the updater test aborted without a word when no tag passed the filter: the loop then returns status 1 and `bash -e` ends the step before the actual message appears. The older filter line had the same trap.

## [0.57.12-rc5] - 2026-12-10 (Beta)

- Docs: a cluster sitting on 0.57.12-rc1, -rc2 or -rc3 cannot update itself, because those three answer each other with 401. The update guide now says each node has to be updated once on its own there, followers before the main node.
- The cluster test in the build no longer runs with two nodes below 0.57.12-rc4, because such a pair fails with 401 whatever the build under test contains. Until two published releases from rc4 on exist, the test is skipped and says why.

## [0.57.12-rc4] - 2026-12-10 (Beta)

- Cluster: the update check and pulling other nodes' queries failed with 401. The hardening binds the peer token to method and path, but the caller minted the path including its query part (`?target=…`) while the endpoint only knows its own fixed path. This hit clusters where both nodes run 0.57.12-rc1 or newer: the cluster update was impossible there and the live feed showed only local queries. Tokens from older nodes keep working.
- Certificates: when the HTTPS listener is running but no request has ever arrived over HTTPS, the page now says so plainly and names the missing published port. It used to show only a general question, and pressing Open led to "not available".

## [0.57.12-rc3] - 2026-12-10 (Beta)

- Query log: searching for a device name finds matches again. Since the security hardening the search term went to the database, which knows domains and addresses but not the names you gave your devices, so a search by name came back empty unless a country or network filter was set as well.
- Query log: when the database read fails, that is now a warning in the journal. The page used to show an empty list without a word, indistinguishable from "nothing found".
- The JustDNS CA is shown as the same one everywhere. It is managed under Settings > Certificates, with validity, fingerprint and the certificates it issued. JustPort and JustHome show that same CA with its name and fingerprint instead of a block of their own, so it no longer looks like two different CAs. There is still one CA per instance, nothing is replaced, and CAs already installed stay valid.
- Every generated certificate shows the fingerprint of the CA that issued it.
- The CA can be downloaded as `.crt` and as `.pem` in every place it appears, including on the individual certificates. Both formats used to exist only under Modules.
- Updater: a port that is taken on the host now only costs itself. Another service on 80 or 443 used to make the container start without any ports at all and set a marker that ruled out the dashboard port 9443 for good. Now exactly the taken port is dropped, the rest stay published, and the declined one is listed in `/data/update/ports-declined`. An old marker only applies to 80 and 443, so 9443 gets another try.
- Updater: when a port is missing and free on the host, it is written into `docker-compose.override.yml` while idle as well, instead of waiting for the next version jump. A `docker compose up -d` then recreates the container with the port.
- Updater: Compose files named `compose.yaml`, `compose.yml` and `docker-compose.yaml` are found. Only `docker-compose.yml` counted before; anything else was treated as an install without Compose, which meant no ports added and no version pinned in `.env`.
- Updater: missing ports are added on an install without a Compose file too (`docker run`, Portainer), since the update recreates the container anyway.

## [0.57.12-rc2] - 2026-12-10 (Beta)

- Network: new *Listen on IPv6* toggle under Settings > Network > Access. Binds every listener on `[::]` (dual-stack) instead of `0.0.0.0`, so IPv6-only devices can reach JustDNS directly. Restart required. Explicit `JUSTDNS_*_LISTEN` environment variables take precedence.
- Health: IPv6 badge in the listener row. Warning when Listen on IPv6 is enabled but host networking is not detected.

## [0.57.12-rc1] - 2026-12-09 (Beta)

- Security hardening: 16 findings from a security audit fixed (4 High, 12 Medium).
- HA: only the primary node may issue config push, update and drain. Sync key requires at least 32 characters with mixed character classes, new endpoint generates a secure key. Plaintext downgrade of ha.json blocked. Peer auth tokens now include method and path (replay protection). Roster URLs validated against metadata/link-local addresses.
- Auth: MFA re-enrolment requires password + TOTP + session binding. MFA disable also requires TOTP code. API tokens track last-used timestamp. Token revocation deletes associated sessions.
- DNS: SSRF protection for forwarding targets (private IPs admin-only). net_guard blocks private/loopback. EDNS amplification clamped to 4096/512. Per-IP UDP buckets and TCP deadline against DNS flooding. Cache byte budget and RRset cap.
- Lists: subscription URL paths redacted in logs/API.
- Dependency: serde_json 1.0.157 (RUSTSEC-2026-0650).

## [0.57.11-rc1] - 2026-12-09 (Beta)

- Overview: *Busiest clients* shows the PTR name from Conditional Forwarding for devices without a name of their own, like the log does. Before, only the IP showed.
- Conditional Forwarding: rules that provide device names carry the *Names* tag in the list.
- Conditional Forwarding: a domain rule with a target server in your own network offers *Also fetch device names*. Switched on, saving also creates the network rule for the server's /24 network. Not shown when a network rule already covers it.

## [0.57.10] - 2026-12-09

- Dashboard over HTTPS applies to every node in an HA cluster: switch, certificate and HTTP redirect come from the main node. Before, the setting was per node and could not be changed on a follower at all. The redirect only applies on a node once it has been opened over HTTPS there, so an unpublished port 9443 locks nobody out. Older nodes keep their own setting until they are updated.
- Dashboard over HTTPS: the card now names the ports for your own reverse proxy, 8080 for HTTP and 9443 for HTTPS, and says plainly that 80 and 443 belong to the module web server. Plus a note on `X-Forwarded-Proto` and on first-run setup behind a proxy.
- Joining a cluster over an HTTPS address: nodes no longer check each other's certificate. With the dashboard open over HTTPS the HTTPS address goes in and the join works, instead of failing on the unknown JustDNS CA certificate. `http` addresses are unchanged. This applies to node-to-node connections only; JustACME, lists, notifications and updates keep checking.

## [0.57.10-rc1] - 2026-12-09 (Beta)

- Dashboard over HTTPS applies to every node in an HA cluster: switch, certificate and HTTP redirect come from the main node. Before, the setting was per node and could not be changed on a follower at all. The redirect only applies on a node once it has been opened over HTTPS there, so an unpublished port 9443 locks nobody out. Older nodes keep their own setting until they are updated.

## [0.57.9] - 2026-12-09

- JustHome: portals can run over HTTPS. Switch *HTTPS with a local certificate* in the portal settings, certificate from the JustDNS CA (the same as for JustPort), renewed automatically. HTTP then redirects to HTTPS, CA download in the portal settings, the card shows *HTTPS*. The switch syncs in an HA cluster, older nodes pass it on.
- JustHome docs: removed the wrong note that a certificate of your own on the module web server gives HTTPS for `home.justdns`. New section on HTTPS with a local certificate.

## [0.57.8] - 2026-12-09

- Dashboard over HTTPS: the card now says that port 9443 has to be published, shown when the listener runs but the page was not opened over HTTPS. *Running on port 9443* refers to the container, not to reachability from outside.
- The updater now also adds port 9443, previously only 80 and 443. Anyone who installed before it existed gets the dashboard over HTTPS reachable with no manual work. If the port is taken the container starts without the ports, as before. Your own `docker-compose.yml` is never written, the override file is only appended to, and an override you edited by hand is left alone.
- Docs: encrypted DNS and high availability explain DoH with two nodes (browsers take one URL, fallback via Windows 11 per-server templates), why DoH does not belong behind a reverse proxy, and one proxy entry per node for the dashboard.

## [0.57.7] - 2026-12-09

- Private networks only is on for a fresh install: JustDNS refuses queries from public IP addresses out of the box. Existing installs keep their own setting, so a deliberately public resolver does not go dark after an update.
- README: the quick start now says `https://<host>:9443` instead of `http://<host>:8080`, the single-container commands publish port 9443, and `JUSTDNS_WEB_HTTPS_LISTEN` is listed.
- Docs for encrypted client DNS: the hostname belongs in the router, not as a rewrite in JustDNS, otherwise encrypted access hangs on unencrypted resolution by the same instance. New section on DoH over a certificate carrying an IP address, with no name resolution at all.

## [0.57.6] - 2026-12-09

Everything from the betas 0.57.6-rc1 to 0.57.6-rc5 in one stable release.

- **Removed the custom block page**: setting, modes, server and page are gone. A blocked name is answered with the null IP or NXDOMAIN again, as set under *Answer for blocked domains*. Access requests go with it, page and queue included.
- The shared web server on ports 80 and 443 stays and is now the **module web server**: JustHome serves its pages there, JustPort its reverse proxy. It runs as soon as a portal or a web page name is configured.
- New settings category **Module web server**: this node's address, the certificate for port 443 and the switch for your own reverse proxy. These fields used to sit under *Block page*; existing values are kept.
- **Protection tidied up**: the *Block ads & trackers* and *Block malware* switches are gone, along with the built-in lists. Only configured lists block now (your own list and subscriptions), without a list everything resolves. The overview says *not filtering yet* while no block list is configured, and links the ready-made lists.
- **Uncloak CNAME** only checks CNAME targets against configured block lists, and no longer blocks a second time during a pause.
- **New installs run over HTTPS right away**: dashboard on port 9443, HTTP on 8080 redirects there. Existing installs keep their settings.
- Settings > Network: new switch **Private networks only**. When on, JustDNS only answers queries from private IP ranges (RFC 1918, RFC 4193, loopback, link-local), public source IPs get REFUSED. Stops abuse as an open resolver.
- New **MCP server** (read-only access to the JustDNS API over stdio), with a note on the account page and search via Ctrl+K.
- High availability: tombstones of removed nodes no longer show up under `/api/nodes`. Older nodes in a mixed cluster are served the dropped switches as off, so the sync checksums match again.
- Old settings still load: `blockAdsTrackers`, `blockMalware` and `blockPage` drop on the next save, address, certificate and reverse-proxy switch are kept.
- API: removed `/api/access-requests`; `lists.ads` and `lists.malware` gone from `GET /api/diag`, metric `justdns_list_entries` without those two lists; `/api/node-config` names the fields `serverIpv4` and `serverIpv6` (old names still accepted); certificate usage reports `portal`.
- Environment variables `JUSTDNS_PORTAL_HTTP_LISTEN` and `JUSTDNS_PORTAL_HTTPS_LISTEN`; the old names still work. `JUSTDNS_ACCESS_PATH` is gone.
- System & diagnostics: area `blockpage` is now `portal`, existing entries stay readable.
- Docs: removed the block-page and access-request guides, new MCP guide, every other guide and the READMEs updated.

## [0.57.6-rc5] - 2026-12-09 (Beta)

- Settings > Network: new **Private networks only** switch. When enabled, JustDNS only answers queries from private IP ranges (RFC 1918, RFC 4193, loopback, link-local), public source IPs get REFUSED. Prevents abuse as an open resolver.

## [0.57.6-rc4] - 2026-12-09 (Beta)

- Fresh install: the dashboard runs over HTTPS on port 9443 right away, HTTP on 8080 redirects there. Existing installs keep their current setting.
- Protection: removed the **Block ads & trackers** and **Block malware** switches together with the built-in ads and malware list. Only configured lists block now (own list and subscriptions), without a list everything resolves.
- **Uncloak CNAME tracking** checks CNAME targets only against configured block lists.
- Devices and groups: lists `ads` and `malware` no longer in the policy editor, old entries are ignored.
- Old settings with `blockAdsTrackers` / `blockMalware` still load, the fields drop on the next save.
- Overview: its own state **is not filtering yet** while no block list is configured, linking to the ready-made lists.
- The CNAME check no longer blocks a second time during a pause when the name already passed the name check.
- High availability: older nodes in a mixed cluster receive the removed switches as off, so they stop their built-in lists and the sync checksums match again.
- API: removed `lists.ads` and `lists.malware` from `GET /api/diag`, metric `justdns_list_entries` without `list="ads"` / `list="malware"`.
- Docs: README, docs index, lists, settings, policies, blocked services, access requests, query log, metrics, certificates, setup, Docker.

## [0.57.5] - 2026-12-08

- Account menu: API token count and language switch no longer stick out on the right of the menu, the menu grows to its widest row, long labels wrap on narrow screens.

## [0.57.4] - 2026-12-08

- Certificates: one JustDNS CA per cluster for JustPort and the certificate store. Generated certificates (incl. Standard) issued from it, lifetime at the public maximum (200 days, later 100/47) instead of until the year 4096, renewed automatically with a third left.
- Certificates: type "Self-signed" now "JustDNS CA", "Download CA" gives the JustDNS CA. No CA key per certificate any more.
- Migration: a CA limited to `.justdns` is replaced once on the main node, devices install the new CA again. Generated certificates are issued again automatically, uploaded and JustACME certificates unchanged.
- Note: the JustDNS CA is no longer limited to `.justdns`, install it on your own devices only.
- HA: DoT/DoH and block page reload a certificate changed through the cluster sync right away.
- Certificates: list icons no longer overlap the name.
- Docs: certificates, encrypted DNS, JustPort.

## [0.57.3] - 2026-12-08

- Health: container RAM without a visible limit has a bar again like the disk, scaled to the peak (peak at 80 %), note below.

## [0.57.2] - 2026-12-08

- Health: Docker containers without a limit no longer show the host's RAM as the limit (0.57.1 showed e.g. 31 GB instead of the LXC's 4 GB). Limit only from a Docker limit, directly in an LXC/on the host or from an LXCFS `/proc/meminfo` mount; otherwise usage only, no bar, with a link to the guide.
- Docs: Health, showing the RAM limit inside a container (`mem_limit` or the LXC's `/proc/meminfo`).
- README: use of AI, code always reviewed by the developers.

## [0.57.1] - 2026-12-08

- Health: container RAM without a Docker limit is now measured against the visible RAM (inside an LXC the LXC's, otherwise the host's) instead of the peak. Text "of X available, no container limit", warning above 85 % there too.
- Docs: Health.

## [0.57.0] - 2026-12-08

Everything from the betas 0.57.0-rc1 to 0.57.0-rc35 in one stable release.

- New: **Modules** tab with every module switch. Each new module starts off, nothing to do on update.
- New module **JustZone**: your own zones on the home network (e.g. `home.arpa`) with wildcards, A/AAAA, CNAME, TTL per
  entry and the **Pass on** entry type. "Test a name" field, synced per zone in a cluster, part of the backup.
- New module **JustPort**: short names such as `kino.justdns` for services on the home network (web page, Minecraft via
  SRV, other). With your own domain and certificate it runs as a reverse proxy with HTTPS, WebSocket, access list,
  sign-in (JustDNS login with MFA and allowed accounts, or Basic auth), header rules and limits. Local JustDNS CA for
  `https://name.justdns` (`.justdns` only, install once per device, one CA for all nodes in a cluster).
- New module **JustConnect**: SSH to devices on the home network right in the browser, JustDNS users only, rights per
  folder, Ed25519 keys or passwords stored encrypted, host key check, optional second factor.
- New module **JustACME**: certificates from Let's Encrypt or ZeroSSL via DNS-01, wildcards included (Cloudflare, deSEC,
  Hetzner, RFC 2136). Auto-renew 30 days before expiry, only the main node orders, removing revokes at the CA.
  Certificates can also be picked for rewrites, JustZone and JustPort.
- Dashboard over **HTTPS** on its own port 9443 (Docker: publish `9443:9443/tcp`), redirect from HTTP optional.
- New: **recursive resolution** from the root servers with its own DNSSEC validation, off by default, falling back to
  the upstreams is a separate switch. Local names never go to the root servers.
- Custom upstream resolvers: DoT with a hostname only, DoH with a URL and its own path, IP optional. A port in
  `JUSTDNS_UPSTREAMS` is kept.
- Memory: much less RAM. Block feeds share one table, the query log database has a smaller budget, memory goes back to
  the system regularly.
- Allows win against every blocking source (phishing, NRD, CNAME uncloaking, response IP filter), the AdGuard notation
  `@@||example.com^` is understood everywhere. Allows per device and group are visible and removable.
- New **Health** page: container RAM, container disk, CPU, upstreams, lists and updater per node, every node in a
  cluster. Warning when `/data` is not in a volume.
- High availability tidied up: tabs Nodes, History & diagnosis, Tools. The cluster update runs from
  **System & diagnostics**. Connection test and HA diagnostics bundle removed, the support bundle includes the HA part.
- Updates: note "Refresh the updater once" with a command to copy. Health checks its own DNS listener, an update without
  working DNS or without reachable upstreams is rolled back. The version is read from the image (NAS with a fixed
  `APP_VERSION`). Old images are pruned.
- Query log: **Download** as TXT, CSV or JSON Lines, "recursive" marker, decision path names the JustZone entry.
- System & diagnostics: **Done** button on current problems, wrong input only in the audit log.
- JustHome: groups freely on a 12-column grid, width per group, switch "Check reachability".
- Interface: faster (pages load on first open, smaller start bundle), account menu top right, about 560 German texts
  reworked and terms unified.
- Cache: setting "TTL of blocked answers" (10 seconds by default), NXDOMAIN and NODATA carry an SOA.
- The backup now also holds user accounts, JustConnect, JustACME, zones and JustPort.
- Cluster: older nodes pass new collections through. For JustZone pass-on entries, the JustPort proxy and the JustHome grid,
  update every node first.
- Maintenance: hickory 0.26.4, zip 9.9.
- Docs: new guides JustZone, JustPort, JustConnect, JustACME, recursive resolution and Health, all others extended.

## [0.57.0-rc35] - 2026-12-08 (Beta)

- New **Health** page: container RAM (cgroup, not host), container disk, CPU, upstreams, lists, version, updater per node. Cluster: every node via the sync.
- Updater status: Running, Outdated, No heartbeat, Not set up. Command to copy + guide link, no start command for "No heartbeat".
- Warning when `/data` is not in a volume (data would be lost on update).
- Updating stays under **System & diagnostics** only. Tiles from there moved to Health, uptime + updater removed from **High availability**.
- New: `GET /api/cluster/health`.
- Docs: Health, refreshing the updater by hand, updater not responding.
- High availability: **Cluster update** tab removed. The cluster update now runs only from **System & diagnostics** (**Update cluster**).
- High availability > Tools: **Test connection** and **Diagnostics bundle** removed, along with `POST /api/ha/test`, `GET /api/ha/diagnostics` and `GET /api/ha/peer-diag`. The support bundle under System & diagnostics still includes the HA part.
- Docs: high availability, updates, Raspberry Pi.

## [0.57.0-rc34] - 2026-12-07 (Beta)

- JustPort: **Allowed accounts** for the JustDNS login is now a list of all accounts on the instance to click instead of a text field. Nothing selected = every account. Deleted accounts still stored show as "deleted" and can be unticked.
- Docs: JustPort.

## [0.57.0-rc33] - 2026-12-07 (Beta)

- Recursive DNS: no more `exceeded max validation depth` errors in the log, e.g. for `mtalk.google.com` (DNSSEC check looped on unsigned subzones such as `l.google.com`).
- Recursive DNS: `www.apple.com` resolves again (stopped at the recursion limit before).
- hickory 0.26.4.
- JustPort: signing in with the JustDNS login on `name.justdns` and own domains works again (message "Access to this site is not allowed from here."). Login pages send `Referrer-Policy: same-origin` instead of `no-referrer`.
- JustPort: "target not reachable" now logs the reason as a warning.
- JustPort: switch **Check the target's certificate** also right under the target once it starts with `https://`.

## [0.57.0-rc32] - 2026-12-07 (Beta)

- German UI: about 560 texts reworked, clumsy translations and grammar fixed, consistent terms throughout.
- German names: Block/Allow is now **Block- & Freigabelisten**, blocked services **Dienste blocken**, access requests **Zugangsanfragen**.
- Overview: removed doubled full stop at the end of the summary.
- Docs: German guides follow the new terms.
- Page analysis: **Allow** now asks whether for the device only or for everyone.
- Lists: allows of single devices and groups show in the **Allowed** card and can be removed with ✕.
- API: `DELETE /api/clients/allow` with `target` or `group` and `domain`, audit `clients.allow.remove`.
- Docs: lists.
- JustPort: **HTTPS with a local certificate** for **Home network only**. `https://name.justdns` runs as a reverse proxy with all proxy settings (headers, host, access list, sign-in, limits, WebSocket), `http://` redirects to HTTPS. Suits services that need HTTPS at home, e.g. Vaultwarden.
- JustDNS CA for `.justdns`: install once on every device (download `.crt`/`.pem` on the JustPort page, install steps per system). P-256, 10 years, name constraint only `.justdns`, no IP addresses. Warning from one year before expiry, **Create new CA** replaces it.
- Certificate per short name from that CA, lifetime at the public maximum (CA/B SC-081: 200 days, from 2027-03-15 100, from 2029-03-15 47), renewed automatically with a third left.
- Cluster: one CA for all nodes, created by the main node, synced with its key encrypted (collection `localCa`). Switch per entry in collection `justportLocalTls`, older nodes pass both on and keep the `302` redirect.
- HTTP on a gated entry without its certificate yet: `503` instead of a redirect, `421` for a mismatched HTTPS request. Unreadable CA files are kept as `.broken-<time>` once **Create new CA** replaces them.
- Data: new folder `local-ca` in the data directory (`JUSTDNS_LOCAL_CA_DIR`), entry field `localTls`.
- API: `GET /api/justport/local-ca`, `GET /api/justport/local-ca/justdns-ca.crt|.pem`, `POST /api/justport/local-ca/rotate`. Audit `justport.ca`.
- Docs: JustPort, Docker, Backup.

## [0.57.0-rc31] - 2026-12-07 (Beta)

- JustACME: Remove first revokes the certificate at the CA (Let's Encrypt, ZeroSSL), then deletes it from the certificate store. Revoked via the ACME account (reason cessationOfOperation), certificate key as fallback. CA unreachable: stops with an error, **Delete without revoking** as a way out. Expired ones without revoking.
- Certificates: deleting a JustACME certificate without an order revokes it too, CA from the issuer.
- API: `DELETE /api/acme/orders/{id}` and `DELETE /api/certs/{id}` take an optional `?force=true`, `502` when revoking fails. Audit detail `revoked`, `not revoked`, `expired`.
- Docs: JustACME, certificates.
- Log: detail panel on the right now starts level with the table.
- Cluster: if applying a sync fails halfway (e.g. a store write error), passed through entries are no longer
  deleted cluster wide. Covers entries that become readable after an update and entries from a newer node this
  version cannot read. The next sync takes them over.
- JustZone: new entry type **Pass on**. The zone does not answer the name, it takes the normal path with Conditional Forwarding, block lists and upstream. An exact entry beats the wildcard (`mail` passes on despite `*`), `*.cdn` passes on every name below `cdn`.
- A CNAME onto a pass on name resolves its target upstream and carries the **unfiltered** tag.
- Test a name shows which entry passes on.
- Cluster: older nodes cannot read a zone with a pass on entry, update all nodes first.
- Docs: JustZone guide.

## [0.57.0-rc30] - 2026-12-07 (Beta)

- JustPort: page rebuilt in three steps: target with live check, open in the home network only or with an own domain and HTTPS, proxy settings as collapsed rows with a summary.
- Proxy settings per entry with an own domain:
  - Who may enter: everyone or only certain networks (IP, CIDR) and device groups, everyone else `403`.
  - Sign-in: JustDNS login (page under `/.justport/login`, MFA, allowed accounts) or Basic-Auth (password only as Argon2id hash). Throttled like the dashboard, audit `port.login`. The sign-in cookie or Basic-Auth header never reaches the target, the target cannot set the sign-in cookie. A password/MFA reset ends the sign-in.
  - Headers to the target: `Host` = domain or target address, set/remove own headers.
  - Response headers: presets for `Strict-Transport-Security`, `X-Frame-Options`, `Referrer-Policy`, `X-Content-Type-Options`, `Content-Security-Policy`, plus own ones.
  - Connection: WebSocket switch, check the target's certificate, response timeout, idle, max upload (`413`).
- Entries without settings behave as before, only paths under `/.justport/` are reserved on every own domain.
- The access list always checks the address of the connection, `X-Forwarded-For` does not count.
- Cluster: settings in their own collection `justportProxy`, HTTPS of protected entries in `justportGatedCert`. Older nodes do not serve protected domains, update all nodes.
- Docs: JustPort guide.

## [0.57.0-rc29] - 2026-12-07 (Beta)

- JustACME, account: one tile per CA with state (Ready, Not checked, Error, Credentials missing), check marks for credentials, account key, registration and certificates.
- **Check now** creates the account at the CA right away, the CA's answer shows in the tile, audit `acme.account.check`. ZeroSSL: **Save and check**.
- New EAB credentials create a new ZeroSSL account.
- Fix ZeroSSL: longer waits (request 120 s, validation 10 min, issuance 15 min), wait for `ready` before finalizing. Let's Encrypt unchanged.
- Adding a certificate: names without a zone at the DNS provider (a typo, for example) are refused right away.
- New API route `POST /api/acme/accounts/{ca}/check`, `GET /api/acme` returns `accounts`. Account status per node in `justacme.json` (`accountStatus`), old files load unchanged.

## [0.57.0-rc28] - 2026-12-07 (Beta)

- System, current problems: **Done** button per row (admin, per node), audit entry `support.ack`. If the error happens again, it shows up again.
- Input mistakes (wrong password, wrong MFA code, invalid input) no longer listed as problems, only in the audit log. Sign-in throttling stays listed as its own problem.
- Fix: a failed `token.create` stayed listed, a later successful creation now clears it.
- Errors reported by the web interface: control characters and line breaks removed, reporting account shown.
- New API route `POST /api/support/problems/ack` (admin only).
- JustPort: own domain with certificate now goes through a small reverse proxy instead of a `302` redirect. The
  address bar keeps the own domain, the target's IP and port stay hidden, WebSockets pass through.
- Target over HTTP or HTTPS, the target's certificate is not checked (self-signed in the home network works).
- `Host` = own domain, plus `X-Forwarded-For`, `X-Forwarded-Proto`, `X-Forwarded-Host`; redirects of the target to its
  own address are rewritten to the domain.
- `http://` of the own domain and the short `.justdns` address redirect to `https://` of the domain, only while the
  certificate is served.
- Target names resolved through JustDNS, start path only for page loads of `/`, limits for target connections and
  WebSocket tunnels.
- Note: through the proxy every device with access to port 443 reaches the target.
- Entries without an own domain unchanged (`302`).
- Docs: JustPort guide.

## [0.57.0-rc27] - 2026-12-07 (Beta)

- Query log: **Download** button. Period 1, 2 or 4 hours or any number of minutes, formats TXT, CSV (semicolon or
  comma, UTF-8 with BOM) and JSON Lines, optionally gzip. Active filters optional, default the full log. At most 24
  hours and 1,000,000 rows, streamed, one download at a time, at most 20 per user in 10 minutes, audit entry `queries.export`.
- New API route `GET /api/queries/export` (every signed-in role, like the query log).
- Docs: download section in the query log guide.

## [0.57.0-rc26] - 2026-12-07 (Beta)

- JustPort: HTTPS without a certificate warning. Web entry optionally with a certificate (existing, JustACME or request
  a new one) and a domain of your own the certificate covers. Default stays `.justdns` without a certificate.
- Own domain is answered internally with the node, never sent upstream, no rewrite needed.
- HTTPS on the block page port 443, certificate per name via SNI, renewed certificates without a restart.
- Lock badge with state in the JustPort list, a matching JustACME entry is reused.
- Certificate/JustACME entry linked by JustPort cannot be deleted, "used by" JustPort.
- `justport.json`: optional `publicName`, `certId` or `acmeOrderId` per entry, old files load unchanged.
- HA: HTTPS part in a collection of its own `justportCert`, older nodes pass it through.
- Fix: names under `.justdns` count as local, the certificate dialog no longer offers a JustACME request for them.
- Certificate must cover the domain, otherwise saving is refused. Duplicate domain from the cluster: journal entry.
- Docs: JustPort guide de+en.

## [0.57.0-rc25] - 2026-12-07 (Beta)

- JustHome: place groups freely on a 12 column grid. The grid shows while dragging, the group snaps in, others move
  down, gaps stay.
- Width per group 3 to 12 columns via the bottom right corner, wide groups show several tiles side by side.
- Groups can now be dropped into empty areas and dragged from the bottom to the top, edit mode leaves room below the
  last group.
- Existing portals are spread over three columns the first time they open, gaps next to tall groups get filled.
  Narrow screens and search: groups flow as
  before.
- Portal data: optional field `layout` per group (column, row, width). Nothing to do on update, in a cluster update every
  node first, then arrange.
- Docs: grid and width in the JustHome guide.
- Allows of your own (global, group, device, schedule) now hold against every block source: the phishing and NRD
  block, CNAME uncloaking (a blocked CNAME target of an allowed domain, e.g. with rotating CDNs) and the response-IP
  filter including AAAA still blocked allowed domains, depending on the answer only now and then. Covers subdomains
  too. Entries from allow subscriptions still only lift block lists and services.
- Allows written as `@@||example.com^`, `@@||example.com^$important` or a URL (`https://www.example.com/page`) are
  understood: global list, devices, groups, schedules and allow subscriptions in AdGuard format. Before, such entries
  were silently ignored on devices and groups, rejected globally, and allow subscriptions in `@@` syntax failed to
  download. Such subscriptions become active after the update. New entries on devices, groups and schedules are
  stored as the host.
- A device with rules of its own but no group of its own inside a named range keeps the allows of the range, its
  group and their active schedules (they were lost before). Devices with a group of their own inherit nothing.
- Releasing an access request only for a real host name.
- Docs: lists and policies guides extended (allow against every block source, spellings, IPv6 note).

## [0.57.0-rc24] - 2026-12-06 (Beta)

- Web UI faster: switching tabs no longer reloads the whole app (sign-in, settings and account were fetched again on
  every click). Overview shows the last figures right away when you come back, clock and nodes load in the background.
- Pages load on first open, start bundle 1.5 MB to 0.8 MB, UI files sent gzip compressed (about 250 kB instead of 825 kB).
- Query log: two read connections, overview clock, nodes and range no longer wait for each other. Privacy evaluations
  cached for 60 seconds.

## [0.57.0-rc23] - 2026-12-06 (Beta)

- Certificates for DNS rewrites and JustZone entries: when adding or editing, pick an existing certificate,
  none (default) or request a new one through JustACME, if a DNS provider with API token is set up.
  - Picker groups matching certificates first, a matching JustACME entry is reused instead of ordered twice.
  - Lock in the list shows the state: valid, expires within 30 days, pending, failed, missing or not covering
    the name.
  - Local names (.lan, .home.arpa, fritz.box and the like) cannot request one, no public CA issues for them.
  - A linked certificate or JustACME entry cannot be deleted while a rewrite or zone entry points at it.
  - HA: links sync to every node, older nodes pass them on unchanged.
- Docs: rewrites, JustZone, JustACME and certificates guides updated.

## [0.57.0-rc22] - 2026-12-06 (Beta)

- New top tab Modules right of Settings: Overview with all module switches (admins), below it the pages of
  JustHome, JustPort, JustZone, JustConnect and JustACME. Removed from Devices and Settings. Old links to
  Settings > Modules lead to the new tab.

## [0.57.0-rc21] - 2026-12-06 (Beta)

- JustACME: step by step guide right in the dashboard. In the DNS provider dialog "How to set up …" opens the
  steps for Cloudflare, deSEC, Hetzner or RFC 2136 (with BIND example), under Account the steps for ZeroSSL.
- Docs: JustACME guide with a step by step section per provider.

## [0.57.0-rc20] - 2026-12-06 (Beta)

- New module JustACME: real certificates from Let's Encrypt or ZeroSSL via DNS-01, wildcards included. Off until
  switched on under Settings > Modules.
  - DNS providers: Cloudflare, deSEC, Hetzner, RFC 2136 with TSIG. Test finds the zone without changing anything.
  - Auto renew switchable per certificate, on by default: new certificate 30 days before expiry. Renew now always
    works.
  - Steps live in the table, failures with reason, retry after 1, 2, 4 hours up to once a day, notification on the
    first failure.
  - Certificates land in the certificate store, type JustACME, selectable for DoT, DoH, block page and dashboard.
    Key ECDSA P-256.
  - HA: only the primary orders (none without a primary), providers, account and keys go encrypted to every node.
  - Backups contain providers, certificate list, account and keys.
- Dashboard over HTTPS: own port 9443, switch and certificate under Certificates, this node only. Port 8080 stays
  open, redirect from HTTP to HTTPS optional.
- Certificates: shows dashboard and JustACME under Used by, a certificate managed by JustACME cannot be deleted
  there.
- Dashboard over HTTPS: redirect only switchable over HTTPS, temporary and uncached; session cookie Secure after
  a login over HTTPS.
- Nothing to do on update, the module starts off. Docker: to use the dashboard over HTTPS publish `9443:9443/tcp`
  (new in docker-compose.yml, not needed with `network_mode: host`).
- Docs: new JustACME guide, certificates, backup, high availability, settings and Docker updated.

## [0.57.0-rc19] - 2026-12-06 (Beta)

- Own upstream resolvers: DoT with just a hostname, DoH with a URL including a custom path, IP optional.
- Without an IP: bootstrap through the profile servers or `JUSTDNS_UPSTREAMS`, never through the server itself; checked
  every 30 minutes and on every change, up to two IPs per hostname.
- Test works without an IP too.
- JustHome: new switch "Check reachability" per page (background and style). Off: no checks, no status marks on
  tiles and groups. Per-tile switches are kept.
- Docs: settings (own resolvers), JustHome.

## [0.57.0-rc18] - 2026-12-06 (Beta)

- JustConnect uses the full window width and height, the device list is wider with larger rows and no longer
  scrolls sideways. Long names end with "…".
- JustConnect: admins rename folders with the pen next to the folder name, empty folders can be deleted there.
- JustConnect: the second factor is asked once when opening JustConnect, not before every session. After one valid
  code any number of sessions open until sign-out, at most 12 hours. The setting is now called "Second factor when
  opening JustConnect".
- JustConnect: "Back to the workbench" is now "Back to connections".
- JustConnect: if the WebSocket to JustDNS does not open, the session says so and points to the reverse proxy,
  instead of a plain "connection dropped". JustDNS logs why it refused a session (no WebSocket upgrade from the
  proxy, origin, expired ticket, missing right, unreadable credential).
- Overview: with recursive resolution on, "Recursive (root servers)" sits at the top of the resolver response
  times. Upstreams below it are marked as answers from the last 24 hours, from before switching or from falling
  back.
- Nothing to do on update.
- Docs: JustConnect behind a reverse proxy, second factor and folders; recursive resolution in the overview.

## [0.57.0-rc16] - 2026-12-06 (Beta)

- Query log: recursively resolved queries carry the tag "recursive". Details read "Resolved by JustDNS itself
  from the root servers", the resolver filter and the overview show "Recursive (root servers)".

## [0.57.0-rc15] - 2026-12-06 (Beta)

- New module JustConnect: SSH to your devices right in the browser. Off until switched on under Settings > Modules.
  - No extra logins, only the users from JustDNS. Rights per folder and user: connect, use credentials, manage. A
    device can get its own rights, editors can create private connections.
  - Credentials: generate an Ed25519 key, import a key (OpenSSH or PEM) or a password. Stored encrypted, never shown
    again after saving.
  - The host key is confirmed on first connect, a changed key blocks the connection.
  - New connection with IP and port, suggestions from the device list and JustPort. The port is checked only once a
    port is entered. Reachability of every device in the list, checked again every minute.
  - Optional TOTP before every session, off by default.
  - Only addresses in the local network, at most 8 sessions per user and 32 in total, no recording. The audit log
    notes sessions and changes. API tokens have no access.
  - HA: folders, connections, rights, host keys and credentials go to every node over the encrypted sync.
- Backups now also contain all user accounts (role, password hash, two-factor, API tokens) and JustConnect with keys
  and passwords. After a restore the passwords from the backup apply, the account running the restore keeps its
  current password, MFA and admin role. Changed accounts sign in again. Older backups without accounts leave the existing accounts as they are.
- Audit log shows JustPort changes with text instead of the internal name.
- Nothing to do on update, the module starts off.
- Docs: new JustConnect guide, backup, setup, high availability and users, roles and MFA updated.

## [0.57.0-rc14] - 2026-12-06 (Beta)

- New: recursive resolution. On request JustDNS asks the root servers and responsible name servers itself instead of
  forwarding to upstream resolvers. Switch under Settings > Upstream resolvers > Resolve yourself, off by default.
  - Fallback to the upstreams on errors as its own switch, off by default (purely recursive).
  - IPv4 roots always, IPv6 roots only with a global IPv6 route.
  - DNSSEC on: signatures are checked locally from the root trust anchor.
  - Local names (`.local`, `.lan`, `home.arpa`, `fritz.box`, private reverse zones, names without a dot) never go to the
    root servers. NXDOMAIN, with fallback on the upstreams answer them.
  - At most 128 recursive lookups at the same time, 16 per domain. 0x20 on, small recursor cache with TTL caps.
  - `localhost` answers `127.0.0.1` and `::1`, names without a dot an empty answer.
  - JustZone and conditional forwarding apply first, filters and rewrites stay as they are.
  - CNAME chains are followed even when the target has no record of the asked type.
  - Query log shows `recursive` as the resolver. A test query every 30 seconds checks reachability, outages and
    recovery under System & diagnostics.
- Nothing to do on update, the new settings start off.
- Log level `normal`: chatty hickory modules (recursor, UDP, DNSSEC) only log errors.
- Docs: new guide Recursive resolution, settings and DNSSEC updated.

## [0.57.0-rc13] - 2026-12-05 (Beta)

- New module JustZone: your own zones in the home network, such as `home.example` or `home.arpa`. Off until it is
  switched on under Settings > Modules.
  - Wildcards: `*.home.example` matches every subdomain, `*.apps` everything below `apps`. Exact entry before
    wildcard, longer wildcard before shorter, longest zone wins.
  - Entries with IPs and address objects (A/AAAA) or as CNAME, TTL per entry, default TTL per zone (60 s).
  - Unknown names per zone passed on or NXDOMAIN. Missing type = empty answer.
  - CNAME targets in zones or rewrites resolved locally, otherwise via upstream + Conditional Forwarding, without
    block lists and response IP filter ("unfiltered" tag).
  - The zone itself and names between zone and entry answer NODATA instead of NXDOMAIN.
  - Order: rewrite, JustHome/JustPort, JustZone, Conditional Forwarding, filters, upstream.
  - Page under Devices with zones as accordion, "Test a name" field, note when a rewrite hides an entry.
- Decision trace in the query log names the JustZone entry.
- Address objects: a rename follows into zones, delete is refused while a zone uses it.
- Zones in their own file `zones.json` (`JUSTDNS_ZONES_PATH`), synced per zone in a cluster, part of the backup.
  Nothing to do on update.
- API `/api/justzone*`, writes admin only, changes in the audit log.
- Docs: new JustZone guide.
- Settings → Cache: new setting "TTL of blocked answers", default 10 seconds, 0 to 3600.
- NXDOMAIN and empty block answers (NODATA) now carry a SOA with this TTL as minimum, devices no longer cache them
  by their own default.
- Docs: Cache section in the settings guide.

## [0.57.0-rc12] - 2026-12-05 (Beta)

- Search (explore, Ctrl/Cmd+K): JustHome and JustPort can now be found, with a link to their guide.
- New account menu top right: badge with initial, username + role, arrow. Menu with name, role + rights,
  My account, Password and two-factor (tag On or Set up), API tokens with count, language DE/EN, Sign out.
- Ring around the badge shows the two-factor state: solid green = on, dashed amber + dot = not set up.
- Menu entries jump straight to the matching section on the account page.
- API: `GET /api/account` now also returns `tokenCount`.
- Docs: account menu in the users guide.

## [0.57.0-rc11] - 2026-12-05 (Beta)

- Updater now also removes old updater images and untagged images, after every update and on every start. The
  running image + its direct predecessor stay, for JustDNS and the updater alike.

## [0.57.0-rc10] - 2026-12-05 (Beta)

- New module JustPort: short names for services in your home network, like `kino.justdns` instead of
  `192.168.20.40:8096`. Off until switched on under Settings > Modules.
  - Web page: the name points at the node, port 80 answers with `302` to target + path + query. HTTPS for JustPort
    names is closed before any certificate, the browser falls back to HTTP.
  - Minecraft Java: the name points at the target IP, an SRV record `_minecraft._tcp` carries the port.
  - Other: the name points at the IP, the port is still needed.
  - Page with list, the way in three steps and a check (name, reachability, cluster).
- DNS: local answers can now carry SRV records (before only A/AAAA).
- Port 80 listener also runs with the block page off as soon as JustPort has web page names.
- Entries in their own file `justport.json` (`JUSTDNS_JUSTPORT_PATH`), synced per entry in a cluster, part of the
  backup. Nothing to do on update.
- JustHome portals and JustPort names can no longer overwrite each other.
- Docs: new JustPort guide.

## [0.57.0-rc9] - 2026-12-05 (Beta)

- Security: zip library 7.4 to 9.9, closes the known zip advisories. JustDNS only writes zip files (support
  bundle), no foreign archive is unpacked; the bundle stays the same.

## [0.57.0-rc8] - 2026-12-05 (Beta)

- Health: JustDNS asks its own DNS listener every 10 seconds over UDP and TCP. No answer (3 misses in a row,
  2 right after the start) makes `/api/health` fail with `dns`, the container turns unhealthy and an update
  without working DNS is rolled back. Before, only the web page counted.
- Health: new field `upstream` (`ok`, `fail`, `unknown`) in `/api/health`, whether the DNS upstreams answer.
  Hint only, never turns health red.
- Updater: rollback when the previous version reached its upstreams and the new one reports `fail` 3 times and
  never `ok` within 90 seconds (`JUSTDNS_UPDATE_UPSTREAM_TIMEOUT`). Active from the update after this one.
- Docs: updates and system logs guide describe the self-test and the upstream comparison.

## [0.57.0-rc7] - 2026-12-05 (Beta)

- Upstreams: a port given in `JUSTDNS_UPSTREAMS` (`ip:port`) is kept. Before, the query always went to port 53
  and failed when the resolver listens elsewhere.

## [0.57.0-rc6] - 2026-12-05 (Beta)

- Version: JustDNS reads its version from a file in the image. Some NAS apps (UGREEN, Synology) save the image's
  `APP_VERSION` in the container, after an update the dashboard then showed the old version and a cluster update
  waited on that node until it timed out. Fixed by itself on the next update, nothing to do.
- Updater: `APP_VERSION` and `JUSTDNS_UPDATER_VERSION` are never carried over to the new container; the version
  check before an update reads the image, not the container. The updater reads its own version from a file too.

## [0.57.0-rc2] - 2026-12-05 (Beta)

- Updates: note "Refresh the updater once" on System & diagnostics, only when the updater has to be refreshed by
  hand: an updater from before v0.56.0 (cannot update itself) or no updater at all (not on Unraid). One command to copy; it finds folder and Compose
  project by itself and needs no Compose plugin on the host. The note goes away once the new updater runs.
- Cluster update: the main node lists every node whose updater has to be refreshed, with address and command
  (nodes on this version or newer report it).
- Nodes report in the cluster whether their updater keeps itself current.
- Docs: updates and HA guide point to the note instead of long manual steps.

## [0.57.0-rc1] - 2026-12-05 (Beta)

- Memory: JustDNS uses noticeably less RAM, without losing a feature and without slower answers.
  - Block lists: all block feeds share one compact table, a domain on several feeds is stored once. Blocks
    still name the exact feed. Each lookup checks all feeds in one pass instead of one pass per feed.
  - Query log database: memory budget now a quarter of the RAM (128 to 1024 MB) instead of up to 60% of the
    container limit, at most 2 threads. The cache is emptied every 5 minutes when no query runs and it holds
    32 MB or more, so the database no longer keeps its full budget after a report.
  - Linux: at most 2 malloc arenas and freed memory goes back to the system every 5 minutes, so RAM no longer
    stays high after a report or a list refresh.
  - Per-device statistics: at most 10,000 domain entries per hour in total, the busiest devices first.
- Docs: lists, devices, Raspberry Pi and Docker guides describe the new memory budget.

## [0.56.0] - 2026-12-05

Everything from the betas 0.56.0-rc1 to 0.56.0-rc23 in one stable release.

- New: completely new dashboard **Horizont**. Light and dark theme, navigation bar with six areas, sub-pages as
  tabs, "All areas" with `Ctrl K`, floating tab bar on phones. Fonts bundled, no Google Fonts anymore.
- Overview: **day clock** of the last 24 hours (per hour or quarter hour, blocked inside, let through outside),
  period selection by hover, click and drag. In a cluster all nodes or a single node.
- Query log: every row explains its decision, "Allow for this device only" for blocked queries. Devices show
  "x% blocked", lists show "x hits today".
- High availability: tabs Nodes, History & diagnostics, Tools, Cluster update. Diagnostics verdict, sync history,
  config compare, load per node, connection test and failover drill. Alert when sync fails for longer. A removed
  node can be joined again, clear hints on failed joins.
- Updates: full-screen view with progress, also for the cluster update; the dashboard reloads onto the new version
  by itself. A version is offered only once its image build has finished green.
- Updater: the update clones the running container through the Docker API. Works with any Compose project,
  `docker run`, Portainer, Unraid and Synology; on macvlan and ipvlan IP and MAC address stay. The old container
  stays until the new one is healthy, rollback and resume after a restart included. Checks before every update,
  no downgrade.
- Updater: **keeps itself current**. Before an update it moves to the target version, when idle it catches up with
  the running JustDNS (also after an update by hand, Portainer or Watchtower). Nothing is pinned in `.env`.
  Updaters from before this release need one manual refresh, see the updates guide.
- Cluster update: every node is checked first, a problem stops the run before any node is touched; failures and
  rollbacks are shown at once with the reason.
- Update check: GitHub request limit is recognised, last result kept, tags then come from the registry. Optional
  `JUSTDNS_GITHUB_TOKEN`.
- Diagnostics: support bundle with all cluster nodes (anonymized), current problems, event journal and timeline per
  feature, reproduce an error with debug log for a while, startup and crash reports, hourly log files (24 hours).
- Page analysis: record one device for up to two minutes and see everything a page loads and what was blocked.
- API tokens for scripts and Home Assistant, `GET /api/integration`, webhook `event` field, token may start the
  cluster update. New Home Assistant guide.
- Audit log covers many more changes; Discord invite in the dashboard.
- Maintenance: Node 24, Debian 13.8, Docker CLI 29.10 in the updater (needs Docker 19.03 or newer on the host),
  libraries updated.
- Docs: no fixed updater versions anymore. The updater image gets a moving `:beta` tag; beta installs use
  `JUSTDNS_UPDATER_TAG=beta`, stable installs `latest`. Raspberry Pi guide and README no longer say beta only.

## [0.56.0-rc23] - 2026-12-05 (Beta)

- Updater: updates itself first. Before an update to a new version the updater starts its own image of that
  version, which takes over and runs the update with the newest logic. If that fails, the current updater does
  the update as before.
- Updater: catches up when idle. About every ten minutes it compares its version with the running JustDNS
  container and moves to the same version, also after an update by hand, with Portainer or Watchtower.
- Updater: no longer pins `JUSTDNS_UPDATER_TAG` in `.env`; a later `docker compose up` that puts it back on
  `:latest` is caught up again by itself. New setting `JUSTDNS_UPDATER_SYNC_SECS` (600 by default).
- Updater: image carries its version (`JUSTDNS_UPDATER_VERSION`); never moves to an older updater or below the
  running JustDNS. A new updater that cannot remove the old one waits instead of running in parallel.
- Docs: `docker.md` lists the updater settings, health timeout default corrected to 180 s.
- Docs: updates guide explains the self-maintaining updater and the one-time refresh for updaters before rc22,
  with the version for beta installs and a way without `docker compose` on the host.

## [0.56.0-rc22] - 2026-12-05 (Beta)

- Updater: the update clones the running container through the Docker API instead of `docker compose up`. Works
  with any Compose project name, relative paths, `docker run`, Portainer, Unraid and Synology. Labels, bind
  mounts and anonymous volumes are kept.
- Updater: on macvlan and ipvlan the container keeps its IP address and MAC address after the update, also
  without a fixed `ipv4_address`. Fixes the follower on macvlan that did not come back in a cluster update.
- Updater: the old container stays (stopped, renamed) until the new one is healthy; a rollback brings it back
  with the same address. An update interrupted by a restart finishes or rolls back by itself.
- Updater: checks before every update (Docker API, container, image, disk space) and stops with the reason
  without touching the running version.
- Updater: updates itself to the same version after a successful update. An updater from before this version
  needs one manual refresh (`docker compose pull updater && docker compose up -d updater`).
- Cluster update: the main node runs the check on every node first; a problem on one node stops the run before
  any node is updated and is shown on that node's row.
- Updater: refuses to go back to an older version (`JUSTDNS_UPDATE_ALLOW_DOWNGRADE=1` allows it); heartbeat keeps
  running during pull and health wait; files on `/data/update` written without following symlinks.
- Update check: GitHub request limit (403/429) is recognised: no error, last result kept, card shows the next
  try time, no GitHub API calls until the reset (also not on "Check again" or a channel change). Tags then come
  from the ghcr registry, only builds known green are offered. Optional `JUSTDNS_GITHUB_TOKEN` (5000/h) and
  ETag reuse.
- Docs: updates guide covers installs without the official Compose file and the new update steps; HA guide
  covers the check before the cluster update.

## [0.56.0-rc21] - 2026-12-05 (Beta)

- Support bundle: in a cluster the one bundle always holds all nodes, there is nothing to choose. System log,
  journal, updater log and updater state of every node come over the sealed cluster channel, each node sits in its own folder
  under `nodes/`, the primary first.
- Support bundle: `node.json` per node with node id, name and address (anonymized as placeholders such as `host-1`
  and `node-1`), role, version and reachability. A node that cannot be reached is listed with the reason, and the
  bundle is created anyway.
- Support bundle: the "Queries of one device" field and the "Include other nodes" checkbox are gone, and so are
  the `device` and `cluster` parameters of `GET /api/support/bundle`.
- Docs: System & diagnostics describes the bundle with all nodes.

## [0.56.0-rc20] - 2026-12-05 (Beta)

- Home Assistant: `GET /api/integration` now returns the whole cluster's last 24 hours, the same figures as the
  overview, on every node. Before, each node reported only its own queries.
- API tokens: an Administrator token may start the cluster update (`POST /api/ha/cluster-update`), so Home
  Assistant can update all nodes in order. `/api/integration` shows a running cluster update.
- Docs: new guide "Home Assistant" (token, installing via HACS or Marketplace, setup, cluster). The audit log text
  now says which token changes show the token's name.

## [0.56.0-rc19] - 2026-12-05 (Beta)

- Cluster update: when a node's updater reports a failure or rollback, the update stops at once and shows the
  reason, instead of sitting on "restarting" for 15 minutes. The node's row shows how long the main node still
  waits.
- Cluster update: a node that is updated but no longer reachable at its cluster address (macvlan without a fixed
  IP) no longer stops the run; the new address is shown as a hint.
- Cluster update: after 15 minutes without a report, the abort names the updater log and the fixed
  `ipv4_address` for macvlan.
- Docs: the HA guide describes the Cluster update tab and the reasons a run stops.

## [0.56.0-rc18] - 2026-12-05 (Beta)

- API tokens: under Account you can create tokens for scripts and integrations such as Home Assistant (confirmed
  with your password, plus a code with two-factor). A token has at most the role you pick and never more than the
  account, is shown only once and can be revoked any time. It cannot manage accounts, users, HA or backups. Admins
  see and revoke tokens under Users.
- New: `GET /api/integration` returns everything for a dashboard in one call (version, main node, pause, figures of
  the last 24 hours, problems, and for admins the update state and nodes).
- Notifications: the generic webhook format now also carries an `event` field (for example `node_down`, `update`,
  `phishing`), so automations can react without parsing the text.
- Audit log: created and revoked tokens, addresses locked out after wrong tokens, and changes made with a token
  showing its name.

## [0.56.0-rc17] - 2026-12-05 (Beta)

- Day clock: the clock shows the last 24 hours, yesterday starts after the hand. Those rays are now fainter and
  the label reads for example "yesterday 15:00 to 16:00". Before, the previous day looked like the future.
- Docs: the overview guide describes the current dashboard and the day clock.

## [0.56.0-rc16] - 2026-12-05 (Beta)

- High availability: the "Failover" check point is now called "Devices per node" and is only a note (grey dot)
  instead of a warning. Devices usually ask the first DNS address they have and switch only on a failure, so many
  devices asking only one node is normal. Tools > Failover drill shows whether the switch works.
- Docs: the HA guide now covers History & diagnosis and the tools.

## [0.56.0-rc15] - 2026-12-05 (Beta)

- Update: a new version is offered only once its image build on GitHub has fully finished green (updater,
  upgrade test, Docker Hub). While it runs or after it failed, the previous version stays the offer.

## [0.56.0-rc14] - 2026-12-05 (Beta)

- Support card: the "Areas (24 h)" counters are gone, normal events looked like problems. The timeline is
  collapsed and opens with "Show timeline", the area is picked from a list.

## [0.56.0-rc13] - 2026-12-05 (Beta)

- Timeline per feature (System & diagnostics): all events of the last 24 hours, filter per area and
  "Problems only", every row and the whole list can be copied.
- Reproduce an error: switches the log to debug for 2 to 30 minutes, with a countdown. The level goes back on
  its own, even with the browser closed. Admins only, recorded in the audit log.
- Support bundle: optionally the queries of one device of the last hour (domains stay readable, reverse lookups
  are replaced when anonymizing) and optionally the parts of the other cluster nodes. Older nodes show as
  "unavailable". Errors from the interface are included as `ui-errors.json`.
- Errors from the interface: page crashes, script errors and server errors (HTTP 500) go into the journal.
  When a page crashes, the navigation keeps working.
- Journal extended by notifications, sign-in, settings, devices, schedules, reports, query log, analysis,
  metrics and interface. A wrong metrics token is recorded.
- Audit log: changes to lists, rewrites, aliases, devices, groups and schedules are now recorded, as are failed
  certificate, backup and update actions, backup export and locked JustHome sign-ins. When the log is full,
  configuration entries go first, sign-in events are kept longer.

## [0.56.0-rc12] - 2026-12-05 (Beta)

- Support bundle (System & diagnostics): one button packs the last 1, 6, 12 or 24 hours of all features into a
  ZIP that downloads right away. Passwords, keys, tokens and the webhook address are removed, device addresses,
  MAC addresses, device names, user names and the host name are replaced by placeholders (can be switched off). Admins only, audit logged.
- Current problems (System & diagnostics): open problems of the last 24 hours per feature, for example a port
  that is taken, an upstream that does not answer, a JustHome entry that is not reachable or a failed list.
  Each line can be copied.
- Event journal per feature (DNS, TLS, upstreams, block page, JustHome, lists, rules, updater, cluster, backup,
  system): state changes and errors with time and duration, kept across restarts.
- Diagnostic log file: hourly files, 24 hours kept, at most 100 MB in total, older files are removed. More detail
  in the file (debug for JustDNS) while the console stays at the chosen level. `JUSTDNS_SYSLOG_RETENTION` now
  counts hours (default 24). Old daily files are removed automatically.
- Startup report on every start (version, network, listeners, free space) with the changes since the last start.
- Crash report on a panic and a hint after an unclean stop (for example out of memory or a host reboot).
- Updater: writes its own log to `/data/update/updater.log` (1 MB, one older copy). Takes effect after pulling the
  new updater image (`justdns-updater`) and recreating the sidecar.

## [0.56.0-rc11] - 2026-12-04 (Beta)

- Overview: the sync status counts only current cluster members. A node that left or was removed no longer shows
  as "1 of 2 nodes in sync" while its queries are still in the 24 hour window.

## [0.56.0-rc10] - 2026-12-04 (Beta)

- Cluster: a node that left the cluster or was removed can be joined again from the other side. Switching high
  availability on again or saving the cluster key on it opens its cluster API again (before, only a join started
  on that node itself helped, every other attempt ended in HTTP 404). Logged in the audit log.
- Audit log: switching high availability on and off with readable names.

## [0.56.0-rc9] - 2026-12-04 (Beta)

- Cluster join: clear hint on HTTP 404 instead of the raw error. Names the causes: high availability off or no
  cluster key on the other node, the node was removed from the cluster (then start the join on that node), or the
  address does not reach JustDNS (with macvlan use the container IP, not the host IP).
- Audit log: cluster join logged with address and result, failed joins with the reason. New entry when another
  node connects to this one. All high availability and page analysis actions now with readable names.

## [0.56.0-rc8] - 2026-12-04 (Beta)

- Page analysis (System & diagnostics): record one device for up to two minutes and see everything a page loads,
  grouped by company on a timeline with three waves, with what was blocked. Hint for blocked domains that probably
  belong to the page, allow per device or for everyone right there. Background traffic hidden. Memory only, nothing
  saved, runs on the node whose dashboard is open.
- Updater: no port 80/443 override on macvlan, ipvlan or host networks, an override added earlier on such a network
  is removed. Fixes updates that hung or failed on macvlan, for example on NAS systems.
- Updater: if the new container does not start because of the block page ports (for example port 80 taken on the
  host), the update runs again without them and they are not added again. Rollback restores the exact previous
  state.
- Updater: an own `docker-compose.override.yml` is no longer replaced.
- Update: hint when the macvlan address changed during an update, with the tip to set a fixed `ipv4_address`.
- Community: new Discord invite link in the dashboard and README.
- Takes effect after pulling the new updater image (`justdns-updater`) and recreating the sidecar.

## [0.56.0-rc7] - 2026-12-04 (Beta)

- Community: Discord invite in the footer of every dashboard page and on the login and setup screen.
- README: Discord badge and a Community section.

## [0.56.0-rc6] - 2026-12-04 (Beta)

- High availability: page split into tabs Nodes, History & diagnostics, Tools, Cluster update. Glass look like the
  rest of the UI.
- Diagnostics: verdict with checkpoints from existing data (nodes reachable, sync on time, same version, clock,
  config equal, updater, failover). Hint banner when nodes run different versions.
- Node cards: uptime and updater state per node.
- Sync history per node in 15 minute slots (7 days) plus event log (sync failed/restored, version change, clock
  skew, node added/removed, drill). Stored in `ha-history.json` in the data folder.
- Connections table: sync duration, clock skew, uptime, updater per node.
- Config compare: checksum and entry count per area (settings, lists, rules, devices, schedules, users, certs).
- Failover coverage: which devices ask which node, devices that only ask one node listed first.
- Tools: "Test connection" (address, DNS, port, JustDNS, key, clock) with the step that fails.
- Tools: "Drill failover" takes a node out of DNS for 15 to 300 seconds, then shows which devices moved to another
  node. Only when another node is healthy, only one drill in the cluster at a time, not on nodes with an older
  version. Not saved, a restart ends it. Can be stopped from both sides.
- Tools: diagnostics bundle of all nodes as one file (status, history, events, logs; no passwords or keys).
- Notifications: new alert when sync with a node fails for longer (default 15 minutes) and when it runs again.

## [0.56.0-rc5] - 2026-12-04 (Beta)

- Maintenance: image build on Node 24 (Node 20 is out of support), Debian 13.8, current GitHub Actions.
- Updater sidecar on Docker CLI 29.10. Needs Docker 19.03 or newer on the host; on an older host the updater stays
  off and the dashboard shows the manual update.
- Libraries updated (rustls, hyper, http, sha2, qrcode and others, web UI packages). DuckDB and the DNS library
  hickory stay on their versions for now.
- Web UI build tools: all known security warnings fixed.

## [0.56.0-rc4] - 2026-12-04 (Beta)

- Cluster update: before any node is touched, every node is checked. Is a node unreachable, has no updater
  (for example an Unraid or `docker run` install) or one too old for beta versions, the update does not start and
  the node shows what to do. Several such nodes are all listed at once.
- Cluster update: instead of a bare "http status 409" the actual cause from the node is shown.
- Compose: the `docker-compose.yml` in the repository root now matches `deploy/docker-compose.yml` and includes the
  updater sidecar. Who used the old root file: it had other volume names (`<folder>_justdns-data`), copy the data
  into `justdns-data` and `justdns-keys` first.
- Texts: the hint for an old updater now says to recreate the sidecar (restarting is not enough).

## [0.56.0-rc3] - 2026-12-04 (Beta)

- Updates: new full-screen view while an update runs. Ring with the five steps (backup, download, restart, check,
  reload), step counter, time per step, total time and a typical duration for the current step. At the end a short
  countdown, then the dashboard reloads onto the new version.
- Updates: "Run in background" turns the view into a small pill with progress, a click opens it again. After
  leaving the page or a reload the view picks up a running update.
- Cluster update: same view with one ring segment per node, list of all nodes with their state, primary last.
  Waits until the primary answers with the new version before reloading.
- Updates: an old updater status from an earlier update is ignored, a rollback shows a clear message.

## [0.56.0-rc2] - 2026-12-04 (Beta)

- Query log: in the detail of a blocked query, new "Allow for this device only". Adds the domain to that device's
  own rule, other devices stay blocked. An address without a device gets one.
- Devices: each device shows "x% blocked" of the last 24 hours with a thin bar.
- Lists: each active block list and active preset shows "x hits today" (last 24 hours, all nodes). Query log: new
  column `block_list`, added automatically on start, older entries stay without a list.
- Updates: the dashboard reloads itself onto the new version after an update (service worker and caches cleared
  once), no Shift+F5 needed.
- Settings: "Saved" only after the server confirmed, a failed save keeps the changes, shows an error and retries
  automatically.
- Users: password reset, 2FA reset and delete in proper dialogs instead of browser prompts.
- Day clock: on a phone a tap selects the whole hour in quarter mode, hold and swipe picks single quarters.
- Accessibility: unified segmented controls, account menu as a plain disclosure.

## [0.56.0-rc1] - 2026-12-04 (Beta)

- New: completely new dashboard **Horizont**. New fonts (bundled, no Google Fonts anymore), light and dark theme
  with a switch at the top, navigation as a bar with six areas, sub-pages as tabs, "All areas" with `Ctrl K`. On
  phones a floating tab bar at the bottom.
- Overview: **day clock** of the last 24 hours. Rays per hour or quarter hour, blocked inside, let through outside.
  Hover shows a period in the middle of the clock (queries, blocked, cache, median), click holds it, drag selects
  several. Busiest devices and most blocked domains follow the period. Keyboard and touch.
- Overview: in a cluster the clock shows all nodes by default, switchable to a single node.
- Overview: "Just now", "Last blocked" with Allow, protection, cluster and resolvers at a glance.
- High availability: new view **Load per node**. Per node answered, blocked, cache, upstream, median, devices, share
  and a 24 hour trend, period 1, 6 or 24 hours.
- Query log: every row explains its decision, the query's path as stations, detail on the right or as a sheet on
  phones, filters in one panel, `?q=` in the address pre-fills the search.
- Lists, devices, protection, settings and system pages in the new style, all functions stay.
- Settings: save bar with discard, upstream test per server.
- New endpoints: `/api/stats/clock`, `/api/stats/range`, `/api/cluster/stats` (read only, from the query log).
- Security: the Content-Security-Policy no longer allows the Google Fonts hosts.

## [0.55.0] - 2026-12-04

Everything from the betas 0.54.0-rc1 to 0.55.0-rc6 in one stable release.

- New: **JustHome** module (off by default, under Settings > Modules). Start pages for your home network, each under
  its own address like `home.justdns`. JustDNS answers the name itself and serves the page on port 80/443, no rewrite
  and no extra web server needed. In a HA cluster every node serves the portals itself.
- JustHome: portal page "Glass and depth" with clock, greeting, frosted glass groups over a landscape or own photo,
  tiles in three sizes, dock for up to 6 favourite services, search with `/`.
- JustHome: designed right on the page ("Edit" on the portal card, admins only): wiggle mode, hold and drag, tile menu,
  gallery with services found in your DNS rewrites, background, glass, light or dark. The old builder is gone; name,
  address and access are under "Settings" on the portal card.
- JustHome: reachability per tile (port check every minute) is the only live value: online or offline with answer
  time. Portals open to the home network or login only, new role **JustHome only**.
- New: **Raspberry Pi (64-bit)**. Images for `linux/amd64` and `linux/arm64`, one-click update and cluster update also
  on the Pi. Automatic backup on arm64 only over Samba, not NFS. New guide for the Pi.
- Update: no password needed anymore. The server encrypts the pre-update backup itself with the node key. A password
  is only asked for in the optional restore file download.
- Update: a new version is only offered once its image is ready in the registry.
- RAM: block lists that are switched off are dropped from memory, freed memory goes back to the system. Query log
  database memory follows the host RAM when there is no container limit.

## [0.55.0-rc6] - 2026-12-03 (Beta)

- Update: a new version is only offered once its image is ready in the registry. Before, it showed up right after
  the tag on GitHub and the update failed on download. If the registry cannot be reached, the old behaviour stays.
- JustHome: new portal page "Glass and depth". Clock and greeting, frosted glass groups over a landscape (mountains,
  lake, dunes, forest, calm or own photo), light by day, stars at night. Search with `/`, Enter, Esc.
- JustHome: tiles in three sizes (small, medium, large) and a dock for up to 6 favourite services.
- JustHome: the only live value is the reachability check, switchable per tile: online or offline with answer time.
  Tiles without check show no status sign.
- JustHome: new designer, directly on the page ("Design" on the portal card, admins only). Wiggle mode: hold and drag
  tiles, groups and dock, tap a tile for size, name, address, symbol, color, check and dock. Gallery with services found
  in your network, own address, background, glass blur and opacity, light or dark (device, time of day, fixed). Undo
  after removing, preview, cancel with question.
- JustHome: background photo is shrunk in the browser (max 600 KB per portal, 2 MB in total).

## [0.55.0-rc5] - 2026-12-03 (Beta)

- Update: no password needed anymore. The server encrypts the pre-update backup itself with the node key (also for
  node and cluster updates). A password is only asked for in the optional, collapsible restore file download.
- Restore: pre-update backups without password restore on the same node without a password.

## [0.55.0-rc4] - 2026-12-03 (Beta)

- JustHome: portal addresses now always end in `.justdns` (e.g. `home.justdns`). The part before it can be changed
  in the builder. Existing addresses like `home.lan` move over automatically with the update.
- JustHome: links on a portal open in a new tab.
- JustHome: new portal page in the style of a doorbell board. On the left the house sign with name, greeting, a
  sentence on the state (naming the service that is down) and search, on the right the services as name plates with a
  bell: green with answer time, red "off" with "Not answering since …", "?" when not checked. Keyboard search (arrow
  keys, Enter), light and dark mode from the system, new sign-in page.
- JustHome: fonts (Bricolage Grotesque, Hanken Grotesk, IBM Plex Mono) ship with JustDNS, no external requests.

## [0.55.0-rc3] - 2026-12-03 (Beta)

- JustHome: the reachability check uses the own DNS rewrites first. Inside the container it used to go through the
  public address and showed services behind a reverse proxy as not reachable.
- JustHome: the done dialog for the first portal re-checks whether port 80 is up instead of wrongly saying "once
  port 80 is active".

## [0.55.0-rc2] - 2026-12-03 (Beta)

- JustHome: no more inputs for IP or address. The own IP is detected, the portal address assigned automatically
  (`home.lan`, further ones `<name>.home.lan`), kept on rename, avoids own rewrites.
- JustHome: service addresses without `http://` get it added (e.g. `nas.lan:5000`).
- JustHome: fixed the false "portal web server is not running" warning. Portals run inside the JustDNS service on
  port 80/443, the warning only shows when that port is really not active.
- JustHome: reworked interface and texts.
- JustHome guide: automatic address, section on HA clusters (every node serves the portals itself).

## [0.55.0-rc1] - 2026-12-03 (beta)

- New, beta releases only: the **JustHome** module. Start pages for your home network, each under its own
  address (e.g. `home.lan`). JustDNS creates the DNS entry itself and serves the page from the block page's web
  server (port 80/443), even with the block page off.
- JustHome: builder with drag and drop, sections and an icon per entry (symbol, service logo, emoji, letter,
  own image), suggestions from the DNS rewrites.
- JustHome: portals open to the home network or login only, optionally limited to chosen users. New role
  **JustHome only**: may open portals but not the dashboard.
- JustHome: reachability per entry (port check every minute), green/red on the portal page.
- New guide **JustHome**.

## [0.54.0-rc3] - 2026-12-02 (beta)

- RAM: a block list that is switched off is now dropped from memory unless a group, a device or a schedule open
  right now switches it on. Before, it stayed loaded until a restart. Switching it back on reads it in once more.
- RAM: memory freed after a list rebuild is handed back to the system (`malloc_trim`) instead of staying in the
  process.

## [0.54.0-rc2] - 2026-12-02 (beta)

- Automatic backup on the Raspberry Pi (arm64): NFS is no longer offered, only Samba. A note in the card explains
  why. If NFS is still set (e.g. from a cluster), the card points it out, and saving with NFS is refused with a
  clear message.
- Pi guide and backup guide: clear note that backups over NFS are not possible on the Pi.

## [0.54.0-rc1] - 2026-12-02 (beta)

- New: **Raspberry Pi (64-bit).** Images for `linux/amd64` and `linux/arm64`; Docker pulls the matching variant by
  itself. The one-click update and "Update the whole cluster" work on the Pi too, also in mixed clusters.
  Supported: Pi 5, Pi 4, Pi 400, CM4/CM5, tight but working on Pi 3 B/B+ (1 GB). Not supported: Pi Zero 2 W
  (512 MB RAM) and 32-bit systems.
- On arm64 the automatic backup over NFS is not included; Samba/SMB works.
- New: guide **JustDNS on the Raspberry Pi**, from a blank Pi to a running filter.
- Query log database: without a container memory limit, its memory now follows the host RAM (a quarter, 128 to
  512 MB). Hosts with 2 GB of RAM or more stay at 512 MB.

## [0.53.1] - 2026-11-30

- Audit log: a settings change now names the fields that changed (for switches with their new value, never
  secrets). When a node takes over settings from the cluster, that is logged too, as "Settings taken over from
  the cluster".

## [0.53.0] - 2026-11-30

- New: **Conditional Forwarding module.** Send chosen zones or networks to DNS servers of your own: local device
  names to the router (e.g. `fritz.box`), reverse lookups for your LAN, company/VPN/Active Directory domains, or
  Tailscale. Each rule has one to four target servers tried in order (DNS, DoT or DoH), applies to all clients or
  to chosen devices and groups, and decides per rule whether filtering and DNSSEC checking apply. Templates
  (FRITZ!Box, OPNsense/pfSense, UniFi, Tailscale, Active Directory, router), a test dialog and a short guide help
  with the setup. Turn it on under Settings, Modules.
- New: **Device names from reverse lookups.** With a network rule, the log shows the name of a client that has no
  name of its own, marked PTR. Names are only looked up for private addresses and never stored permanently.
- The module is off by default; nothing changes until you switch it on. Rules sync to every node from the main
  node.

## [0.52.1] - 2026-11-29

- Fixed: **Watched-network alerts are sent once.** In a cluster every node also alerted on the queries it
  had synced from the other nodes, so the same contact was reported several times. Each node now only
  checks its own queries.
- Fixed: **Decision of another node.** Opening a log row that another node answered said "No trace stored
  (older entry)". It now names the node that decided and that its trace is stored there.
- Changed: **Corrected help texts** for expert mode, the DoT/DoH hostname, automatic backup, the time zone,
  list presets and the block page, and the per-domain block button on the Privacy page is labelled
  correctly. The image now also declares the block-page ports 80 and 443.
- Docs: the whole handbook was checked against the current release, including the main-node model for
  high availability.

## [0.52.0] - 2026-11-29

Large bug and stability release: the whole code base was reviewed area by area and every finding fixed.
Everything migrates on its own; nothing to do by hand.

- Fixed: **Saving a setting no longer switches others off.** The settings page sent only part of the
  settings and the server replaced the rest with defaults, so phishing protection, DoT/DoH, blocked services,
  geo watch and the main node designation could reset. The server now only changes the fields it receives,
  and the page always saves on top of the latest stored settings.
- Fixed: **DNS stays up under load and attack.** A single connection error no longer stops the server; TCP,
  DoT and DoH get timeouts and connection limits, DoH request bodies are size-checked before reading, and
  UDP work is capped. Slow upstreams answer SERVFAIL after 4 s instead of hanging.
- Fixed: **Internationalised domains (punycode) are blocked.** Rules for `xn--` names and rules typed with
  umlauts now match. The query log shows names in their ASCII form.
- Fixed: **Login hardening.** Parallel logins can no longer exhaust memory, the audit log cannot be flooded
  by strangers, an account cannot be locked for everyone from one place, cross-site writes are refused,
  and first-time setup is refused through a reverse proxy unless explicitly allowed.
- Fixed: **MFA.** Starting MFA setup no longer turns off an active second factor; showing the HA sync key
  asks for the password again.
- Fixed: **Schedules and groups.** A schedule on one device keeps the restrictions of the range and group it
  belongs to.
- Fixed: **Lists.** A feed that suddenly returns nothing or an error page keeps its last good copy, oversized
  feeds fail instead of being cut, hosts files with several names or comments per line are read fully,
  failed downloads are retried within minutes, and unchanged feeds no longer cause a rebuild.
- Fixed: **Memory.** List refreshes no longer hold every feed twice, removed feeds are freed, and the query
  log keeps its write buffer bounded when the disk is full.
- Fixed: **Backups.** Uploads go to a temporary name first, so a broken transfer never replaces a good
  backup; failed backups are retried sooner and a hanging share times out.
- Fixed: **Updates.** The updater checks that the new version starts healthy and rolls back to the previous
  one if not. The health check now reports a stalled background task.
- Fixed: **Background tasks** recover from errors instead of stopping silently.
- Fixed: **UI.** Downloads arrive reliably, a wrong password on the account page no longer logs you out,
  editor pages are read-only on followers, HA errors are shown, and the page reloads into the new version
  after an update.
- Changed: a damaged query log file is set aside as `*.corrupt-<time>` and a fresh one is started instead
  of the server refusing to start.

## [0.51.0] - 2026-11-29

Large reliability release on the way to 1.0: high availability and updates were checked end to end and
hardened. Everything migrates on its own on the first start; nothing to do by hand.

- Fixed: **Data outside the volume.** Devices, groups, schedules, the audit log and reports are now kept in
  `/data` for every install (`docker run`, Unraid, Portainer), not only with our compose file. Before, these
  files lived inside the container and were lost on every update. Installs without Docker move the old
  files into the data directory automatically on first start.
- Fixed: **Missing `/keys` mount.** The `docker run` examples now mount `/keys`. If the key is missing but the
  configuration is already encrypted, JustDNS stops with a clear message instead of creating a new key.
- Fixed: **Unreadable state files are kept.** A damaged `ha.json` or `reports.json` is set aside as
  `.bad-<time>` instead of being overwritten; HA then starts switched off.
- Fixed: **Joining a cluster with a fresh node** no longer overwrites the cluster with its defaults.
- Fixed: **Removing and rejoining nodes.** A removed node can rejoin from either side; a node that left is no
  longer pulled back in silently. Removing the main node clears the designation, so the other nodes are not
  left read-only. A node that joins another cluster forgets its old main node.
- Fixed: **Requests and logins on followers.** Unblock requests raised on a follower now reach the main
  node, and a recovery code used on a follower stays used everywhere.
- Fixed: **Long offline nodes.** A node that was down for more than 30 days takes the cluster's state once
  when it returns, so entries deleted meanwhile do not come back.
- Fixed: **Edits during a sync** are no longer lost, and a crash in the middle of a sync no longer turns
  the merged state into a local edit.
- Fixed: **Rolling updates.** An older node keeps data it cannot read from a newer one and passes it on
  unchanged instead of deleting it; unknown list types from a newer release no longer stop the start.
- Fixed: **Backups in a cluster without a main node** are written by one node only, so the history on the
  share is not cut short.
- New: **Clock skew is named.** If two nodes' clocks differ by more than 60 s, the HA view says so instead
  of showing an auth error.
- New: **Join hint.** The join step says that a cluster with a main node always hands its configuration to
  the joining node.
- New: **Data format marker** (`/data/.justdns-format`), so future releases can refuse a rollback that
  would damage data. Query-log writes now survive a rollback to this version or later.
- Rollback note: going back below v0.48.1 cannot read `ha.json`, and below v0.47 cannot read IP feeds. In a
  cluster, update the followers before the main node.

## [0.50.0] - 2026-11-29

- Fixed: **A removed node now really leaves the cluster.** Removing a node on the main node used to drop
  it only on the remaining nodes; the removed node kept syncing and still showed the cluster. It is now
  told directly, and if it was offline it leaves on its next sync once it sees the removal. A node without
  peers stays editable instead of waiting as a follower for a main node it no longer reaches.
- New: **Correct HA setup steps.** In the HA assistant, finished steps open again with a click on their
  title, prefilled, so a typo in the address can be fixed without starting over.
- Changed: **Cleaner first start.** The setup start screen shows two clear options with icon and short
  text, the option titles are readable again, and the JustDNS ring logo replaces the dot (login, setup,
  sidebar).
- Docs: **Docker install links.** The quick start links the official Docker install guides for Debian,
  Ubuntu and other Linux distributions.

## [0.49.5] - 2026-11-29

- Fixed: **Main node no longer vanishes.** If the main node itself lost its designation, it kept syncing
  "no main node" and the other nodes mirrored that, clearing it cluster-wide. Now the newest explicit
  choice always wins on every node, so a cluster heals itself on the next sync.
- Fixed: **"could not persist HA state" warnings.** Two saves at once shared one temp file; saves now run
  one after the other, so no HA state write is lost.
- Fixed: **HA state outside the volume.** The image now sets `JUSTDNS_DATA_DIR=/data`, so setups without
  our compose file (Unraid, `docker run`) keep `ha.json` and the node id across updates.
- Fixed: **GeoIP missing in 0.49.4.** The bundled DB-IP databases are downloaded again.

## [0.49.4] - 2026-11-29

- Fixed: **Release image builds again.** The 0.49.3 image never got published because the build cache
  could not start; 0.49.4 ships the same changes (compact Ctrl+K feature guide) with a working build.

## [0.49.3] - 2026-11-29

- Changed: **Feature guide (Ctrl+K) as a compact command list.** Wider palette, one line per hit (icon, name,
  short description), grouped by area, selected row highlighted, key hints at the bottom. Fixes the search
  field and list sticking out of the dialog and the bright scrollbar; on phones nothing overflows anymore.

## [0.49.2] - 2026-11-28

- Changed: **Update check runs on its own now.** The background check that looks for a newer release used
  to run every six hours — far too sparse to rely on. It now runs every thirty minutes, and opening the
  System & Diagnostics page always triggers a fresh check too (unless one just ran, so navigating back and
  forth within five minutes does not hammer GitHub). Result: whatever the page shows is current.

## [0.49.1] - 2026-11-28

- Added: **Everything at your fingertips: the feature guide.** A searchable catalogue of every feature on your
  box — open it with the magnifier in the top bar, the "Alles entdecken" entry in the sidebar, or Ctrl/Cmd+K
  from anywhere. Type a name or a keyword ("Tracker", "Backup", "Zertifikate"), see what JustDNS can do,
  jump straight to it — and follow the "Learn more" link into the matching guide on GitHub, in your
  language. Filtered to the features your role can act on, so a viewer never gets pointed at a page they
  cannot open.
- Added: **"New in this version" after each update.** When a release brings something new, a quiet card on
  the overview names it, deep-links into it, and remembers your dismissal per version — so it never comes
  back for a version you've already seen. First installs see no card: everything is new there, and the
  guide covers discovery.

## [0.49.0] - 2026-11-27

- New: **15 more ready-made lists in the catalogue.** Ads: OISD Small, OISD Big,
  StevenBlack Unified, Hagezi Pop-Up Ads. Tracking: Hagezi Windows/Office, Samsung, LG webOS,
  Amazon, Xiaomi and TikTok telemetry, Frogeye first-party trackers (CNAME-cloaked).
  Malware: URLhaus malware domains, Phishing Filter, Phishing Army, Hagezi Fake. Each one
  with its false-positive rating, none switched on by default.

## [0.48.4] - 2026-11-27

- Fixed: **Activating a list now tells you how it went.** Switching a feed on used to leave
  its row reading "loading…" forever — the download runs in the background, and the page never
  heard back. The row now resolves on its own: green with its domain count when the feed
  arrived, red when its source failed. The Phishing page's newly-registered-domain feeds get
  the same status line under their switch.
- Fixed: **Deep links into admin areas explain themselves.** A non-admin following a bookmark
  or a shared URL into an admin-only page used to land silently on the overview, reading like
  a broken link. They now get a short "no access" page naming their own role, with the way
  back — and on a read-only cluster node, a hint to where the cluster is managed.
- Fixed: **Dialogs keep the keyboard inside them.** The confirmation dialogs for destructive
  actions (deleting, updating, rolling out a cluster update) now trap Tab exactly like the
  large modal dialogs always did, and return focus to the trigger when they close — no more
  tabbing into the page behind an overlay.
- Changed: **The translation catalogues are guarded by the CI.** A new check keeps both
  languages in step — same keys, matching placeholders, no call naming an unknown key — and a
  first clean-up removed 37 dead entries the UI had accumulated.

## [0.48.3] - 2026-11-27

- Fixed: **Activating several lists at once no longer kills the box.** Switching a
  ready-made list on used to re-read every enabled feed from disk and copy its full
  domain set — once for the blocker, again for the per-device policies, deep-copied
  for every group and device — while the old sets were still in memory and the new
  feeds downloaded in parallel. On a small box that stack could reach for gigabytes,
  and the container died at its memory limit: JustDNS was gone until you restarted
  it. A feed is now parsed once and shared: the blocker, the policy engine and every
  device policy reference the same set instead of holding copies of it. Feeds are
  read line by line, so a list's full text is never in memory alongside its set.
  Downloads run one after another instead of side by side, and policy rebuilds are
  serialised. Toggling three lists in a row is now a few reference swaps, not three
  full re-materialisations.

## [0.48.2] - 2026-11-27

- Changed: **Updates can now be started from your phone.** The one-click update used to
  begin with a browser download of the restore file — on a phone, inside the web app,
  that download goes nowhere and made the whole flow feel broken. The download is now a
  clearly voluntary step in the dialog, and **Start update** runs without it. Nothing is
  lost on safety: the server writes its own encrypted backup to disk before every
  update, whether or not you also grab a copy. The rolling cluster update gets the same
  treatment — its dialogs now offer the optional download as a button, and the update
  never waits behind it.

## [0.48.1] - 2026-11-26

- Fixed: **Hardening from a second full security review.** Several defensive fixes. The
  shared sync key of a high-availability cluster is now stored **encrypted at rest** like
  the other secrets, so a copied or stolen data volume no longer hands over the one key
  that unlocks the cluster. Password checks run off the async runtime, and repeated failed
  sign-ins are rate-limited **per source address in addition to per username** — neither a
  flood of parallel logins nor a rotation of made-up usernames can stall or spam the box.
  First-run setup — creating the very first admin — is only reachable from the local
  network. Changing a password, clearing someone's MFA or deleting an account now signs
  out that account's other sessions, so a reset in response to a compromised login takes
  effect immediately. The block page's request queue keeps a bounded number of entries,
  the CSV report export neutralises names a spreadsheet would read as formulas, scheduled
  SMB backups no longer carry the share password on the command line where a process
  listing could see it, and every stored file is flushed to disk before its atomic
  replace, so a crash leaves the old or the new state, never a half-written one. Two
  dependency advisories (`cookie`, `url`) are resolved with the upstream updates.
- Added: **A `Secure` switch for the session cookie.** If HTTPS is in front of your
  dashboard (your own certificate or a reverse proxy), set `JUSTDNS_COOKIE_SECURE=1` and
  the login cookie is sent only over the encrypted connection. Off by default, because
  over plain HTTP — the usual way to reach a LAN dashboard — the browser would silently
  drop a Secure cookie.
- Added: **The block page speaks English when the visitor's browser does.** Its fixed
  texts — the request button, the reason box, the confirmations — follow the browser
  language, German by default. Your own heading and message always appear as written.

## [0.48.0] - 2026-11-25

- New: **See why a query was acted on (decision trace).** Every entry in the query log now records the
  path the resolver took through its decision stages. Open an entry and the detail panel shows the
  ordered stages (block list, phishing, source, CNAME uncloak, response-IP, DNSSEC, answer): the stage
  that made the decision is called out, the gates that merely passed fold away behind a toggle, and a
  banner shows when the troubleshooting pause was in effect. A coloured reason tag on the row marks the
  cause at a glance (block list, threat IP, phishing or a warning). The decisive stage links straight
  to the page that governs it, so a false positive is one click from the fix. The full trace is kept
  only in the durable log on disk and read on demand, so it adds nothing to the resolver's memory on
  the query path.

## [0.47.2] - 2026-11-24

- Changed: **Alerts fire the moment a threat is caught.** The notification webhook for a phishing or
  newly-registered-domain block used to wait for a periodic check and could take up to a minute to go
  out. A block now wakes the notifier immediately, so the webhook arrives within seconds. The periodic
  check stays as a fallback for the conditions that are not tied to a single block.
- Fixed: **Hardening from a full security review.** Several defensive fixes: list feeds and
  notification webhooks can no longer be pointed at internal metadata or link-local addresses and no
  longer follow redirects (SSRF guard); a response-IP block now also catches an AAAA answer whose
  sibling A record is on the block list; a read-only follower no longer accepts account changes, which
  the authoritative sync from the primary would silently revert; and a one-time TOTP code can no longer
  be replayed within its time step.

## [0.47.1] - 2026-11-22

- Fixed: **Pausing protection now covers the whole cluster.** When you temporarily turn protection off
  (the troubleshooting pause), it used to pause only the one node you were on, so a device that uses
  more than one cluster node as its DNS would, after a short while, reach a node that never paused and
  see blocking come back before the timer ran out. The pause deadline is now mirrored to every node, so
  protection stays off everywhere until it expires. It is still runtime-only, and a full restart clears
  it. Arming a pause now also flushes the DNS cache, so a name that was being answered from a stale or
  cached empty entry resolves fresh at once instead of staying stuck until that entry expires.
- Fixed: **Large services no longer stall when a response-IP list is active.** YouTube and other big
  sites rotate across many CDN addresses, and a response-IP list that happened to flag one of them
  would refuse that answer and stall the service. A built-in allowlist now always exempts the
  published IPv4 ranges of the large eyeball networks (Google/YouTube, Cloudflare, Fastly) from
  response-IP blocking. It is always on, needs no setup and is not shown in the list UI, and it only
  has an effect while a response-IP list is active. A direct-IP threat is not in that space and stays
  blocked, and a malicious name fronted by such a CDN is still caught by the ordinary name block.
- Changed: **DNS chaff reaches higher and varies more.** The intensity slider now goes up to 600 decoy
  lookups per minute (was 120), and the decoy pool grew to about 150 varied hostnames so the cover
  traffic blends in better.

## [0.47.0] - 2026-11-22

- Added: **Block answers that resolve to a known-bad IP.** A new kind of list holds IPv4 addresses and
  CIDR ranges instead of domain names and is checked against the addresses a resolver returns: when an
  answer resolves to an address on the list, the whole answer is refused with the usual block response,
  so a name whose address is malicious is stopped even when the name itself is on no list. The
  ready-made "JustDNS Threat-IPs" list (C2, dropper and malware addresses from our honeypot network) is
  one click away in the catalogue, and you can add your own IP lists by URL like any other feed. IPv4
  only for now.

## [0.46.3] - 2026-11-21

- Changed: **DACH blocklist moved to its new repository.** The JustDNS DACH supplement is now fetched
  from `justdns-blocklist` (previously `justdns-dach-blocklist`). The list contents are unchanged, and
  saved subscriptions keep working because they store the preset key rather than the URL.

## [0.46.2] - 2026-11-21

- Fixed: **Settings no longer switch themselves off across a cluster.** Protections such as the newly
  registered domain (NRD) block, the lookalike and homoglyph URL check and the privacy module could
  turn off on their own, and the chosen primary (main node) could clear itself. In a cluster the
  configuration is edited only on the primary, but the sync still merged config both ways by last
  write, so a node that had not yet caught up could overwrite a setting cluster-wide just by saving
  something else. The primary is now authoritative: every other node mirrors the primary's
  configuration and never pushes its own over it. With no primary designated a cluster still syncs both
  ways as before, so designating a primary is what makes a setting stick.

## [0.46.1] - 2026-11-21

- Fixed: **The designated primary (main node) no longer clears itself.** In a cluster the chosen
  primary is the only node that may edit configuration; every other node is a read-only follower. A
  sync race could wipe that designation: a node that had not yet learned the primary would, on any
  unrelated settings save, stamp its own empty designation with a newer time and win the merge, so the
  whole cluster fell back to no primary and every node turned writable again. The designation is now
  ranked by when it was explicitly set, not by the last settings write, so an empty one can no longer
  overwrite a chosen primary. Clearing the primary on purpose still applies across the cluster.

## [0.46.0] - 2026-11-21

- Added: **iOS profile for encrypted DNS.** Settings, Encryption now offers a download for a
  configuration profile (`.mobileconfig`) that points iOS and iPadOS at this node's DNS-over-TLS
  endpoint. iOS has no "Private DNS" switch like Android; install the profile via Settings, General,
  VPN & Device Management. With a publicly trusted certificate no CA install is needed.
- Fixed: **The DoT/DoH toggles and switching the certificate now take effect instantly.** Previously
  every save in this area kicked off the full policy rebuild (millions of domains re-materialized from
  the feeds) even though only a TLS listener goes up or down. The rebuild now runs only when a field
  the DNS engine actually reads changes.

## [0.45.0] - 2026-11-20

- New: **Privacy module.** An opt-in module that stays dormant until you switch it on, so a node that
  leaves it off needs no extra resources. It is off by default; enable it under Settings, Modules. It
  adds two things to the Privacy page. The **surveillance graph** shows who on your network talks to
  which tracker company, and how often, as a **heatmap** (device × company) and a **ranking**, and
  lets you cut a single device off from a company with one tap; the view stays legible even with many
  devices and companies. **DNS chaff** sends a steady trickle of plausible decoy lookups to the
  upstreams so your real query stream is harder to profile from the outside; a single slider sets the
  rate. The decoys never appear in the DNS query log, which keeps showing only what your devices
  really asked for; they have their own separate log under the module.
- The module's background profile now streams the history into the aggregation row by row instead of
  loading the whole scan into memory at once, so the module no longer OOMs a small node.

## [0.44.1] - 2026-11-20

- Fixed: **A beta update no longer stalls silently when a node runs an outdated updater sidecar.** The
  updater sidecar is a separate image from the app and is not refreshed by a one-click update, so a
  node could keep an older sidecar that does not understand pre-release (-rc) versions and rejects
  them as "invalid version" without reporting back. On a cluster that left the rolling update waiting
  on a follower that would never return. The sidecar now advertises what it supports in its heartbeat;
  the app refuses a beta update up front with a clear message to refresh the sidecar, and the beta
  channel shows a warning when the sidecar is too old. A follower raises the same error, so the
  primary's cluster update aborts in seconds instead of after the node timeout.

## [0.44.0] - 2026-11-20

- New: **Release channels (stable and beta).** Each node can follow the stable channel (vetted
  releases, the default) or the beta channel, which also pulls pre-release builds for testing. The
  channel is per node and is never synced across the cluster, so a single node can trial a build
  before it reaches everyone. Set it under System, Update.

## [0.43.2] - 2026-11-20

- Fixed: **Saving the auto-backup connection no longer OOM-kills the node.** Every settings save
  rebuilt the full blocking and phishing sets from the enabled feeds (millions of domains), even when
  the change had nothing to do with DNS, such as saving the backup target or recording a backup run.
  On a memory-capped node that rebuild could spike over the limit and restart the resolver. A save
  that touches only the backup target, the alert webhook or the metrics token now skips the rebuild
  entirely.

## [0.43.1] - 2026-11-19

- Fixed: **A scheduled backup no longer OOM-kills the node.** On a memory-capped node the backup
  built, sealed and uploaded the whole configuration while holding several full copies in memory at
  once, which could push a tight node over its limit and restart it. The backup now frees each copy
  as soon as it is done and streams the sealed file from disk to the share (SMB and NFS), so it stays
  within a small, steady footprint.
- Fixed: **An interrupted backup can no longer loop the node.** If a run was cut short before it
  finished, the next start treated the backup as still due and tried again at once. The run time is
  now recorded before the upload, so an interrupted backup waits for the next interval instead of
  retrying in a loop.
- New: **"Save connection" button.** Creating a backup connection now has an explicit save button,
  instead of only saving each field as you leave it.

## [0.43.0] - 2026-11-19

- New: **Scheduled backup to a network share.** A new card under "Sicherung" stores your setup as an
  encrypted file on a Samba or NFS share on a schedule, with no mount needed. Status and metrics sit
  up top (last backup, interval, retention), with "Back up now" and "Test connection" below; target
  and access tuck behind an expander. The backup uses the same format as the manual download and is
  encrypted with your backup password; older copies are pruned to the configured count. In a cluster
  the schedule runs on the primary node only. Both SMB (Samba) and NFS are supported; for NFS the
  "Share" is the export path and access is granted by the node's IP.
- Fixed: **A primary node stays set once chosen.** An unrelated settings change on another node could
  clear the cluster's primary assignment, so the high-availability page would offer "make primary"
  again. The assignment is now synced as its own entry and survives other nodes' settings changes.
- Fixed: **A daily report no longer crashes the node.** On memory-capped containers a large report
  could OOM-kill the node, because DuckDB sized itself to the whole host's memory rather than the
  container limit. DuckDB now gets a fitting memory limit and a place to spill, so large reports run
  through.

## [0.42.2] - 2026-11-18

- Fixed: **The log and devices pages open faster.** On instances with large block lists, opening
  "Protokoll" or the devices page could take several seconds, because building the device filter
  rebuilt every block list in memory first. It now reads only the list names it needs for the filter,
  so the pages load quickly again. Nothing on the pages changes.

## [0.42.1] - 2026-11-18

- Fixed: **The overview banner reflects a paused state.** While all blocking is paused for
  troubleshooting, the status line at the top now reads "Protection paused" in a danger colour
  instead of staying on the green "Protection active", so it no longer contradicts the pause card
  below it. The banner follows a pause started on another tab or node too.

## [0.42.0] - 2026-11-18

- New: **Pause all blocking for troubleshooting.** A new card on the overview lets an administrator
  switch every block off at once (block lists, phishing and NRD detection, CNAME uncloaking) for one
  minute, five minutes or a custom number of hours. While it runs, the card shows a ring countdown
  and a resume button, so a name a list would refuse resolves normally while you track down a false
  positive. The pause expires on its own and a restart clears it, so protection can never stay off
  by accident.
- Changed: **The high availability page shows the cluster as node cards.** The paired view now lays
  the nodes out as a responsive card grid with the cluster actions in a header toolbar and the main
  node marked with an accent, instead of a single tall list. Everything the view could do before is
  kept.

## [0.41.0] - 2026-11-18

- Changed: **The cluster update on the System page shows each node's progress.** While a rolling
  update runs, "System & Diagnose" now draws an overall progress bar with a percentage and a tile
  per node with its own ring, so you can see at a glance which node is updating, restarting or
  already back on the new version. A failed node no longer counts towards the overall percentage.
- New: **A reminder not to change settings during the rollout.** Starting a cluster update now opens
  a warning first, and a standing notice stays on the card while the update runs, since the nodes
  restart one after another and settings changed in between can be lost.

## [0.40.1] - 2026-11-18

- Fixed: **The NRD list switches on the phishing page respond instantly.** Turning an NRD list on or
  off now flips the switch at once and pulls the large list in the background, instead of leaving the
  control stuck until the download settled. The server also rebuilds the list off the request thread,
  so the page stays responsive.
- Changed: **The NRD list descriptions name their window and size.** Each of the four lists now
  states which 7-day window it covers and its approximate size, and the 7-day list is marked as the
  recommended starting choice.

## [0.40.0] - 2026-11-18

- Changed: **The phishing filter in the query log opens a themed menu.** Its choice list (any hit,
  warned only, blocked only) is now drawn to match the rest of the dark interface, with a coloured
  dot for each mode and a check on the active choice, in place of the browser's plain system
  dropdown. It still opens by click or arrow key and reads the same to a screen reader.
- Changed: **Dependencies brought up to their current releases.** Every Rust and web dependency
  moved to its latest version, including several major upgrades: argon2, totp-rs, rcgen, ureq,
  axum-extra, base64 and x509-parser on the Rust side; React, TypeScript, Vite and
  @vitejs/plugin-react on the web side. Nothing changes in how the app behaves; it builds and the
  full test suite passes on the new versions.

## [0.39.0] - 2026-11-17

- Changed: **The query log is redesigned as a focus stream.** Instead of the filter rail on the
  left, the search sits on top, with a quiet bar of source toggles and the phishing filter beneath
  it; the rarer filters (type, response code, resolver, device, country/network, time range) fold
  behind "More filters". Each row leads with the domain, a coloured source dot at the start and tags
  only where there is something to show. Everything the view could do before is kept.
- New: **Filter by phishing.** A new filter shows only entries where phishing detection fired,
  optionally warned-only or blocked-only, across the whole stored history. That is how you track
  down a lookalike domain on purpose, even once it has scrolled out of the live stream.
- Changed: **The group headings in Settings are clearer.** "General" and "DNS" now stand brighter,
  bolder and with a hairline rule above their rows, so the rail falls into its sections at a glance.

## [0.38.1] - 2026-11-17

- Fixed: **Switching settings category no longer shifts the page sideways.** The window now always
  reserves room for the vertical scrollbar, so a taller or shorter category view no longer makes the
  bar appear and disappear and jolt the whole layout left and right.

## [0.38.0] - 2026-11-17

- Changed: **The sidebar is grouped for easier scanning.** The menu is now split into four
  labelled sections (Overview, Protection, Rules, System), each a quiet heading above its pages,
  with every entry shown at once. The two long sections no longer fold in and out, so a page is
  always one click away and the whole list stays readable.
- Changed: **The Block/Allow submenu is tidier.** Its two sub-pages ("Your own lists by URL" and
  "Ready-made lists") now carry their own small icons and line up under a guide line, so the
  submenu reads as a clear branch of the list.
- Changed: **Settings are rebuilt for clarity.** The category rail is now grouped under General
  and DNS, with a search field that finds a category by name or by what it holds (typing "ipv6"
  reaches Network). Each setting is one line (its name and its control); the explanation moves
  behind the ⓘ next to the name. Expert mode is now a quiet switch at the foot of the rail instead
  of a wide band at the top.

## [0.37.3] - 2026-11-17

- Changed: **The phishing marker in the query log is clearer.** A hit now shows a small
  "Phishing" pill in the status column beside the source (amber when warned, red when blocked)
  instead of a wide "Warned" bar, so the row stays tidy. The kind of match and the imitated brand
  are in the row's expanded detail and its tooltip.
- Changed: **Clearer phishing alerts.** The webhook now reads "Phishing-Warnung" or "Phishing
  blockiert", names the device that asked, and says whether the answer was only marked or blocked.
- Fixed: **Phishing alerts no longer repeat for one open page.** Alerts are de-duplicated per device
  and registrable domain, so a page that re-resolves many sub-hosts of the same site raises one
  alert per hour instead of one per sub-host.
- Fixed: **Searching the query log now reads the full retention window.** A text search previously
  scanned only the live in-memory feed, so an entry could seem to vanish within minutes; it now
  reads the durable history (kept for the configured retention, e.g. 7 days), exactly like the
  sidebar filters.

## [0.37.2] - 2026-11-17

- Fixed: **A client dropping a TCP connection is no longer logged as an error.** When a client
  simply closed a DNS-over-TCP connection (reset by peer) while JustDNS was waiting for the next
  message, this produced a scary `WARN` about a connection ended on error. It is now treated as the
  clean close it is, so routine client disconnects stay quiet in the log.

## [0.37.1] - 2026-11-17

- Fixed: **Newly-registered-domain (NRD) lists now start working right after you switch them on.**
  Until now a freshly enabled NRD feed was only registered and did not download until the next
  background refresh up to twelve hours later, so for a while suspicious fresh domains were neither
  marked in the log nor reported. Enabling a feed (or preset) now fetches it immediately in the
  background, and the download timeout was raised so the larger windows have time to finish.

## [0.37.0] - 2026-11-17

- Added: **Phishing protection against lookalike and fresh domains.** Block lists only catch a name
  that is already on them, which barely helps against targeted phishing through freshly registered
  lookalike domains. JustDNS now also checks queries by **computation**: for confusable characters
  and Punycode against a list of protected brands (Tech & Mail, Banks AT and DE, plus your own) and,
  through a list subscription, for **newly registered domains** (NRD). Per category you choose
  between **warn only** (the answer is unchanged, the hit is just marked in the log and optionally
  reported over a webhook) and **block**. Detection runs fully locally; the NRD feeds (source
  HaGeZi, GPLv3) are clickable as individual time windows, from the smallest 7-day window up to 28
  days. A new *Phishing protection* menu entry sits under DNSSEC, and hits show up as a badge in the
  query log. Off by default, and changes take effect immediately with no restart. (An optional
  online check of the registration date over RDAP is prepared but not yet exposed in the dashboard.)

## [0.36.0] - 2026-11-15

- Added: **Uncloak CNAME-cloaked trackers.** Some trackers hide as a CNAME on a seemingly
  first-party subdomain (for example `metrics.shop.com` pointing at a tracker), so the queried
  name is on no block list and slips through. JustDNS now checks the CNAME targets in an answer
  against your block lists and blocks the query when a target is a known tracker, even if the
  queried name itself is allowed. On by default; a new switch under Filtering turns it off. It
  only inspects the records an answer already carries, so it adds no extra lookup.

## [0.35.0] - 2026-11-15

- Added: **Test a block list against your own history before you turn it on.** Each catalogue
  preset and every URL block feed now has a *Test* button that measures the list against your
  recorded query log over the last day or week, without activating anything. It shows how many
  queries the list would newly block, broken down by device and by domain, and flags any names
  you explicitly allow that it would catch, so you can see the effect and the collateral before
  committing to a list.

## [0.34.6] - 2026-11-15

- Changed: **The list catalogue now leads with the recommended picks, gold-outlined.**
  Recommended lists sort to the top of the catalogue (the JustDNS list first) and wear a gold
  border, so the sensible starting choices stand out at a glance. The JustDNS supplement is
  renamed from *JustDNS DACH-Ergänzung* to *JustDNS DACH*.

## [0.34.5] - 2026-11-15

- Fixed: **Typing in a dialog no longer loses focus after each keystroke.** Dialogs such as
  *Create user* and the certificate dialog reset focus on every character, so you could type only
  one letter before the cursor jumped out of the field. The dialog's focus handling now runs once
  when it opens instead of on every render, so a field stays focused while you type.

## [0.34.2] - 2026-11-15

- Security: **The cluster peer API now rate-limits wrong sync keys.** The peer
  snapshot — which carries every password hash and TOTP secret — was gated only by the shared
  sync key, with no limit on guessing it. Failed peer-auth attempts are now throttled (a valid
  key is always checked first, so real nodes are never blocked), so the key can no longer be
  brute-forced against the endpoint at line rate.

## [0.34.1] - 2026-11-15

- Fixed: **The rolling cluster update now reliably downloads the restore file.** The
  automatic backup download was cleaned up in the same instant it was triggered, which could
  cancel it before the browser had begun saving — so a whole-cluster update often left the admin
  without the restore file it promised. Cleanup is now deferred, and a genuinely failed download
  is shown plainly instead of silently swallowed — the update still runs, since each node writes
  its own on-disk safety backup, so a rollback stays protected.

## [0.34.0] - 2026-11-15

- Added: **A JustDNS DACH blocklist in the catalogue, with the "Recommended" badge.** The
  Block/Allow catalogue now offers a JustDNS-maintained supplement for German-language
  reach-measurement trackers (INFOnline/IVW, VG Wort METIS, ÖWA) that international lists cover
  less well — a small, hand-verified delta meant to run alongside *Hagezi Normal*, not replace
  it. Each domain is a pure measurement beacon with no page function, so false positives are
  near zero and it carries the green **Recommended** badge in the ads & trackers category. Its entries
  are fetched from the public
  [justdns-dach-blocklist](https://github.com/bonderaustriaAT/justdns-dach-blocklist) repository.

## [0.33.0] - 2026-11-15

- Added: **A "Recommended" badge in the list catalogue.** The Block/Allow catalogue now marks
  the sensible default picks with a green **Recommended** badge, so a new user can switch on a
  good starting list without weighing every entry against its false-positive risk. For now
  *Hagezi Normal* (ads and trackers) and *Hagezi Threat Intelligence* (security) carry it.

## [0.32.1] - 2026-11-14

- Changed: **The Privacy dashboard reaches the world map faster.** The "most-contacted
  companies" and "devices" lists now show the top five by default, each with a "show more"
  link to expand the rest, so the world map below them is in view without a long scroll.

## [0.32.0] - 2026-11-14

- Added: **A world map of where your devices phone home, and watched networks.** The Privacy
  dashboard's "where your devices phone home" section now opens with an offline world map,
  shading each country by how many answers resolved into it; click a country to filter the
  network list to it. You can mark a country or network (ASN) as **watched** — globally from
  the map, or per device and group in their policy — and JustDNS then flags every matching
  answer in the query log with an amber badge, and can post a webhook alert when a watched
  network is contacted (off by default). Watching is a read-path marker only: it highlights
  and alerts, and never blocks or touches the DNS hot path. The map is a bundled, offline SVG
  (Simple World Map by Al MacDonald and Fritz Lekschas, CC BY-SA 3.0) — no map library and no
  network calls.

## [0.31.0] - 2026-11-14

- Changed: **A smoother, safer cluster update.** Updating the whole cluster is now easier to
  reach and harder to get wrong. On the main node, the update button under **System &
  diagnostics** reads **Update cluster** and starts the rolling update right there (a follower
  points you at the main node instead); a quick check runs first, so you are not asked for a
  backup password when there is nothing new to install. The backup password is entered twice
  to catch a typo in a password that cannot be recovered, and a glitch where that field lost
  focus after a single keystroke is fixed.

## [0.30.0] - 2026-11-14

- Added: **See the country and network behind every answer (GeoIP).** JustDNS now maps each
  address a name resolves to onto its **country** and **network (ASN)**, so you can tell at a
  glance that a device just resolved a name into a network in another country. The query log
  shows a flag and the network operator next to the resolved addresses, the live feed can be
  narrowed to one country or ASN, and the Privacy page gains a **Where your devices phone
  home** section that groups the whole network's destinations by country and network. It is
  **offline only** — a local database file, never an online lookup — and ships ready to use
  with the DB-IP Lite databases; point it at your own MaxMind GeoLite2 files to swap it, or
  leave it off entirely. Nothing about the DNS service or the log changes; the lookup happens
  as the dashboard is read. See [the guide](docs/guides/geoip.md).

## [0.29.1] - 2026-11-14

- Changed: **The read-only notice on a follower node is now impossible to miss.** On a node
  managed by a main node, the banner that points you at the main node runs as a full-width
  yellow strip across the very top of every page — above the sidebar and content, with a lock
  icon and a link to the main node — instead of a quiet line inside the page.

## [0.29.0] - 2026-11-14

- Added: **Manage the whole cluster from one node.** You can now pick a **main node**
  (primary) and do all your managing there — every other node becomes a read-only
  follower that applies what the main node syncs. A follower's dashboard still opens (so
  you can log in and look around to debug), shows a banner pointing at the main node, and
  refuses changes. From the main node's High-availability page you can also set each
  node's own settings that never sync — its display name, DoT/DoH hostname, certificate
  choice and block-page address — and trigger a one-click update on any node, without ever
  logging into it. You can also **update the whole cluster in order** from the main node:
  each follower is updated one at a time and only moved past once it is back and serving the
  new version, then the main node updates itself last — and if a node does not come back in
  time the run stops with the main node left untouched. If the main node is ever gone, any
  node can take over as main from its own High-availability page. Off by default: with no
  main node chosen, every node stays writable exactly as before. See
  [the guide](docs/guides/high-availability.md).

## [0.28.0] - 2026-11-14

- Added: **Browser-hardening security headers.** Every dashboard response now carries a
  strict Content-Security-Policy plus anti-clickjacking (`X-Frame-Options`,
  `frame-ancestors`), no-sniff, a `no-referrer` policy and a locked-down permissions
  policy. The browser will only run scripts and load resources that came from JustDNS
  itself, and refuses to render the dashboard inside another site's frame. On by default,
  nothing to configure. (No HSTS yet — that waits for serving the dashboard over HTTPS by
  default.) See [the guide](docs/guides/browser-hardening.md).

## [0.27.0] - 2026-11-14

- Added: **Block a company for a single device from the privacy dashboard.** Open a device
  (tap it in the by-device list) and each company row now carries a **For this device**
  button (for Editors and Admins). It blocks that company — every domain the catalogue
  knows for it — for that one device only, by adding it to the device's own policy, so the
  rest of the network is unaffected. Like the network-wide block it is idempotent and the
  result says how many entries were new. The company view's **Block** button still blocks
  network-wide; now you can choose the scope.

## [0.26.1] - 2026-11-14

- Fixed: **Company and device names are fully readable on the privacy dashboard.** Long
  names were cut off even when there was room for them. The company list and the company
  view now give the name column the space it needs, and long device names wrap to a second
  line instead of being clipped.

## [0.26.0] - 2026-11-14

- Added: **Block a company straight from the privacy dashboard.** Clicking a company now
  shows a **Block** button (for Editors and Admins). *Block company* adds every domain the
  catalogue knows for that company to your block list — not only the ones seen so far — so
  it is blocked everywhere from the next query on; each domain row also has its own block
  button for a single name. Blocking is idempotent (a re-block adds nothing, and the result
  says how many entries were new), and the entries land in your own block list tagged with
  the company name, so you can review or undo them on the Block & allow lists page. This
  turns the dashboard's "who does this device talk to" into one-click action.

## [0.25.1] - 2026-11-14

- Changed: **Privacy dashboard polish.** Clicking a company now opens its own view
  showing **which devices** reached it and **which exact domains** under it were looked
  up (for example `graph.facebook.com`, `connect.facebook.net`), each with its blocked
  share. The "Got through" figure is now red to read as the number to watch, the
  per-device cards are easier to read against the card behind them, and the one-line
  headline sentence was removed.

## [0.25.0] - 2026-11-12

- Added: **Privacy dashboard.** A new **Privacy** page (in the sidebar, next to the
  overview and the query log) attributes your devices' DNS lookups to the **companies**
  behind the names — so instead of a list of domains you see, in plain language, that a
  phone reached Google 240× today or that a TV keeps talking to an analytics firm. It
  shows network-wide totals (tracker contacts, how many were blocked, how many got
  through), the most-contacted companies with a per-category colour and a blocked-share
  bar, and a per-device breakdown you can tap into to see exactly which companies one
  device talks to. Pick a 24-hour, 7-day or 30-day window. The company catalogue is
  curated and compiled into JustDNS — it covers the large advertising, analytics, social
  and fingerprinting networks, fetches no feed and phones nothing home. Readable by any
  signed-in user; node-local, like the other stats views.

## [0.24.1] - 2026-11-11

- Added: **Prometheus metrics token in the dashboard.** The `GET /metrics` scrape
  endpoint no longer needs an environment variable to turn on. Under _Settings →
  Network_ there is now a **Metrics token (Prometheus)** field: generate a token with
  one click, copy it into your Prometheus scrape config, and the endpoint switches on;
  clear the field to turn it off. The token is stored with the rest of your settings,
  encrypted at rest, and blanked for non-admin readers. The old `JUSTDNS_METRICS_TOKEN`
  environment variable still works and applies as a fallback whenever no token is set in
  the dashboard, so existing installs are unaffected.
- Changed: **Tidier backup password field.** The encryption-password inputs on the
  backup download now sit in a labelled, width-constrained group with a small lock icon
  and shorter helper text, instead of stretching across the whole row.

## [0.24.0] - 2026-11-10

- Added: **Encryption at rest.** The files that hold JustDNS's secrets — the account
  list (password hashes, TOTP secrets, recovery codes) and the secret parts of your
  settings (notification webhook or bot token) — are now **encrypted on disk**, so a
  copied data volume, a backup archive or a VM snapshot is useless without the key. It is
  fully automatic: there is nothing to switch on, and an existing install upgrades itself
  on first start (it reads the old plaintext files and rewrites them sealed). The key is a
  random value generated on first boot and kept in its **own volume** (`/keys`), separate
  from the data so a stolen data volume cannot also decrypt it; the official `docker
  compose` install adds this volume automatically. Each file is sealed with
  ChaCha20-Poly1305 under a per-file key derived (HKDF-SHA256) from the master key, and
  loading is fail-closed — a missing or wrong key stops the node with a clear error rather
  than silently starting with no accounts. This protects data at rest, not a fully
  compromised running host (the deliberate price of needing no passphrase at boot). New
  guide: _Encryption at rest_ (DE + EN). **Back up the key volume separately — losing it
  makes the sealed files unreadable.**
- Added: **Password-encrypted backups.** A configuration backup is no longer a plaintext
  file. You now set an **encryption password** (typed twice) when you download one, and
  the file is sealed with it — Argon2id to stretch the password, ChaCha20-Poly1305 to
  encrypt — so a backup that still holds settings like resolver addresses or a notification
  webhook URL is never readable in the clear. The same password protects the safety backup
  the one-click **update** writes before it runs, so the on-disk pre-update copy is sealed
  too. Restore asks for the password and reports a wrong one plainly; older unencrypted
  backups still restore (leave the password empty). **Keep the password — there is no
  recovery, and without it a backup cannot be restored.**

## [0.23.0] - 2026-11-08

- Added: **Notifications & alerts.** JustDNS can now reach out to you over a **webhook**
  when something in the cluster needs attention, instead of waiting for you to spot it in
  the dashboard. Pick a format — generic/ntfy, Slack, Discord or Telegram — and switch on
  any of four events: a **node going down** (and coming back), a new **version available**,
  a **certificate nearing expiry**, and a **device blocked an unusual amount** within a
  window (a classic malware-beacon sign; off by default, with a tunable threshold and
  window). Each node sends its own alerts, prefixed with its instance name; the
  cluster-identical "update available" alert is sent by just one node so you don't get it
  twice. Configured as a new **Settings → Notifications** section, with a **Send test**
  button that posts a one-off message so you can confirm the channel. The webhook URL and
  Telegram token are stored like the rest of the configuration and masked in the UI. New
  guide: _Notifications & alerts_ (DE + EN).

## [0.22.2] - 2026-11-08

- Fixed: **The "Query log" switch now actually works.** The toggle under Settings was
  shown and stored but never read — queries were always recorded. It is now a real switch
  on the recording: turn it off and this node writes no new rows, so the live log, the
  query explorer and the dashboard statistics stop gaining entries (what is already stored
  stays until retention drops it); turn it back on and recording resumes on the next query,
  no restart.
- Changed: **The query log says whose queries it shows.** A short note under the title
  makes it clear that the **live** view is only this node's own traffic, while **filtering**
  reads the full history — which in a cluster spans every node, each row badged with the
  node that answered it. This clears up "why isn't my device's blocked query here?" when
  the device uses a different node for DNS. The guide gained a matching section.

## [0.22.1] - 2026-11-08

- Fixed: **A cluster no longer switches the block page off by itself.** The block page's
  on/off flag (and its text, mode and address) used to ride inside the single settings
  record the nodes sync, so changing *any* unrelated setting on one node could carry an
  older "block page off" state onto the other — the listeners would come up at boot and
  then go dark a few seconds later, after the first sync. The block page now syncs as its
  own record with its own timestamp, so it only changes across the cluster when you
  actually change the block page. Each node still keeps its own server IP.

## [0.22.0] - 2026-11-08

- Added: **"Ask to unblock this page" on the block page.** When someone lands on a
  blocked site, the block page now offers a button to request access — with an optional
  reason — instead of just stopping them. Each request lands in a new **System → Access
  requests** queue (admin only, with a count badge) showing which device asked, when,
  the site, and *what* blocked it (the matching list or category). Release the site for
  the one device, its whole group, or everyone (a permanent global allow, confirmed
  first), or dismiss the request. An allow wins over a block, so a released site resolves
  normally again on the next query. In a cluster the queue is shared, so you release once
  on any node. New guide: _Access requests_ (DE + EN).
- Fixed: **A blocked domain with no usable block-page IP no longer answers `0.0.0.0`.**
  That answer made browsers show `ERR_ADDRESS_INVALID`; when the block page is on but its
  server IP is blank or invalid, the A query now returns NODATA (no address) instead,
  matching the AAAA behaviour.
- Changed: **The block page's server IPs fill themselves in.** When you turn the block
  page on without a server IPv4/IPv6, JustDNS now derives them from this node's own
  cluster address, so a blocked name points at the right node without hand-entering an
  IP (a wrong value — such as a pasted URL — was the usual cause of `ERR_ADDRESS_INVALID`).

## [0.21.7] - 2026-11-08

- Fixed: **Blocked HTTPS domains reach the block page again behind a reverse proxy.**
  In reverse-proxy mode the node had stopped listening on port 443, so opening a blocked
  site over `https://` ended in a bare "connection refused" instead of the redirect —
  because blocked domains point straight at the node and bypass the proxy. The node now
  always serves both port 80 and port 443 while the block page is on; the reverse-proxy
  switch only controls whether the `X-Forwarded-Host` header is trusted. The unavoidable
  certificate warning on a blocked `https://` domain is unchanged (it appears in every
  mode); the proxy still gives the landing page itself a clean certificate.

## [0.21.6] - 2026-11-09

- Changed: **Reverse proxy is now the recommended block-page mode**, and its guide is
  clearer. The settings mode list shows _Behind your own reverse proxy_ first and marked
  recommended. The guide uses a dedicated subdomain (`block.justfuture.at`), spells out that
  the path doesn't matter (so the proxy just forwards the whole host — no `/blockpage`
  routing needed), warns against reusing the admin-UI host, and adds a "reuse an existing
  host" path using an NGINX Proxy Manager custom location.
- Added: **A test locks in that the block-page settings sync across a cluster.** The
  block-page address, mode, enable flag, title and message are shared across HA nodes; only
  the per-node server IP stays local (each node points blocked names at itself). This was
  already the behaviour; the test guards it from here on.

## [0.21.5] - 2026-11-09

- Changed: **The log verbosity switch reacts instantly, and the log shows it's working.**
  Picking Normal / Debug / Trace now highlights the chosen level at once instead of waiting
  for the next status poll, and while the engine applies it the diagnostic log shows a small
  spinner and a thin progress bar so you can see something is happening. If the change fails,
  the switch returns to the active level with the error.
- Changed: **Clearer reverse-proxy block-page help.** The reverse-proxy mode is only a TLS
  front: the JustDNS node still serves the page, and the proxy forwards to that same node and
  provides the certificate. The settings help and the block-page guide now say this plainly —
  blocked names keep pointing at the node (Server IPv4), and the proxy sits only in front of
  the landing hostname.

## [0.21.4] - 2026-11-09

- Added: **A new block-page mode — _Behind your own reverse proxy_.** If you already run
  NGINX Proxy Manager, Traefik, or another reverse proxy, it can terminate HTTPS and
  forward to JustDNS over HTTP; JustDNS no longer manages a certificate of its own. Turn
  it on, enter the public block-page address and this box's IP, and the settings page shows
  exactly what to configure on the proxy (including the one `X-Forwarded-Host` header NGINX
  Proxy Manager needs). The block-page guide has a step-by-step NPM walkthrough.
- Fixed: **The hosted block page could redirect in a loop over HTTP/2.** An HTTP/2 request
  carries no `Host` header — the hostname is in the `:authority` field — so the server read
  an empty host, never matched the landing host, and redirected endlessly. It now reads the
  authority (and, behind a trusted reverse proxy, `X-Forwarded-Host`), so the landing page
  is served instead of looping.

## [0.21.3] - 2026-11-09

- Fixed: **A blocked page could show "this site can't be reached" instead of the block
  page.** When the block page had no IPv6 address set, a blocked name answered its AAAA
  (IPv6) query with the all-zeros address `::`. Dual-stack browsers prefer IPv6 and
  rejected that outright (`ERR_ADDRESS_INVALID`) rather than falling back to the IPv4
  block page — so the page stayed invisible even with a correct IPv4. A blocked AAAA with
  no configured block-page IPv6 is now left empty (NODATA), so the browser uses the IPv4
  block page. Tip: the block page's **Server IPv4** must be the address of the JustDNS box
  itself (where ports 80/443 are published), not another host.

## [0.21.2] - 2026-11-09

- Fixed: **Uploaded certificates were lost on every update.** The certificate store
  defaulted to a path outside the `/data` volume, so anything beyond the built-in
  self-signed certificate vanished when the container was recreated. The store now lives
  at `/data/certs` and persists across updates and restarts. After updating, re-add any
  certificates once — they stay from then on.

## [0.21.1] - 2026-11-09

- Fixed: **The v0.21.0 image failed to build** — a stray quote in the German UI strings
  broke the type-check. This release builds and publishes cleanly.
- Changed: **Block-page ports are now published automatically on update.** The updater
  sidecar makes sure ports 80/443 are mapped — via a small, clearly-marked Compose
  override — so the block page is reachable after an update with nothing to change on the
  host. An install still running the pre-0.21.1 updater needs that sidecar refreshed once;
  see the block-page guide.

## [0.21.0] - 2026-11-09

- Changed: **The block page is much simpler to set up — and it actually loads.** The
  settings now start from one **mode** switch: *Host on your own domain (recommended)* or
  *Show on this box directly*. In hosted mode JustDNS redirects a blocked domain to your
  own hostname — e.g. `https://justdns.justfuture.at/blockpage` — with the blocked domain
  appended as `?d=`, and serves the page there with a certificate valid for your name, so
  it loads over HTTPS **with no warning** and can show which domain was blocked. Inline
  hints spell out the one-time rewrite and certificate steps.
- Fixed: **"Connection refused" when the block page was on.** The official Docker Compose
  now publishes ports **80** and **443**, so a blocked domain actually reaches the page
  instead of a refused connection. On your own host, add the two port lines once and
  recreate the service, or run the resolver with `network_mode: host`.

## [0.20.0] - 2026-11-09

- New: **Certificates now sync across a high-availability cluster.** The whole
  certificate store — including private keys — travels between your nodes over the
  authenticated sync, so a certificate you add, upload or renew on one node is present
  on all of them and a store id names the same certificate everywhere. The block page's
  certificate selection is shared too; the DoT/DoH selections and the block-page server
  IP stay node-local (each node serves its own hostname and points blocked names at
  itself). Keys never leave the cluster.

## [0.19.1] - 2026-11-09

- New: **The block page can redirect instead of serving its own page.** Set a
  **Redirect URL** under **Settings → Block page** and JustDNS answers blocked requests
  with an HTTP 302 to it — so you can host the explanation at a real hostname with a
  valid certificate (via a DNS rewrite onto JustDNS, or behind a reverse proxy) and not
  manage a certificate here at all.
- Changed: **A new look for the block page.** The served page is cleaner — a calm dark
  layout with a pulsing status dot, the blocked host as a mono chip, and a "protected by
  JustDNS" line.
- Fixed: **Long sidebar entries are no longer cut off.** Names like "System & diagnostics"
  and "High availability" now wrap instead of being truncated with an ellipsis.

## [0.19.0] - 2026-11-08

- New: **A custom block page.** Instead of a blocked name failing silently, JustDNS can
  now serve a page that explains *this site is blocked* — over HTTP and, with a stored
  certificate, over HTTPS. Turn it on under **Settings → Block page**, set the server IP
  blocked names should point at, choose a certificate and write your own heading and
  text. (Over HTTPS a certificate warning for the blocked domain is unavoidable without
  breaking the connection open — JustDNS never does that; over plain HTTP the page shows
  with no warning. The block page uses the host's ports 80 and 443, which your Compose
  must publish.)
- New: **A central certificate store.** Certificates now live in one place under
  **System → Certificates**: give each a name, **generate** a self-signed one or
  **upload** your own, then select it for DoT, DoH *and* the block page from a dropdown —
  no repeat upload. A **Renew** button replaces a certificate in place after checking the
  replacement is currently valid, so every feature that uses it keeps working. Your
  existing certificate is carried over automatically as **Standard**.
- Changed: **DoT and DoH now pick a certificate from the store** instead of a
  self-signed/uploaded switch of their own. Both start out on **Standard**, so nothing
  changes until you choose otherwise.
- Changed: **The sidebar is tidier.** Navigation is grouped into collapsible **Rules**
  and **System** sections, so the list stays short; the group holding your current page
  unfolds on its own.

## [0.18.0] - 2026-11-08

- New: **The System page shows what the DNS engine is actually doing.** Operational
  events that used to be invisible now reach the diagnostic log: an upstream resolver
  going unhealthy and recovering (once per change, not per query), each feed refresh
  with its entry count and download time, a **warning** when a feed suddenly loses most
  of its entries (a likely-broken source), a DNSSEC validation failure, and when
  settings or a schedule window change takes effect.
- New: **A verbosity switch on the System page.** Raise the live log level to *Debug*
  or *Trace* to watch a problem happen — no restart — then drop back to *Normal*. It is
  deliberately temporary: a restart returns to the normal level, so a forgotten debug
  session cannot keep filling the disk.
- New: **Filter the diagnostic log by category** (DNS & upstreams, Lists, Web & HA, …),
  so you can watch one subsystem without the rest scrolling past.

## [0.17.0] - 2026-11-08

- New: **Removing a cluster node is clean and sticks.** Removing a peer (the × on its
  card) or leaving the cluster now asks first, then tells the other nodes, so the
  removed node is dropped across the whole mesh instead of lingering as an unreachable
  "ghost" that every node keeps trying to reach. Under the hood a removal is a roster
  tombstone that travels with the sync, so another node's copy can no longer resurrect
  it; a node you remove by mistake can always rejoin by connecting again.
- Fixed: **The app updates to the new version instead of showing a stale one.** The web
  app — above all when installed to a phone's home screen — could keep showing a
  months-old version because the app shell and its service worker were cached
  indefinitely. They are now always revalidated, while the content-hashed assets stay
  cached, so a new release is picked up on the next visit. After updating to this version
  once, reload the app on the phone (or remove and re-add it) to clear the old cache;
  later updates then appear on their own.

## [0.16.1] - 2026-11-07

- Fixed: **No more "could not persist HA state" warning on installs without a data
  directory set.** High availability was the only store that defaulted its file to
  `/data` instead of the working directory, so an install that does not set
  `JUSTDNS_DATA_DIR` (a local or non-Docker run) logged a "No such file or directory"
  warning on every save. It now defaults to the working directory like the other stores;
  the Docker image sets `JUSTDNS_DATA_DIR=/data` explicitly, so a standard deployment is
  unaffected.

## [0.16.0] - 2026-11-07

- New: **Scheduled reports.** A new *Reports* page (admin only) turns the query log into
  readable daily or weekly summaries — total queries, block rate, average response time,
  the split by source, DNSSEC verdicts, and the top domains, blocked domains and devices.
  Both cadences are off by default and configurable (hour, plus weekday for the weekly
  one), in the timezone from Settings. Numbers are cluster-wide, like the query-log
  explorer. Reports are stored on the data volume, viewed in-app, generated on demand with
  *Generate now*, and downloaded as a printable HTML document or CSV — nothing is sent
  anywhere.
- New: **The query log shows which server answered, by hostname.** In a high-availability
  cluster, each row's node badge now reads as the serving node's hostname (the host part
  of its address) instead of a cryptic node-id prefix; your own node's rows are dimmed and
  marked as this node. On a single-node instance the badge stays hidden.
- Changed: **The Users page makes the two-factor requirement clearer.** A *Require
  two-factor for all accounts* banner now sits at the top of the page for the global
  requirement, and each account's own requirement moved into a dedicated *Required*
  column; while the global requirement is on, the per-account switch shows *Enforced*.

## [0.15.1] - 2026-11-07

- New: **The query-log explorer can filter by device or group.** A new *Device / group*
  filter in the explorer narrows the log to a single named device or a whole group. A
  device defined as an address range (CIDR) matches every observed address inside it,
  following the same "most specific device wins" resolution as the log's device column.
- Fixed: **The history view now shows the date next to the time.** When a filter is set
  and the explorer reads the full stored history, entries span several days, so the Time
  column now carries the date as well; the live tail stays time-only.

## [0.15.0] - 2026-11-07

- New: **High availability now syncs the query log and statistics across the cluster
  (Stage C).** Each node pulls the other nodes' query-log entries, so the *Query log*
  explorer on any node shows the whole cluster's traffic over the retention window, and
  the lifetime statistics no longer reset to zero after you fail over to another node.
  Each log row carries a small node badge showing which node it came from. Only the
  explorer and the running totals union — the live dashboard (recent queries, today's
  activity, per-device and per-resolver views) stays node-local.
- New: **A guided "Add another node" panel for the third and fourth node.** The cluster
  list now walks you through adding a node — turn HA on, set the same shared key, enter
  one seed address — with a live node count and a note when the cluster is full at four.
- New: **You can reveal the shared sync key to copy it to a new node.** An admin can now
  show and copy the key from the HA page (a key pinned by an environment variable is
  never shown and stays managed outside the app). The reveal is recorded in the audit log.
- Changed: **The query-log retention setting is now enforced.** *Settings → Query log →
  retention* (seven days by default) previously had no effect — the log grew without
  bound. It now actually prunes older entries on every node, and the same window bounds
  what high availability syncs. If you kept more than the configured number of days of
  history, raise the retention before updating to keep it.
- Fixed: **A peer's version is now shown correctly after it updates.** The cluster list
  froze each peer's version at the moment it was paired, so a node that updated without
  re-pairing kept showing its old version. The version now refreshes every sync cycle.

## [0.14.0] - 2026-11-07

- New: **High availability now spans up to four nodes, as a self-assembling mesh.**
  Instead of pairing two nodes, you set each node's own address and join a new node to
  any one existing node; it then discovers the rest from a gossiped roster and meshes
  with every node automatically. Every node syncs directly with every other, so one
  node going down never interrupts the sync among the rest, and a returning node catches
  up on its own. The HA page becomes a cluster node list — each node with its health,
  address, version and last sync — with per-node remove and a "leave cluster" action.
- Fixed: **A high-availability sync can no longer switch off two-factor authentication.**
  When nodes first began syncing users, an account's whole record was resolved by
  newest-wins — so a node whose copy carried a later timestamp but had no MFA could strip
  MFA from every node. Confirmed MFA is now reconciled on its own: if either node has it
  for an account, both keep it and converge on "MFA on". Re-enroll MFA once on the node
  that should have it and it propagates and stays. Removing MFA is now deliberate per
  node — clear it on each node (see the HA guide).

## [0.13.1] - 2026-11-07

- Fixed: **A node's name no longer leaks across a high-availability pair.** The
  instance display name and the DoT/DoH certificate hostname were part of the synced
  settings, so a change on one node overwrote the other and both ended up with the same
  name. Both are now node-local and never cross the sync. Rename each node once after
  updating; from then on the names stay put.

## [0.13.0] - 2026-11-07

- New: **High availability now syncs users and logins too (Stage B).** In an HA pair
  every account — its role, password and second factor (TOTP secret and recovery
  codes) — travels to both nodes, so the same logins and the same enforced MFA apply
  everywhere. On a name clash the winner you pick at the first join decides; after that
  the newer change wins. Login sessions stay node-local on purpose (you sign in on each
  node separately).
- Security: **The sync key is now as sensitive as the password database.** The snapshot
  a node pulls now carries password hashes and TOTP secrets, so the wizard requires a
  key of at least 16 characters, and the guide recommends pairing only over TLS and
  resetting every password if the key may have been exposed.

## [0.12.1] - 2026-11-07

- Fixed: **High-availability pairing could not be established.** The node-to-node
  handshake (`/api/ha/hello`) was gated behind an already-existing pairing, so the
  very first connect — when neither node has a partner yet — always failed with a
  404. The handshake now answers as soon as high availability is enabled and the
  shared key is set (the key is the real guard), so two fresh nodes can pair.
- Changed: **The pairing step now shows this node's own address to copy.** On
  *Connect the partner* you see this instance's address with a copy button, so you
  only swap two URLs across — copy each node's address into the other's partner field.

## [0.12.0] - 2026-11-07

- Added: **High availability — keep two servers in sync (Stage A).** Run a second
  JustDNS that stays in sync with the first, so either one can answer and you can
  take one down to update or reboot without the network noticing. The two nodes are
  equal — both writable, changes flow both ways and are merged (newer change wins) —
  so there is no fixed primary. A new admin page, *High availability*, walks you
  through it: turn it on, set a shared key, and connect the partner by its address.
  The first time two separately-set-up nodes connect, you make one choice — keep this
  node or the partner for any genuine conflict — and everything unique to either side
  is always kept. This stage syncs your settings, lists, rewrites, devices, groups and
  schedules; users and statistics follow in later stages. It is **off by default** and
  does nothing until you enable and pair it. JustDNS syncs and shows the partner's
  health but does not switch traffic over for you — point your clients at both nodes
  (two resolver IPs, or an external virtual IP). See the new
  [High availability guide](docs/guides/high-availability.md).

## [0.11.0] - 2026-11-07

- Added: **Filter and search the whole query history.** The *Protokoll* page gains a
  filter rail: narrow the log by source (blocked, cache, upstream, local, rewrite),
  record type, response code, resolver and a from/to time range, and page back through
  the **entire stored history** with "Load older" — not just the last hundred entries
  held in memory. The live tail works exactly as before when no filter is set; the
  moment you set one, live updates pause and the view reads straight from the durable
  store on disk. The search box still matches the queried name and the client address
  (and, in the live view, the device name).

## [0.10.3] - 2026-11-07

- Changed: **Old images are cleaned up automatically after an update.** Each update now
  keeps exactly two images on the host — the version you just installed and the one
  before it — and removes anything older on its own. A one-step rollback stays
  available while disk use no longer creeps up, so the manual "delete the old image?"
  prompt after an update is gone. Nothing to decide, nothing to click.

## [0.10.2] - 2026-11-07

- Added: **Public container images on GitHub Container Registry (ghcr.io).** A GitHub
  Actions workflow now builds and publishes the JustDNS image (and the updater
  sidecar) to `ghcr.io` on every release, and the official Compose install pulls from
  there by default — so it works out of the box anywhere, with no registry login,
  matching the public GitHub tags the in-app update already checks. Self-hosters can
  still point `JUSTDNS_IMAGE` at their own registry.

## [0.10.1] - 2026-11-07

- Changed: **The update dialog shows the instance's real data path.** The backup-path
  hint now names the actual data directory the instance uses, instead of a fixed
  `/data`, so the "must be persistent" note is accurate on installs that mount their
  data elsewhere.

## [0.10.0] - 2026-11-07

- Added: **In-app updates.** JustDNS now checks GitHub for new releases on its own
  and shows one on the **System & diagnostics** page — with the changelog and an
  **Update now** button — plus a quiet banner for admins. One click takes a
  configuration backup (to a pre-filled, persistent path on the data volume, and a
  restore file you can download), pulls the new version and restarts the container;
  afterwards it asks whether to delete the old image. No SSH or `docker` commands.
  The update source is public GitHub tags, so it works out of the box with no token.
  One-click updates are driven by a small, isolated **updater sidecar** in the new
  official `deploy/docker-compose.yml`; the DNS process never gets the Docker socket.
  An install without the sidecar shows a ready-to-paste command instead. Update
  checks are on by default and can be turned off; the whole feature is admin-only and
  audited. See the [update guide](docs/guides/updates.md).

## [0.9.1] - 2026-11-06

- Changed: **Blocked services now show real brand logos.** Each service card
  carries the actual brand mark (Facebook, TikTok, YouTube, WhatsApp, …) instead
  of a coloured initial, so the catalogue reads at a glance. The logos are bundled
  into the app — no external icon service is contacted at runtime. A service name
  now always sits on one line, with its switch on its own row. (Disney+ keeps a
  lettered tile, as its mark is not available in the icon set used.)

## [0.9.0] - 2026-11-06

- Added: **Blocked services.** A new **Blocked services** page (under Rules) offers a
  curated catalogue of well-known products — social networks, video and music
  services, messengers, game stores — each a single switch that blocks the whole
  service by bundling the domains it relies on, instead of hunting those domains down
  by hand. The switch on that page sets the **global default** for the whole network;
  in the device, group and [schedule](docs/guides/schedules.md) editors each service
  gets the same three-state **inherit / on / off** control as a block list, so you can
  block TikTok everywhere but allow it on your own phone, or block a service for one
  group only during set hours. An **allow always wins** over a blocked service, and the
  [query log](docs/guides/query-log.md) names the service as the reason for a block.
  Services are **off by default**. See the
  [Blocked services guide](docs/guides/blocked-services.md).

## [0.8.0] - 2026-11-06

- Added: **Prometheus metrics endpoint.** JustDNS can now expose its operational
  figures — query counts, cache hits, block decisions, DNSSEC verdicts, cache and
  list sizes, listener state, active devices and query latency — at `GET /metrics`
  in the Prometheus text format, so you can scrape them into an existing monitoring
  and alerting stack. The endpoint is served on the same web port as the dashboard,
  so no extra port needs opening. It is **off by default** and switches on only when
  you set a bearer token (`JUSTDNS_METRICS_TOKEN`): without one it answers 404, and
  with one a scraper must present the token or it gets 401. A scrape reads only the
  in-memory figures the dashboard already keeps, so it never touches the query
  database. See the [Prometheus metrics guide](docs/guides/metrics.md).

## [0.7.1] - 2026-11-06

- Fixed: **The System page's version tile now shows the running release.** It was
  reporting the internal build version (`0.1.0`) instead of the actual release
  (for example `v0.7.0`), because the container image did not pass the version
  through to the server process. The dashboard footer was already correct; the
  diagnostics tile now matches it.

## [0.7.0] - 2026-11-06

- Added: **System & diagnostics page.** A new **System** page (admin only, under
  System) gives a technician the "is everything running, and if not, where is it
  stuck?" view without reaching for `docker logs`. At the top, **runtime status**
  tiles: the running version and uptime, which DNS listeners are up (UDP, TCP, DoT,
  DoH), the last block/allow-list refresh (flagged red if it failed), the response-
  cache size, the loaded list sizes and the number of active devices. Below that, a
  live **diagnostic log** of the server's own operational events — listener and
  certificate trouble, feed errors, and the like — that you can filter by severity
  (all / warnings+ / errors only), search, and **download as a .txt**. Any error in
  view raises a red banner and is highlighted in the stream.
- Added: **Diagnostic logs now persist.** The server's operational log was only ever
  written to standard output, so it vanished on every restart. It is now also kept
  in memory (for the new page) and written to a **rotating file on disk** (under
  `/data/logs` in the container), keeping the **last 7 days** by default. The
  retention is configurable (`JUSTDNS_SYSLOG_RETENTION`), and the file can be turned
  off entirely (`JUSTDNS_SYSLOG=off`) while the in-dashboard log stays. This is the
  **system/diagnostic** log (how the server itself is doing); the per-query log of
  what your devices looked up is unchanged.
- Added: **Health endpoint.** An unauthenticated `GET /api/health` reports that
  JustDNS is serving (status and uptime only — no version or internals at the open
  endpoint), and the container now carries a Docker **HEALTHCHECK** that uses it, so
  an orchestrator or uptime monitor can tell a healthy instance from a stuck one.
  See the [System & diagnostics guide](docs/guides/system-logs.md).

## [0.6.1] - 2026-11-06

- Fixed: **DNSSEC no longer rejects legitimate domains.** With validation switched
  on, some perfectly good sites — unsigned domains and large content networks among
  them — were wrongly judged **Bogus** and refused with SERVFAIL, so they stopped
  loading. JustDNS now trusts the validating upstream resolver's verdict (asking for
  it with the DNSSEC "DO" signal and confirming a real failure with a "CD" retry)
  instead of re-checking the signature chain itself over a forwarder, which could not
  be done reliably. An unsigned domain is now correctly reported **Insecure** and
  resolves normally, while a genuinely tampered or badly signed answer is still
  refused. See the [DNSSEC guide](docs/guides/dnssec.md).

## [0.6.0] - 2026-11-06

- Added: **DNSSEC validation.** JustDNS can now check the cryptographic signatures
  on DNS answers itself and **refuse a tampered or badly signed reply** with a
  SERVFAIL instead of handing back a forged address. A new **DNSSEC** page (under
  Monitoring) shows the verdict for recent lookups — **Secure**, **Insecure**,
  **Bogus** or **Indeterminate** — with four counter cards you can click to filter
  the list, a red alert banner whenever a tampered answer has been refused, and
  bogus rows highlighted so they stand out. Validation is off by default and is
  switched on in the server configuration (`JUSTDNS_DNSSEC`). See the
  [DNSSEC guide](docs/guides/dnssec.md).

## [0.5.2] - 2026-11-06

- Changed: **a clearer two-factor column on the Users page.** The "active" status
  and the "required" control used to sit on top of each other and read as one lump.
  Now the status is a quiet badge and "required" is a proper on/off switch with room
  to breathe — in the users table and in the add-user dialog alike.

## [0.5.1] - 2026-11-06

- Changed: **more breathing room on wide screens.** The admin pages used too narrow
  a column, so the Overview, Users and Audit log felt cramped with wasted space
  beside them. The content area is now wider, and the Users and Audit-log tables use
  the full width so their columns no longer squeeze together — while the Account
  forms stay at a comfortable reading width.

## [0.5.0] - 2026-11-06

- Changed: **clearer navigation and a tidier admin.** The top menu is now a
  grouped **sidebar** — Monitoring, Rules and System — so user management and the
  audit log have their own visible place instead of hiding behind your name. On a
  phone the sidebar slides in from a menu button, while the most-used pages stay one
  tap away on the bottom bar. New accounts are created through a dialog from a
  single **+ Add user** button, so the Users page stays a clean account list, and
  the Account page's change-password form is laid out in one tidy column.

## [0.4.0] - 2026-11-06

- New: **users, roles & two-factor sign-in.** JustDNS is no longer a single
  admin. You can now add more accounts and give each one a **role**:
  *Administrator* (full control), *Editor* (change filtering content — lists,
  rewrites, devices, groups, schedules) or *Viewer* (read-only). An account from
  before this change stays a full administrator. Sign-ins can be protected with
  **two-factor authentication**: scan a QR code into an authenticator app, keep
  the ten one-time recovery codes, and enter a 6-digit code after your password
  from then on. An administrator can **require** two-factor for everyone (in
  Settings) or for individual people (on the new **Users** page), and reset a
  password or a lost second factor. A new **Audit log** records the recent
  sign-ins and account and settings changes — never any secret, just who did what
  and when. Repeated wrong passwords or codes are rate-limited, and the last
  administrator can never be locked out. See the
  [guide](docs/guides/users-roles-mfa.md). Accounts and two-factor are kept out of
  configuration backups by design.

## [0.3.0] - 2026-11-06

- New: **schedules.** A new **Schedules** page lets you filter by the clock. A
  schedule is a recurring weekly window — pick the weekdays and a start/end time —
  that, while it is open, either **pauses** its target completely ("internet off")
  or switches on extra lists and blocks or allows a few domains. Point it at
  everyone, at a device group, or at a single device. Windows may run past midnight
  (22:00–07:00 covers the night), and they are read in a **time zone you choose**
  under Settings, so "bedtime" stays local across daylight-saving changes. A pause
  still lets your always-allow list through, so a school portal or an emergency
  number stays reachable. Disable a schedule for the holidays with one toggle,
  without deleting it. See the [guide](docs/guides/schedules.md). Schedules are
  included in your backup.

## [0.2.5] - 2026-11-06

- Improved: **a tidier overview.** The overview is now laid out as clear cards —
  a headline card for the all-time totals, the live rate with its 24-hour chart,
  a row of last-24-hours figures, the busiest devices and the resolver response
  times side by side, and the recent lookups below. Every figure from before is
  still there; the all-time and last-24-hours numbers are now labelled, so they
  no longer look alike.

## [0.2.4] - 2026-11-06

- Maintenance: **security update to the upstream DNS library.** JustDNS uses the
  hickory-dns library to talk to the resolvers it forwards to, including over DoT
  and DoH. It has been updated to close three reported security issues: one where
  a failed DNSSEC validation could be hidden instead of reported, one where
  unrelated records in a reply could be followed, and one where a crafted reply
  could pin the CPU while a response was being assembled. Nothing changes in how
  you use JustDNS.

## [0.2.3] - 2026-11-06

- New: **resolver response times.** The **Overview** now shows how each upstream
  resolver you forward to is performing — listed by name, busiest first, with the
  **median** answer time (hover for the 95th percentile) and how many answers it
  gave over the last 24 hours. Only forwarded lookups count, so you can tell at a
  glance which resolver is actually answering and whether one is consistently
  slower than the others. The figures survive a restart like the rest of the
  statistics.

## [0.2.2] - 2026-11-06

- New: **top domains per device.** On the **Devices** page, every row now has a
  **Top domains** button that opens the most-looked-up domains of the last 24
  hours for that one device, busiest first and with counts — so you can see at a
  glance what a single device talks to most. The figures survive a restart like
  the rest of the statistics.

## [0.2.1] - 2026-11-05

- Changed: **the encryption settings are now in one place.** "Encrypted client
  DNS" and upstream encryption have moved into a single **Encryption** category
  (under Expert mode), split into the two directions: your devices reaching
  JustDNS (DoT/DoH) and JustDNS reaching the upstream resolvers.

- Improved: **the encrypted client DNS page now guides you.** Set the hostname
  first — DoT and DoH can't be switched on without one (the field is highlighted
  instead). The certificate download/upload and the copy-ready endpoint
  addresses appear only once an endpoint is actually running, so the page stays
  focused.

- Fixed: **easier-to-read settings text.** Descriptions no longer look cramped.

- Maintenance: security updates to the base image (Debian) and a web dependency
  (react-router).

## [0.2.0] - 2026-11-05

- New: **encrypted client DNS.** JustDNS can now be reached by your own devices
  over an encrypted connection, not just in the clear on port 53. Turn on
  **DNS-over-TLS (DoT)** on port 853 — what Android calls "Private DNS" — and/or
  **DNS-over-HTTPS (DoH)** at `/dns-query`, under **Settings → Encrypted client
  DNS**. Your per-device and per-group rules apply to encrypted clients exactly as
  before.

- New: **certificate handling, your choice.** By default JustDNS mints its own
  certificate; download the small CA from the settings page and install it once on
  each device. Or upload your own certificate and key (e.g. from an internal CA or
  ACME). The page shows the certificate's SHA-256 fingerprint and copy-ready
  endpoint addresses for setting up a phone or a browser. The certificate lives on
  the data volume, so it survives updates and restarts; a step-by-step guide
  (including installing the CA on Windows, macOS, iOS, Android and Linux) is in the
  handbook.

## [0.1.32] - 2026-11-05

- Changed: **the overview's response time now shows the median only.** The large
  figure under "Last 24 hours" is the typical lookup time (the median), which on a
  cache-heavy setup is reassuringly low — the average, which a single slow upstream
  could inflate, and the extra percentiles are no longer shown, so the number is
  unambiguous at a glance.

## [0.1.31] - 2026-11-05

- Fixed: **editing a group no longer opens a blank page.** Opening the editor of a
  freshly created group (one with no rules yet) could leave the page empty. It now
  opens correctly every time.

- Changed: **the Groups section now sits at the top of the Devices page**, and the
  list of devices is **collapsed by default** behind a labelled toggle with a count.
  Groups are reachable without first scrolling past every device, and you expand the
  device list only when you need it.

- Improved: **the per-device and per-group list controls explain themselves.** The
  three-way switch next to each block list now carries a short explanation of
  **Inherit / On / Off** (in particular that "Off" keeps a list off for this scope
  even when it is on above). When only the two built-in objects are available, a hint
  points you to where more lists come from — enable a block list under the curated
  lists, or add your own by URL, and it appears here to assign per device or group.

## [0.1.30] - 2026-11-05

- New: **per-device and per-group filtering.** Until now JustDNS filtered every
  client the same. On the "Devices" page you can now give a single device, or a
  whole **group** of devices, its own rules on top of the global default: switch
  individual block lists **on** or **off**, and **always allow** or **always
  block** individual domains — an allow still wins over any block. Rules stack:
  a device inherits its group's rules, and the group inherits the global default,
  so you only set what differs. Each editor shows "Active here", the block lists
  that actually apply once everything is folded together. Create groups in the new
  "Groups" section and assign a device to one from its editor. Everything is
  included in backups.

- Changed: **the "protection strength" level is gone.** The old Off / Minimal /
  Standard / Extreme switch (and the matching step in the setup wizard) has been
  replaced by the global block lists and the ads/malware switches you already see
  under Settings — that is now the default policy, which devices and groups refine.
  Your existing lists and switches are untouched; only the extra level control is
  removed.

## [0.1.29] - 2026-11-05

- Improved: **the response time on the overview is harder to skew now.** A single
  slow upstream lookup could pull the plain average up and out of proportion,
  especially on a quiet day. The overview now also shows the **median and 95th
  percentile** beneath it: the median is the typical query — close to zero when
  most answers come from the cache — while the p95 still shows the slow tail. So a
  cache-heavy setup reads as fast as it really is, and one outlier no longer
  dominates the figure.

- New: **recognise and name your devices.** On the new "Devices" page you can give
  the clients on your network names — a single address (e.g. `192.168.20.10` =
  "Living room TV") or a whole range in CIDR form (e.g. `192.168.30.0/24` = "Guest
  Wi-Fi"). The log and the overview then speak in names instead of IP addresses,
  and the log search finds devices by their name too. The list shows every named
  device plus every recently seen, still-unnamed client, with "last seen", a query
  count and a dot for "active now". Each device can have a name, an optional note
  and a device kind. How long a device still counts as "active" after its last
  query is set in Settings (default 5 minutes). The names are included in backups.

## [0.1.27] - 2026-11-02

- New: **reusable address objects for rewrites.** Give an address a name — say
  `reverse-proxy` for `192.168.20.9` — under the new "Address objects" section on
  the Rewrites page, then point as many rewrites at that object as you like
  instead of typing the address each time. Change the object's address once and
  every rewrite that points at it follows at once. An object can hold several
  addresses (IPv4 and IPv6), and an object that is still in use cannot be deleted
  by mistake — the message tells you which rewrites still reference it. Objects
  are included in backups.

## [0.1.26] - 2026-11-02

- New: **live statistics on the overview.** The overview now shows a live query
  rate — switchable between per second and per minute — alongside last-24-hour
  figures (queries handled, how many were blocked, and the average response time)
  and the five busiest clients with their share of queries.

## [0.1.25] - 2026-11-02

- New: **the dashboard shows which version is running.** A small line at the foot
  of every page now says, for example, "JustDNS v0.1.25" — so you can tell at a
  glance which build a box is on.
- Fixed: **the top bar is no longer hidden on a phone.** When JustDNS was added to
  the home screen, the status bar could sit on top of the header and hide the
  language switch and sign-out. The header now clears the status bar and notch.

## [0.1.24] - 2026-11-02

- New: **install JustDNS as an app, and a redesigned phone experience.** JustDNS
  can now be added to your home screen on a phone or desktop and opens like a
  normal app, full-screen and with its own icon — it even opens the last page
  while your connection is briefly down. When it can be installed, a small
  "Install JustDNS as an app" bar offers a one-tap install on Android and
  Chrome, or shows the "Share → Add to Home Screen" step on an iPhone.
- Improved: **the whole interface is now built for phones.** On a small screen
  the top menu becomes a bottom bar you can reach with your thumb, and every
  page — overview, log, block/allow, rewrites and settings — reflows to fit so
  nothing is cut off or spills sideways. On a computer the layout is unchanged.

## [0.1.23] - 2026-11-02

- New: **restore from a backup during first-time setup.** The very first screen of
  the setup wizard now asks whether you want to set JustDNS up fresh or restore a
  backup. Restoring still creates your login first (a backup never contains one),
  then brings back your settings, lists and rewrites from the file in one step —
  ideal for a new server, a reinstall or a move.

## [0.1.22] - 2026-11-02

- New: **choose what a blocked name answers with.** Under Settings → Protection,
  "Answer for blocked domains" now lets you pick between a null IP (`0.0.0.0` /
  `::`) and NXDOMAIN. **The new default is the null IP** — the same as AdGuard —
  so a blocked ad or telemetry host fails to connect instantly and apps move on.
  This fixes stalls some video players (for example YouTube) had with NXDOMAIN,
  where the player would retry the failed lookup. You can switch back to NXDOMAIN
  at any time.

## [0.1.21] - 2026-11-02

- New: **back up and restore your setup.** Under Settings → Backup & restore you
  can now download your whole configuration as a single file — your settings,
  your allow/block entries with their notes, your subscribed lists and your
  rewrites — and restore it later, or onto a new server. Restoring replaces your
  current setup and takes effect at once. The query log and your login are not
  part of the file.

## [0.1.20] - 2026-11-02

- The "Protection active" dot now shows a gentle sign of life for everyone. If
  you have "reduce motion" turned on, you get a soft fade instead of the
  expanding ring — so the dot still looks live without any large movement.

## [0.1.19] - 2026-11-01

- Fix: **your DNS rewrites now survive updates and restarts.** They are kept with
  the rest of your settings on the data volume, instead of inside the app image
  where a container update could drop them. Rewrites you add from now on are safe.

## [0.1.18] - 2026-11-01

- New: **notes on your allow and block entries.** Add an optional note to any
  domain you allow or block — a reminder of why it is there, like "my own NAS" or
  "smart-TV telemetry". The note shows under the name and can be edited or cleared
  at any time; it is never required and never changes what is resolved.
- Your own allow and block entries now stand out more clearly from the rest of
  the card, so a name you added by hand is easy to spot.
- Rewrites: deleting a rewrite now asks you to confirm first, so nothing goes by
  accident.
- Rewrites: edit a rewrite right in its row, instead of the form at the top
  filling back up.
- Rewrites: the target addresses now line up in neat columns, so a longer list is
  easy to read down.
- The Overview's "Protection active" marker gently pulses, so you can see at a
  glance that it is live.

## [0.1.17] - 2026-11-01

- New: **setup wizard.** On the very first start, JustDNS now walks you through
  setup step by step: administrator account and a name for the instance, the
  protection strength you want (Off/Minimal/Standard/Extreme, each with a plain
  description and a note on its false-positive risk), a resolver profile, and how
  long logs are kept.
- New: **protection strength as one setting.** Under Settings → Protection you
  pick the level with a single switch; it turns on the matching block lists
  automatically. Change individual lists by hand and the level reads "Custom".
- New: **instance name.** Give your JustDNS a name that shows in the top bar —
  handy when you run more than one.

## [0.1.16] - 2026-11-01

- New: **your own resolvers.** Under Settings → Upstream resolvers, you can now
  replace the profile's servers with a list of your own. Each entry takes an IP
  address and a transport — plaintext, DNS over TLS or DNS over HTTPS — plus the
  server name for the encrypted ones. The change takes effect immediately, with
  no restart; until there is a valid entry, the profile servers stay active.

## [0.1.15] - 2026-11-01

- New: **speed profiles.** Under Settings → Upstream resolvers, one switch picks
  between "Privacy", "Balanced" and "Speed". Each profile uses fitting resolvers
  — shown to you right below the switch — and sets how eagerly answers are cached
  and refreshed ahead of time, from privacy-friendly to extra fast.
- Changes to the profile, encryption and selection mode now take effect
  immediately, with no restart.

## [0.1.14] - 2026-11-01

- The top menu bar no longer wraps onto a second line and sits more tidily —
  including in German, where the labels are longer.

## [0.1.13] - 2026-11-01

- The whole interface is now available in **English and German**. A DE/EN switch
  in the top bar changes the language instantly, and your choice is remembered
  the next time you open the dashboard.

## [0.1.12] - 2026-11-01

- **Faster answers.** Frequently used sites are refreshed in the background
  before their entry expires, so you keep getting instant replies instead of an
  occasional slow one. If your DNS providers are briefly unreachable, JustDNS
  keeps answering from recent results so browsing doesn't stall.

## [0.1.11] - 2026-11-01

- The query log now highlights the names you redirect yourself and shows the IP
  address each request resolved to, so you can see at a glance where a device
  was actually sent.

## [0.1.10] - 2026-11-01

- You can now edit your redirects — rename them, point several names at the same
  address, and switch a single one off without deleting it.
- A new "Clear DNS cache" button under Settings makes a changed address or a new
  redirect take effect immediately.

## [0.1.9] - 2026-11-01

- Added "Enforce safe search": switch it on to keep Google, Bing, YouTube and
  DuckDuckGo in their family-safe mode for every device on the network.

## [0.1.8] - 2026-11-01

- You can now give a name your own fixed address — for example to reach a device
  at home under a memorable name like `nas.home` instead of its IP.

## [0.1.7] - 2026-11-01

- When something is blocked, the query details now name the exact list it came
  from, so you can tell why it was stopped.

## [0.1.6] - 2026-11-01

- The allow and block fields now explain how an entry also covers its
  subdomains, so it's clearer what a single entry will catch.

## [0.1.5] - 2026-11-01

- The "Lists" area is now called "Block/Allow", and your own allow and block
  entries live together on one page.

## [0.1.4] - 2026-11-01

- The lists section is split into clear sub-pages reached from a menu, so no
  single page runs long.

## [0.1.3] - 2026-11-01

- Your own lists added by URL now sit in a tidy, collapsible section.

## [0.1.2] - 2026-11-01

- Added a category filter to the ready-made list catalogue, so you can quickly
  find lists for ads, security, telemetry and more.

## [0.1.1] - 2026-11-01

- Manage what's filtered: keep your own always-allow and always-block lists,
  subscribe to lists by URL, and switch on curated ready-made lists with a
  single click.

## [0.1.0] - 2026-11-01

- First release. JustDNS filters ads and malware for every device on your
  network, with:
  - an overview dashboard showing protection status, resolved and blocked
    queries, active devices and a 24-hour activity chart;
  - a live query log you can search by domain or device;
  - settings to turn protection on or off, choose how upstream providers are
    used, and decide whether answers are encrypted;
  - a guided first-run setup that creates your administrator login.
