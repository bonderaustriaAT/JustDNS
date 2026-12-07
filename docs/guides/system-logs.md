# System & diagnostics

*A German version of this guide is in [system-logs.de.md](system-logs.de.md).*

The **System & diagnostics** page (in the *System* section of the menu, admin only)
answers one question at a glance:
**is JustDNS healthy, and if something is wrong, where?** It pairs a snapshot of the
server's **runtime status** with a live feed of its **diagnostic log** — the
server's own operational events, so you rarely need to drop to `docker logs`. At the
top of the page sits the update card, covered in the [updates guide](updates.md).

This is the **system** log (how the server itself is doing). It is a different thing
from the **DNS log** (what each device looked up), which is the **Log** page in the
*Overview* section and is covered in the [query-log guide](query-log.md).

## Support bundle and current problems

Below the update card sits the **Support bundle** card. It helps when something does
not work and you need help (Discord or a GitHub issue).

### Create a support bundle

1. Pick the **time span**: last 1, 6, 12 or 24 hours (default 1 h).
2. Leave **Anonymize devices** on (default). Device IPs, MAC addresses, device names,
   user names and the host name are replaced by placeholders. The IPs of the nodes,
   the cluster and the upstreams stay visible, they are needed for network errors.
3. Click **Create support bundle**. The ZIP file `justdns-support-<node>-<time>.zip`
   downloads right away.

In a cluster the bundle always holds all nodes, there is nothing to choose. JustDNS
fetches the system log, journal, updater log and updater state of every other node over the sealed
cluster channel and puts each node in its own folder under `nodes/`, the primary
first, then the followers. For each node `node.json` names the node id, the name, the
role, the version and whether the node was reachable while the bundle was created. A
node that cannot be reached is noted with the reason in its `node.json`, and the
bundle is created anyway. Time span and anonymizing apply to all nodes; with
anonymizing on, the node list shows `node-1`, `node-2` and so on instead of the
addresses.

Passwords, keys, tokens, the cluster key, webhook addresses, the metrics token,
cookies and password hashes are **always** removed, even with anonymizing switched
off. Creating a bundle is admin only and recorded in the
[audit log](users-roles-mfa.md) (`support.bundle`).

### Current problems

Below, **Current problems** shows everything that went wrong in the last 24 hours and
is not fixed yet, for example a port the block page cannot bind, an upstream that is
down or a failed list refresh. Once the problem is fixed, the row disappears by
itself. Every row can be copied. "No open problems" means: all fine.

With **Done** an admin removes a row by hand, for example when the error was known
and harmless. This applies to this node and is written to the
[audit log](users-roles-mfa.md) (`support.ack`). If the error happens again, the row
shows up again.

Input mistakes such as a wrong password, a wrong MFA code or invalid input are not
problems. They are only in the audit log. Errors reported by the web interface show
the account that reported them.

### Timeline

**Show timeline** expands all events of the last 24 hours, newest first, optionally
for one **area** (DNS listener, upstreams, lists, cluster, backup, sign-in and so on)
and with **Problems only**. The timeline is meant for support: normal events such as
a list refresh or a sign-in are not problems. Every row and the whole list can be
copied.

### Reproduce an error

If an error only shows up now and then, **Reproduce an error** switches the log to
*debug* for 2, 5, 10, 15 or 30 minutes, with a countdown. Reproduce the error in that
time and create the support bundle afterwards. The level goes back on its own, even
if you close the page; **Stop now** ends it early. If the server was started with
`RUST_LOG`, the feature is locked. Start and end are recorded in the audit log
(`support.reproduce`, `support.reproduce.stop`).

### Errors from the web interface

If a page of the web interface crashes, JustDNS shows a notice with **Reload**, and
the navigation keeps working. The error is reported to the server (for signed-in
users) together with script errors and server errors (HTTP 500). It shows up in the
timeline under *Interface* and in the bundle as `ui-errors.json`.

## Runtime status

The **Runtime status** tiles are a point-in-time snapshot, refreshed every two
seconds:

