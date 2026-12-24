# The overview

*A German version of this guide is in [overview.de.md](overview.de.md).*

The **Overview** is the home screen — a live dashboard of what your DNS is doing
right now and over the last day. Apart from pausing protection, you don't configure
anything here; it's the pulse of the system.

## What you see

- **Header**: whether protection is active, and the last 24 hours in one sentence
  (queries, blocked, median response time). Below it **Pause protection** (admins
  only), **Open log** and, in a cluster, how many nodes are in sync.
- **Pause protection** (admins only): switch off block lists, phishing protection and
  NRD for **1 min**, **5 min** or a **custom** number of hours with **Pause all**, to
  troubleshoot a false positive. It resumes on its own; **Resume** ends it early.
  Local rewrites keep working during a pause.
- **New in** *version*: after an update, a card names what the new version brings and
  links to it. Dismissed once per version; a first install shows none.
- **Day clock** (see below): the last 24 hours as a ring, one ray per hour or quarter
  hour.
- **Busiest devices** and **Most blocked**: for the last 24 hours or for the period
  you picked in the clock, by name if you have [named the devices](devices.md). Without
  a name of your own, the PTR name that
  [conditional forwarding](conditional-forwarding.md) asked the router for is shown.
- **Recently resolved**: the latest queries with device and how each was answered,
  with a link to the full log.
- **Figures line**: total queries, blocked, share from the cache and how many devices
  were active in the last 24 hours.
- **Last blocked**: the most recently blocked domain with device and time. **Allow**
  lets it through from now on, **View in log** shows the query.
- **Protection**: the four layers that check every query (lists, phishing, DNSSEC,
  privacy), each linking to its page.
- **Cluster** (only with several nodes): share of queries per node over the last
  24 hours, with primary and follower nodes.
- **Resolver response times**: how each upstream resolver you forward to is
  performing (see below).

## The day clock

The clock always shows the **last 24 hours**, not the calendar day. Midnight is at
the top, the **hand** points at now. Each ray is one hour (or one quarter hour): the
red inner part is blocked, the green outer part let through.

- **Today** runs from midnight to the hand, in full colour.
- **Yesterday** starts right after the hand and runs to midnight. Those rays are
  **fainter**, and the label reads for example *yesterday 15:00 to 16:00*. So nothing
  after the hand is in the future, it is the previous day.
- **Hover** shows one hour in the middle of the clock (queries, blocked, from cache,
  median). **Click** pins it, **drag** picks several hours. On a phone tap, hold and
  swipe. **Back to now** clears the pick.
- The picked period also applies to **Busiest devices** and **Most blocked**.
- You can switch between **hours** and **quarter hours**, and in a cluster between
  **All nodes** and a single node.
- While recording has run for less than 24 hours, the older rays stay empty.

## Response time

The header and the day clock show the **median** response time: the typical query.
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

## Next steps

- [Name your devices](devices.md) — so you can see which device queries what
- [Manage lists](lists.md) — add or remove block lists
- [Policies](policies.md) — custom rules for individual devices or groups
- [Statistics](stats.md) — queries, cache and blocks over time
