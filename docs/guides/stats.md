# Statistics

*The German version of this guide is at [stats.de.md](/guides/stats/).*

The **Statistics** page shows DNS analytics and trends for the selected period at a
glance: query volume, cache ratio, blocks, upstream queries, latency, the busiest
clients and domains, plus breakdowns by query type and block reason. The period is
switchable at the top: **24 h**, **7 days**, **14 days**, **30 days** or a **Custom**
range.

## Key figures (KPI cards)

Six numbers at the top:

- **Total queries** in the selected window.
- **Blocked** queries (by blocklist, phishing protection or threat-IP filter),
  with percentage.
- **Cache hits**, with percentage.
- **Upstream queries**: the queries that really went to an upstream, with percentage.
  Cache hits, blocked queries and queries answered from a local zone or by a rewrite do
  not count towards it.
- **Active clients** that sent at least one query in the window.
- **Median latency** in milliseconds.

Every card carries its own small timeline. Hovering it shows the time and the value at
that point. **Active clients** and **Median latency** now show their own timeline
instead of the query timeline.

**Total queries**, **Blocked**, **Cache hits** and **Upstream queries** show a
comparison with the preceding period below the number, depending on the selected window
against the **previous day**, the **previous week** or the equally long **previous
period**. **Active clients** and **Median latency** show no comparison, because no clean
comparison can be formed for those two values.

## Timeline

The timeline uses the full width of the page and adapts to the window size. It shows
three series at once: **Queries**, **Cache hits** and **Blocked**. A legend above the
chart lists these three series with their colours. The grid follows the length of the
period and is shown above the chart as well (for example `Grid 15 minutes`).

While hovering, a readout follows the pointer and shows the values of all three series
at that point in time. Keyboard operation works as well: focus the timeline, then step
through the points with the left and right arrow keys, `Escape` closes the readout.

Note for clusters: older nodes do not deliver the new values yet. For those nodes the
interface falls back to 0, so the timelines show flat zero lines and the key figures
show 0 until the node has been updated.

## The four donut cards

**Query types**, **Block reasons**, **Block lists** and **Blocked share** sit side by side,
each as a donut
with a legend next to it. The legend gives colour, name and share in percent per entry.
Hover a segment or a legend row and the others step back while the centre of the donut
shows the name and the share. A card without data shows the empty-range notice instead.

### Query types

Distribution of DNS queries by record type (A, AAAA, HTTPS, PTR, etc.), the eight most
frequent ones.

### Block reasons

Breakdown of blocked queries by category:

- **Blocklist**: rejected by a name blocklist.
- **Phishing**: detected by phishing protection.
- **Threat IP**: the resolved address was on an IP blocklist.
- **Warning**: phishing protection only warned, the answer was delivered.

### Block lists

Which list produced how many hits in the selected range, the eight largest. Subscribed
lists and blocked services appear with their name, your own blocks under **Own list**. A
list without a name shows its shortened id; the full value appears when you rest on the
row.

### Blocked share

How many percent of all queries in the selected range were blocked: **Blocked** against
**Passed**. The same value appears as a number in the **Blocked** metric at the top of the
page.

## Top blocked domains / Top clients

Lists of the most frequently blocked domains and the busiest clients, each with query
counts. Every row carries a share bar that relates the row to the highest value of that
list.

## Prometheus metrics

The `/metrics` endpoint exports additional counters:

| Metric | Labels | Description |
|--------|--------|-------------|
| `justdns_queries_by_type_total` | `type` (A, AAAA, HTTPS, PTR, other) | Queries by record type |
| `justdns_blocked_by_reason_total` | `reason` (blocklist, phishing, threat_ip) | Blocks by reason |
| `justdns_blocked_by_list_total` | `list` (subscription id, own, svc:...) | Blocks per block list (24 h) |
| `justdns_nrd_hits_total` | - | NRD hits (Newly Registered Domains) |

## API endpoints

| Path | Parameters | Description |
|------|-----------|-------------|
| `GET /api/stats/query-types` | `from`, `to`, `node` | Query type distribution |
| `GET /api/stats/block-reasons` | `from`, `to`, `node` | Block reason distribution |
| `GET /api/stats/window-figures` | `from`, `to`, `node` | Active clients and median latency over the whole period |

The first two return JSON arrays sorted by count descending.
`window-figures` returns an object with `activeClients` and `medianMs`. Both values
are approximated so that long periods stay cheap in memory.