- **Version** — the running build, with the process **uptime** beneath it.
- **Services** — the four DNS front ends (**UDP**, **TCP**, **DoT**, **DoH**), each
  with a dot: green when it is serving, grey when it is off. DoT and DoH are off
  until you enable them under [Encrypted client DNS](encrypted-dns.md), so grey
  there is normal.
- **Last list refresh** — when the block/allow subscriptions were last fetched, and
  whether that run succeeded. The tile turns red if the last refresh failed.
- **Cache entries** — how many answers are currently in the response cache.
- **Active devices**: how many different client addresses appear among the last 1,000
  queries this node answered.
- **Loaded list entries** — the total number of rules loaded, broken down into
  ads/trackers, malware, your own blocks and allow entries.

## The diagnostic log

Below the status is the live **Diagnostic log**, showing up to the 500 most recent
events. Each line is one event the server emitted, newest first, with its **time**, a coloured **severity badge**, the **source** (which part
of JustDNS logged it) and the **message**.

- **Filter by severity** with the buttons: *All*, *Warnings+* (warnings and errors)
  or *Errors only*.
- **Search** narrows the list to lines whose message, source or fields contain your
  text — applied instantly as you type.
- **Filter by category** with the dropdown (shown once more than one subsystem has
  logged): keep only *Core*, *DNS & upstreams*, *Lists*, *Web & HA*, *Storage* or
  *Schedules*, so you can watch one part of the server without the rest scrolling past.
- **Download .txt** saves exactly what you are looking at (filter and search
  applied) as a plain-text file, handy for pasting into a bug report.
- If any **error** is in view, a **red banner** appears above the log and the error
  rows are tinted red, so a problem is hard to miss.

### Verbosity (temporary)

Above the log is a **Verbosity** switch — *Normal*, *Debug* or *Trace*. It changes
how much JustDNS writes, not just what the stream shows: *Debug* and *Trace* turn on
the extra detail the DNS engine normally keeps quiet (per-query upstream retries,
matcher recompiles, and more). It takes effect immediately, with no restart.

The change is **deliberately temporary**: a restart returns to *Normal*, so a debug
session you forget about cannot quietly keep filling the disk. Use it to watch a
problem happen, then drop back to *Normal*. (If the server was started with an
explicit `RUST_LOG`, the switch shows *Custom* and a choice here overrides it until
the next restart.)

### What the engine logs

Beyond startup and errors, the DNS engine reports the operational events that used
to be invisible — so a problem shows up here rather than only in the symptoms:

- **Upstream health** — when a resolver stops answering it is marked *unhealthy*
  (one warning, not one per query); when it answers again, one *recovered* line.
- **Feed refreshes** — each subscription logs its new entry count and how long the
  download took, and a **warning** if a feed suddenly lost most of its entries (a
  likely-broken source, which would otherwise silently weaken blocking).
- **DNSSEC** — a validation failure (*Bogus*, the forged answer is refused) is logged
  as a warning with the name.
- **Settings & schedules** — applying new settings (which rebuilds the upstream pool,
  cache tuning and policies) and a schedule window opening or closing each log one
  line, so a live change is accounted for.

Most of these are *info* or *warning* and are always on. The per-query detail (retry
over TCP, the DNSSEC checking-disabled probe) is *debug*, so it appears only while
the verbosity switch is on *Debug* or *Trace*.

## Where the log is kept

The diagnostic log is written to three places at once:

- **Standard output** — as before, for `docker logs` and your container platform.
- **In memory**: a rolling buffer of the most recent 5000 events, which is what the
  System & diagnostics page shows. It is cleared on restart.
- **A file on disk**: hourly rotating files (24 hours kept), so the log **survives a restart**. In
  the container it lives under `/data/logs` (on the mounted volume), named
  `justdns.<date>-<hour>.log`.

By default the on-disk log keeps the **last 24 hours**, and the whole folder stays
under 100 MB. See below to change or disable it.

JustDNS also keeps in the same folder:

- `journal-<date><hour>.jsonl`: the event journal per area (timeline and current
  problems), also 24 hours. It is read back on start, so the timeline survives a
  restart.
- `startup-<time>.json`: a startup report per start (version, data path, listeners,
  active modules, free space), the last 10 are kept.
