# Recursive resolution

*A German version of this guide is in [recursive-dns.de.md](recursive-dns.de.md).*

Normally JustDNS forwards every query that is neither blocked nor cached to
**upstream resolvers** (DNS4EU or Quad9, for example). With **recursive resolution**,
JustDNS asks on its own instead: first the root servers, then the servers of the
top-level domain, then the domain's responsible name servers. No third-party resolver
sits in between anymore.

## When is it worth it?

- **No single provider sees everything.** When forwarding, all your queries end up
  together at one resolver. Recursively, each name server only sees the queries for its
  own zone.
- **Independent of any one service.** If an upstream goes down or filters differently
  than you want, it does not affect you.

The price:

- **Plaintext over port 53.** The responsible name servers almost only speak unencrypted
  DNS, so your provider can read the queries again. The **Encrypt upstream** switch has
  no effect on recursive lookups, only on the upstreams used as fallback. Recursive means
  more independent, not more private than DoT.
- **The first lookup takes longer.** A domain that is not cached yet needs several
  rounds (typically 100 to 300 ms). After that the cache answers as usual.
- **Outgoing port 53 must be open.** Some networks and providers block DNS to arbitrary
  servers.

## Switching it on

**Settings → Upstream resolvers → Resolve yourself**:

- **Recursive resolution** turns the mode on. The change applies at once, no restart.
- **Fall back to upstreams on errors** is **off** by default. Off means purely
  recursive: if resolution fails, the device gets SERVFAIL. On means: if resolving
  yourself fails for a query, the upstream servers answer that query. While the test
  query (see below) fails, JustDNS asks the upstreams first.

The upstream list below is kept. With fallback off it is not asked, with fallback on it
serves as a reserve.

Every 30 seconds JustDNS sends a test query with a random name to the root servers, with
fallback on or off. A single broken domain does not count as an outage. When the test
query fails twice in a row, the **System & diagnostics** page ([guide](system-logs.md)) shows a problem
"recursive resolution failing", when it works again, "recursive resolution recovered".
While everything works, nothing shows up there.

In the query log, recursively answered queries carry the tag **recursive**. The details
of such an entry say "Resolved by JustDNS itself from the root servers", and the
**Resolver** filter offers **Recursive (root servers)**. Repeated queries for the same
name come from the cache and show **Cache** instead.

On the overview, the **Resolver response times** card shows **Recursive (root servers)**
at the top while the mode is on. Upstreams that answered in the last 24 hours appear
below it with a note: those answers came before switching to recursive, or from falling
back. They drop out once they are older than 24 hours.

## Local names stay local

Names without a dot (such as `nas`) and names in local or reserved zones are never sent
to the root servers. With fallback off, JustDNS answers them at once itself (NXDOMAIN, an
empty answer for names without a dot); with fallback on, the upstreams answer them (your
router, for example). `localhost` always answers `127.0.0.1` and `::1`. Among others, this covers
`.local`, `.lan`, `.home`, `.internal`, `home.arpa`, `fritz.box`, `localhost`, `.test`,
`.invalid` and the reverse zones of private networks (such as `168.192.in-addr.arpa` or
`100.64.0.0/10`).

To resolve such names without fallback, for example the devices your router knows, set up
[conditional forwarding](conditional-forwarding.md) or add them in
[JustZone](justzone.md). Both apply before recursive resolution.

## What stays the same

- **Filters, lists, policies, schedules and rewrites** act before resolution and do not
  change.
- **Conditional forwarding** still goes to your own DNS servers, for example for your
  Tailscale zone.
- **CNAME uncloaking** and **response IP filtering** check the finished answer as before.
- **High availability**: the setting is distributed to the nodes like all others. Every
  node then needs outgoing port 53, otherwise turn on the fallback.

## DNSSEC

When [DNSSEC validation](dnssec.md) is on, JustDNS checks the signatures itself in
recursive mode, starting from the built-in root trust anchor. An upstream verdict is only
taken over for queries the upstreams answer as fallback. An answer with an invalid
signature is refused as **Bogus** with SERVFAIL, as usual, a negative one too. Such a
verdict does not trigger the fallback.

---

## For the technically curious

- Resolution uses the recursor from hickory-dns with built-in root hints (a to m).
  **IPv4 roots** are always used. **IPv6 roots** are added when the container has a
  global IPv6 route when JustDNS starts. Without one, JustDNS does not ask
  any name servers over IPv6 either, so no timeouts pile up.
- Name servers in private and reserved networks are never asked.
- **QNAME minimisation** is on: each name server learns only as much of the name as it
  needs for its answer.
- **0x20** is on: the upper and lower case of each question is random, which makes forged
  answers easier to spot. Servers that do not echo the case are asked over TCP.
- The recursor keeps only a small cache of its own (name servers and answers, at most
  1 hour, negative ones 15 minutes). The normal
  JustDNS cache sits in front of it, so memory use barely grows. Saving settings does not
  empty this cache.
- At most 128 recursive lookups run at the same time, further ones wait up to 1 second,
  then fail (SERVFAIL, or the upstreams with fallback on). At most 16 run at once per
  domain. This slows down floods of random subdomains without one domain blocking all
  others. Names with more than 40 labels are not resolved recursively.
- With fallback on, the DNSSEC checks of each upstream apply to the queries it answers.
  Pick validating upstreams for that.
- Without fallback a recursive lookup gets at most 10 seconds, so one dead name server
  does not end in SERVFAIL right away. With fallback it gets 4 seconds, then the upstreams
  take over. Add up to 1 second waiting for a free slot. The whole query gets at most
  12 seconds, 9 seconds with fallback.
- The **Selection mode** setting (expert mode) does not apply in recursive mode: resolving
  yourself comes first and the upstreams follow in order. While the test query fails, the
  order is reversed.
- In the query log and reports, recursive answers count like upstream answers. The
  stored resolver name is `recursive`, also in exports and the API.
- On a Docker network behind a firewall, outgoing **UDP and TCP port 53** to any
  destination must be allowed.
