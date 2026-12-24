# The query log

*A German version of this guide is in [query-log.de.md](query-log.de.md).*

The **DNS log** (the **Log** page in the menu) is the detailed record of every DNS lookup:
what was asked, by which device, when, how it was answered, and what it resolved to.
It is how you answer "why is this site not loading?" or "what is this smart TV
talking to?".

## Reading a row

Each entry shows:

- **Time** of the lookup.
- **Device / client** — the device name if you have [named it](devices.md), otherwise
  the IP address.
- **Name** that was looked up, shown in lowercase ASCII form. An internationalised
  name (with umlauts or other non-ASCII letters) appears in its punycode form
  (`xn--...`), the way it travels over DNS.
- **How it was answered** — marked by a **coloured dot** at the start of the row, one of:
  - **Cache** — served from the local cache.
  - **Upstream** — looked up at your resolvers.
  - **Local** — answered by JustDNS itself.
  - **Rewrite** — answered by one of your [rewrites](rewrites.md).
  - **Blocked** — stopped by a filter. A coloured **reason tag** says why at a glance, and
    expanding the row shows the full [decision trace](decision-trace.md).
- **Transport** — a query that came in encrypted carries a **DoT** or **DoH** tag. An
  unencrypted query on port 53 carries none; opening the row names the transport when it
  was recorded.
- **Phishing** — if [phishing detection](phishing.md) fired, the row carries a marker
  right next to the name: **amber** for a warning, **red** for a block.
- **Addresses** it resolved to (empty for a block or a non-address record).
- **Server** — in a [high-availability](high-availability.md) cluster, a small badge shows
  which node answered the query, by its **hostname** (the host part of the node's
  address) rather than a cryptic id. Your own node's rows are dimmed and marked as this
  node. On a single-node instance there is only ever one server, so the badge is hidden.

## Search

Type in the search box to filter the log by **domain or IP**. It matches any part of the
**name** and of the **client address**, ignoring case. A search counts as a filter: it
reads the full stored history (see below), so a name looked up a while ago still turns
up. To narrow to one device by its friendly name, use the **Device / group** filter
instead. Only while a **Country / network** filter is set does the search stay on the
live feed, and there it also matches the device's friendly name.

## Filtering and the full history

Above the list is a **filter bar**. The common filters are in the open:

- **Source** — toggles for blocked, cache, upstream, local and rewrite. Tap one or
  several; several show any of them.
- **Transport** — toggles for **DNS** (unencrypted on port 53), **DoT** and **DoH**.
  Multi-select: tap several and the list shows all of them. Entries logged before this
  version carry no transport and match no selection.
- **Phishing** — shows only entries where [phishing detection](phishing.md) fired:
  **hits only**, **warned only** or **blocked only**. This is how you hunt down a
  suspicious name such as a freshly registered lookalike domain — across the whole
  history, too.
- **Blocklist**: shows only hits from one list. On offer are your subscribed lists, the
  presets and your **own blocklist**. The field only appears when there is at least one
  blocklist.
- **Hide domains**: enter domains as tags, one per Enter. Every hit on the domain and its
  subdomains drops out of the list (suffix match, so `google.com` also hides
  `www.google.com`). Handy for taking a noisy name out of the picture.

Behind **More filters** are the rarer ones:

- **Record type** — A, AAAA, HTTPS, and so on.
- **Response code** — NOERROR, NXDOMAIN, SERVFAIL, …
- **Resolver** — which upstream answered (only the ones that have answered recently
  appear in the list).
- **Device / group** — a single [named device](devices.md) or a whole
  [group](policies.md). Only named devices are offered; a group matches every device in
  it. A device defined as an address range (CIDR) matches every observed address inside
  it, following the same "most specific device wins" resolution as the device column.
- **Country / network (ASN)** — narrows by where the answer resolves. This applies to
  the **live feed** only: the stored history has no geo index, so this filter rests as
  soon as another filter switches the view to history.
- **From / To** — a time range.

As soon as you set any filter or type a search (other than Country / network), the page switches from the live tail to the **full
stored history**: it reads straight from the durable log on disk, so you are no longer
limited to the most recent entries kept in memory. Because this view spans several days,
the **Time** column here also shows the **date**. **Live** still works with a filter: the
switch refetches the filtered view every couple of seconds, new matches appear at the top
of the list, and older pages you already loaded stay put. Live is only off once you set a
**To** time, because a closed range cannot grow. Use **Load older** at the
bottom to page further back through the history, and **Reset filters** to clear
the filters (an entered search stays in the search box until you clear it) and return
to the live view.

