# The overview

*A German version of this guide is in [overview.de.md](overview.de.md).*

The **Overview** is the home screen — a live dashboard of what your DNS is doing
right now and over the last day. Apart from pausing protection, you don't configure
anything here; it's the pulse of the system.

## What you see

- **Protection active / Protection paused**: the status line at the top.
- **Pause protection** (admins only): switch off block lists, phishing protection and
  NRD for **1 min**, **5 min** or a **custom** number of hours with **Pause all**, to
  troubleshoot a false positive. It resumes on its own; **Resume** ends it early.
  Local rewrites keep working during a pause.
- **New in** *version*: after an update, a card names what the new version brings and
  links to it. Dismissed once per version; a first install shows none.
- **Queries resolved** (**Total**): the big counter of how many lookups JustDNS has
  answered, with three figures beside it:
  - **Blocked**: how many lookups were filtered.
  - **From cache**: the share of answers served instantly from the cache instead of
    a fresh upstream lookup. Higher is faster.
  - **Active devices**: how many different devices sent the most recent 1,000
    queries.
- **Live rate**: queries per second or per minute (**sec** / **min**), updating as
  traffic comes in, above a graph of queries per hour over the last 24 hours. Hover
  the graph to read an hour.
- **Last 24 hours**: **Queries**, **Blocked** and **Response time (median)**.
- **Busiest clients**: the devices with the most queries over the last 24 hours and
  their share, by name if you have [named them](devices.md).
- **Resolver response times**: how each upstream resolver you forward to is
  performing (see below).
- **Recently resolved**: the latest lookups with device, record type, how each was
  answered and how long ago.

## Response time

The **Last 24 hours** tile shows the **median** response time: the typical query.
On a cache-heavy setup this is near zero, because most answers come straight from
the cache. The median is used rather than the average so one slow lookup can't
mislead you. The slow tail (95th percentile, p95) is shown per resolver, see below.

## Resolver response times

JustDNS usually forwards to more than one upstream resolver (by default DNS4EU and
Quad9, raced against each other). This section breaks the response time down **per
resolver**, so you can see which one is actually answering and how fast each is:

- Each resolver is listed by name — its encrypted (DoT/DoH) certificate name, such
  as *dns.quad9.net*, or its plain IP address — **busiest first**.
- The headline figure is that resolver's **median** answer time; hover a row to see
  its **95th percentile** too.
- Beneath it is how many answers that resolver gave over the last 24 hours.

Only lookups actually **forwarded** to an upstream count here — answers from the
cache, blocks and local rewrites never reach a resolver, so a cache-heavy or freshly
started instance may show little or nothing. It's a quick way to tell whether one of
your resolvers is consistently slower than the others, or to confirm a resolver you
added by hand is really being used.

---

## For the technically curious

The live rate is derived on the client from successive polls of the stats endpoint,
not stored server-side. The 24-hour figures and the response-time percentiles are
computed over recorded queries in the log store, so they depend on the
[query log](query-log.md) being enabled. The 24-hour response-time statistics are
taken over **all** queries, cache hits included, which is why a cache-heavy instance
reads fast; the median is shown specifically so a single slow upstream lookup cannot
pull the headline number out of proportion.

The per-resolver figures are kept apart: each upstream answer is tagged with the
resolver that gave it as it is recorded, and only queries with source *upstream*
carry one — so the per-resolver percentiles are computed over just the forwarded
lookups, not the cache hits that dominate the headline numbers. They survive a
restart the same way the other figures do, rebuilt from the log on startup.