- `crash-<time>.txt`: a crash report if JustDNS crashes, the last 5 are kept. If
  JustDNS ends uncleanly (for example an OOM kill), the next start notes it in the
  journal.

The updater writes its own log to `/data/update/updater.log`.

---

## For the technically curious

### Configuration

The file sink is controlled by three environment variables, read at startup:

| Variable | Default | Effect |
| --- | --- | --- |
| `JUSTDNS_SYSLOG_DIR` | `logs` (the image sets `/data/logs`) | Directory for the rotating log files. |
| `JUSTDNS_SYSLOG_RETENTION` | `24` | How many hourly files to keep; older ones are deleted. The whole log folder stays below 100 MB. |
| `JUSTDNS_SYSLOG` | *(on)* | Set to `off`, `0`, `false` or `no` to switch the **file** sink off. |

Turning the file sink off still leaves the in-memory buffer (and so the System & diagnostics page)
and standard output working — only the on-disk copy stops. The in-memory buffer
holds the most recent 5000 events regardless.

The overall log level follows the usual `RUST_LOG` / `tracing` `EnvFilter`
convention (default `info`); raising it to `debug` feeds the extra detail to all
three sinks at once. The **Verbosity** switch on the System & diagnostics page does the same at
runtime via a `tracing` reload layer — it swaps in a new filter spec (for example
`info,justdns_dns=debug,…`) and rebuilds the callsite-interest cache, so
previously-disabled events start flowing without a restart. It is **not** persisted;
a restart returns to the `RUST_LOG`/default level.

### Endpoints

These endpoints back the page:

- `GET /api/health` — **unauthenticated**. Returns `{"status":"ok","uptimeSecs":N}`
  while everything runs. If a background task has stalled or a component is down, it
  answers **503** with `"status":"degraded"` and a `failing` list naming what is stuck.
  No version and no other internals, so it is safe to expose to a health checker. The
  container's Docker `HEALTHCHECK` curls it every 30 seconds. `failing` names `dns`
  when the own DNS listener stops answering its self-test. The field `upstream`
  (`ok`, `fail`, `unknown`) says whether the DNS upstreams answered the last
  keepalive round; it is a hint for the updater and never turns the answer into 503.
- `GET /api/logs/system?level=&limit=` — **admin only**. Returns the recent events
  from the in-memory ring, newest first, optionally filtered to a minimum severity
  (200 by default, at most 2000).
- `GET /api/logs/level` / `PUT /api/logs/level` — **admin only**. Read or set the
  live verbosity (`normal`/`debug`/`trace`). The change is applied through the
  reload layer and is not persisted. A set is recorded in the [audit log](users-roles-mfa.md)
  (`logs.level`).
- `GET /api/diag` — **admin only**. Returns the runtime-status snapshot behind the
  tiles (version, uptime, listeners, feeds, cache and list sizes, active clients,
  and the active log level).
- `GET /api/support/status`: **admin only**. Current problems and event counts per
  area; `GET /api/support/journal?area=&hours=&limit=` returns the timeline.
- `POST /api/support/problems/ack`: **admin only**. Acknowledge a problem
  (`{"area", "action", "key"}`), applies to this node.
- `GET /api/support/bundle?hours=&anonymize=`: **admin only**. The support bundle as
  ZIP, in a cluster with all nodes.
- `GET`/`POST`/`DELETE /api/support/reproduce`: **admin only**. Read, start
  (`{"minutes": 1-30}`) or stop reproducing an error.
- `POST /api/diag/client-errors`: **signed in**. Errors from the web interface,
  throttled per user.

The version is deliberately exposed only to an admin (`/api/diag`) and to a scraper
holding the [metrics token](metrics.md) (`/metrics`), never on the open health
endpoint, so an unauthenticated caller cannot fingerprint the build.

### Implementation

The log capture is a small `tracing` layer that appends each event to a bounded,
shared ring buffer; the same buffer is handed to the web layer so the API reads what
the rest of the process writes. The rotating file is a separate `tracing-appender`
layer (hourly rotation, ANSI disabled). The runtime status is a cheap shared handle
the binary updates as listeners come up and feeds refresh, which the diagnostics
endpoint reads on demand — nothing is polled or recomputed per request.