The search box works alongside the filters, so you can, for example, show every
**blocked** lookup for *"doubleclick"* over a chosen afternoon.

## Collapsing and expanding the detail panel

The **detail panel** sits next to the table. The **toggle button** in the toolbar
collapses it so the table takes the full width. Clicking a row reopens the panel
automatically.

## Opening a row

Click a row to expand it. The detail lists the record (domain, client, type, response
code, source, answers, resolved addresses, duration and the full time) and the
[decision trace](decision-trace.md). For a blocked entry it also names the **list** and
the **rule** that matches the name today. Admins and editors get a one-click fix right
there: **Add to allow list** for a blocked name, **Add to block list** for one that got
through. It acts on exactly the name of that row. If the name already sits on the
opposite list, it is removed there first so the two lists never contradict each other.
On a cluster follower the button is hidden, because changes are made on the main node.

## Downloading

**Download** next to **Filters** saves the query log as a file. In the dialog you pick the
**period** (the last 1, 2 or 4 hours, or under **Custom** any number of minutes back from now,
say the last 5 minutes) and the **format**:

- **TXT**: readable, one line per query, with a header (period, filters) and the count at the end.
- **CSV**: for Excel or LibreOffice. Semicolon delimiter (fits a German Excel) or comma,
  (default per language: German semicolon, English comma), UTF-8 with BOM, fields holding the
  delimiter or quotes are quoted properly. Values starting with `=`, `+`, `-` or `@` get a
  leading `'` so Excel never runs them as a formula.
- **JSON Lines** (`.jsonl`): one JSON object per line, for scripts, `jq` or a SIEM. Decision,
  reason and type are fixed keys here (`blocked`, `upstream`, `blocklist`), plus the numeric
  values of type and response code. Next to the list name this format also carries the list's
  internal ID.

Every line holds the time (ISO 8601 in the server's time zone), device (name and IP), domain,
type, transport, decision, reason and the list's **name** (when there is one, not its internal
ID), response code, answer IPs, upstream, node and duration. The order matches the table: newest first. In a
[cluster](high-availability.md) the file holds the rows of every node this node's log knows,
with the node column.

By default you get the full, unfiltered log of the period. If you searched or filtered, you
can turn on **Apply active filters**; then search, decision, transport, device or group, type,
response code, upstream, phishing, blocklist and hidden domains apply to the file too. The period from the dialog still applies,
the from/to of the filter panel does not.

**Compress (gzip)** gives a `.gz` file, much smaller and worth it from 2 hours. Each file
holds at most 24 hours and 1,000,000 rows; when the limit is hit, the oldest queries are
missing and the TXT file says so at the end. The file name carries the period, for example
`justdns-log_20261207-1047_20261207-1147.csv`.

Every signed-in role that can see the query log may download it. Each download is written
to the audit log with period, format and filters (action `queries.export`, with the token name
when an API token was used). Only one download runs at a time, a second one is turned away
until it ends. Each user gets at most 20 downloads per 10 minutes. A download ends after 30
minutes at the latest, and if the browser reads nothing for 60 seconds (say it is paused), the
server stops and frees the slot.

Technically: `GET /api/queries/export` with `minutes` (1 to 1440, default 60), `format` (`txt`,
`csv`, `jsonl`, default `txt`), optionally `gzip=true`, `lang` (`de`, `en`), `delimiter` (`semicolon`, `comma`) and
the same filters as the history (`q`, `source`, `device`, `group`, `origin`, `recordType`,
`responseCode`, `resolver`, `phishing`, `transport`). The server reads the database page by page and
streams the file, it never holds the whole period in memory. With an API token the call
works from a script too.

## Clearing

**Clear**, next to the filter, empties the log without waiting for retention. You pick
**everything** or everything **older than** 7, 30 or 90 days. The run covers the **whole
cluster**: the primary node clears its own log and passes the same cutoff to every other
node. If a node was unreachable, the dialog says so and the cutoff is caught up on the
next sync.

