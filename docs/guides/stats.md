# Statistics

*Die deutsche Fassung dieses Leitfadens steht in [stats.de.md](stats.de.md).*

The **Statistics** page shows DNS analytics and trends of the last 24 hours at a
glance: query volume, cache ratio, blocks, latency, the busiest clients
and domains, plus breakdowns by query type and block reason.

## Key figures (KPI cards)

Five numbers at the top:

- **Total queries** in the selected window.
- **Blocked** queries (by blocklist, phishing protection or threat-IP filter),
  with percentage.
- **Cache hits**, with percentage.
- **Active clients** that sent at least one query in the window.
- **Median latency** in milliseconds.

## Timeline

A bar chart shows query distribution in quarter-hour slots
over the last 24 hours.

## Query types

Distribution of DNS queries by record type (A, AAAA, HTTPS, PTR, etc.)
as horizontal bars, sorted by frequency.

## Block reasons

Breakdown of blocked queries by category:

- **Blocklist** — rejected by a name blocklist.
- **Phishing** — detected by phishing protection.
- **Threat IP** — the resolved address was on an IP blocklist.

## Top blocked domains / Top clients

Lists of the most frequently blocked domains and the busiest clients,
each with query counts.

## Prometheus metrics

The `/metrics` endpoint exports additional counters:

| Metric | Labels | Description |
|--------|--------|-------------|
| `justdns_queries_by_type_total` | `type` (A, AAAA, HTTPS, PTR, other) | Queries by record type |
| `justdns_blocked_by_reason_total` | `reason` (blocklist, phishing, threat_ip) | Blocks by reason |
| `justdns_blocked_by_list_total` | `list` (subscription id, own, svc:...) | Blocks per block list (24 h) |
| `justdns_nrd_hits_total` | — | NRD hits (Newly Registered Domains) |

## API endpoints

| Path | Parameters | Description |
|------|-----------|-------------|
| `GET /api/stats/query-types` | `from`, `to`, `node` | Query type distribution |
| `GET /api/stats/block-reasons` | `from`, `to`, `node` | Block reason distribution |

Both return JSON arrays sorted by count descending.