The button is for administrators and only on the primary node, like the other cluster
functions. Cleared queries are gone for good, and with them whatever
[reports](reports.md) and [statistics](stats.md) derive from that period. Clearing
**everything** also sets the totals on the overview back to zero.

Technically: `POST /api/queries/purge` with `keepDays` (0 clears everything). The
response says, per node, whether the cutoff arrived. The delete runs through the same
queue as retention, in time slices, and never holds up the writer. Every run is recorded
in the [audit log](users-roles-mfa.md).

## Turning it on or off

The log depends on **Query log** being enabled under [Settings](settings.md). It is a
real switch on the recording itself: turn it off and this node stops writing any new
rows, so the live tail, the explorer and the dashboard statistics all stop gaining
entries (what is already stored stays until retention drops it). Turn it back on and
recording resumes on the next query, no restart. There you also set the
**Retention**: how many days of history to keep (1 to 365, default 7). Older entries
are dropped automatically, checked once an hour.

## Live view vs. the whole cluster

The **live** tail shows only the queries **this node** answered — it is a fast,
in-memory stream of this node's own traffic. As soon as you **filter**, the page reads
the full stored history instead, and in a [cluster](high-availability.md) that history
spans **every** node: each node pulls its peers' entries, and a **server badge** marks
which node answered each row. So if a device uses a different node for DNS, you will not
see it in the live tail here — apply a filter (or open the log on that node) and its
queries appear, badged with their node.

---

## For the technically curious

Entries are written to a DuckDB store on the `/data` volume (`queries.duckdb`, or the
path set in `JUSTDNS_DB_PATH`). Retention is enforced by an hourly pass that drops
entries older than the configured window, in small time slices so it never stalls the
writer. If the log file is damaged and cannot be opened at start, it is set aside as
`queries.duckdb.corrupt-<ms>` (a Unix time in milliseconds, its `.wal` alongside) and a fresh log is started, so
the node keeps answering DNS; nothing is deleted. A "blocked" entry records the
category and the specific list or rule that matched (the same precedence the
[policy engine](policies.md) applies: allow first, then your own block list,
group and device ad-hoc blocks, your feeds, then blocked services, first match wins). Because
blocking and rewriting happen before the cache, those sources are logged distinctly
from cache and upstream answers, so the log reflects exactly which stage produced each
answer. The device shown is resolved from the client's source IP at display time via
your device list, so renaming a device updates past rows too.

**Two read paths — why.** The live tail serves from a small in-memory ring of the most
recent events, which is what makes it instant and lets it poll every couple of seconds
without touching the disk. The filtered view instead runs a real query against the
DuckDB store, which holds the whole retained history, not just the ring. Those are two
genuinely different sources, which is why setting a filter switches to the store: the
ring cannot answer "every blocked AAAA lookup last Tuesday". The store is up to a
couple of seconds behind the very latest events (the writer batches rows and flushes on
a short interval), so live on the filtered view refetches on that same beat instead of
tailing the ring. A text search alone
also uses the store, matching the name or the client address; the live tail with a geo
filter is the only path that also matches device names. The filtered reads use
a second, read-only database connection cloned off the writer's, so a long scan never
blocks the stream of new events.

**Cluster merge.** Each node pulls only its peers' **own** rows (never rows they
pulled from someone else), starting at a per-peer watermark and never reaching further
back than the retention window, up to 5,000 rows per sync cycle. Pulled rows are stored
with the peer's node id as their origin, and a row that is already present is not
written twice. The full decision trace stays on the node that answered (see
[decision trace](decision-trace.md#in-a-cluster)).

**The server badge** resolves the row's origin — the node id the cluster sync tags each
pulled entry with — to a hostname at display time, using the HA roster (node id → each
node's advertised address). The badge shows the host part of that address, so you see
`dns-02` rather than a 16-character id. The roster is read from a small
`/api/nodes` endpoint that any signed-in user may call (it carries only node ids and
hostnames, never the sync key or peer health), so the explorer can label rows for viewers
as well as admins. A node with no advertised address yet simply shows no label.

**Paging.** "Load older" uses *keyset* pagination rather than an offset: each page
remembers the `(time, row)` of its last entry and the next page asks for rows strictly
older than that. This stays correct and fast even over millions of rows and when many
events share the same millisecond, where a plain `OFFSET` would drift or slow down. The
block reason for an entry is still fetched on demand when you expand it, so filtering
adds no schema and no per-row cost.
