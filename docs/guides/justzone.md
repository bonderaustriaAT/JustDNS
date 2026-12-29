# JustZone

*A German version of this guide is in [justzone.de.md](justzone.de.md).*

JustZone gives you your own zones in the home network, such as `home.example` or `home.arpa`.
JustDNS answers the names in them itself. Unlike a [DNS rewrite](rewrites.md), which knows
exactly one name, a zone can do more:

| What | Example |
|---|---|
| **Wildcard** | `*.home.example` points at the reverse proxy, every subdomain ends up there |
| **TTL per entry** | `nas` with 300 seconds, everything else with the zone default |
| **CNAME** | `cloud.home.example` points at `my.dyndns.org` |
| **Unknown names** | per zone: pass on or answer with NXDOMAIN |

## Turning it on

Switch the module on under **Modules → Overview** on the **JustZone** card. The **JustZone**
page then appears under **Devices**. Only admins can create and change zones, everyone else can
only see them. While the module is off, no zone answers anything.

## Creating a zone

At the top of the page, **Create zone** opens a field for the zone name, for example
`home.example`. The new zone appears as a card below. Every card can be expanded and collapsed.
Its header holds:

- **Default TTL**: applies to every entry without its own TTL. New zones start with 60
  seconds, 0 to 86400 are allowed.
- **pass on / does not exist**: what happens to a name in the zone without an entry. *pass on*
  (default) sends it the normal way through Conditional Forwarding, filters and upstream.
  *does not exist* answers NXDOMAIN without asking upstream.
- the switch for the whole zone and delete.

The name `justdns` and everything below it are reserved for JustHome and JustPort.

## Entries

At the bottom of every zone is the field for a new entry:

- **Name**: relative to the zone. `nas` becomes `nas.home.example`, `@` stands for the zone
  itself, `*` for every subdomain, `*.apps` for every name below `apps.home.example`. The page
  shows the full name below.
- **Target**: one or more IP addresses (IPv4 answers A, IPv6 answers AAAA), plus or instead
  [address objects](rewrites.md) as chips. A single name instead of an IP becomes a CNAME.
- **TTL**: leave empty for the zone default.
- **Pass on**: the chip next to **Answer** turns the entry into an exception. The zone does not
  answer this name, it takes the normal path with Conditional Forwarding, block lists and the
  upstream resolvers. Target and TTL do not apply. Typical case: `*` points at your own server,
  but `mail` should get its public address from upstream.

Each name exists once per zone. A CNAME always stands alone and never on `@`. Loops such as
`a` points at `b`, `b` points at `a` are refused on save, and so are chains of more than 8
steps.

## Which entry answers

1. Your own DNS rewrites and the JustHome and JustPort names always come first. A rewrite
   therefore also works as an exception below a wildcard. When a rewrite hides an entry, the
   zone shows a note.
2. When a name lies in several zones, the longest wins (`lab.home.example` before
   `home.example`). When the inner zone is set to *pass on*, a name without an entry there takes
   the normal path and does not fall back to a wildcard of the outer zone.
3. Inside a zone the exact entry wins over any wildcard, a longer wildcard over a shorter one.
   This holds for **pass on** too: `mail` set to pass on beats `*`, a pass on for `*.cdn` takes
   every name below `cdn` out.
4. `*.home.example` matches subdomains only, not `home.example` itself. Use `@` for that.
   A wildcard also matches names below an existing entry, so `x.nas.home.example` despite `nas`.
5. When the entry lacks the asked type (AAAA for a plain IPv4 address, or TXT), JustDNS answers
   empty with NOERROR (NODATA). The name still belongs to the zone. With IPv6 off in JustDNS,
   AAAA answers stay empty as well.
6. The zone itself and names between the zone and an entry (`apps.home.example` for an entry
   `web.apps`) answer NODATA as well, never NXDOMAIN.

The **Test a name** field at the top shows for any name who answers: a rewrite, which entry of
which zone, which entry passes on, NODATA, NXDOMAIN or the normal path.

## CNAME and filters

When a CNAME points at a name in another zone or at a rewrite, JustDNS answers the whole chain
itself. When the target lies outside, JustDNS asks upstream, honouring Conditional Forwarding
and the cache, but **no block lists and no response IP filter**. Your own entries are trusted.
The row carries the **unfiltered** tag for this. The same holds when the target is a pass on
entry.

In the [query log](query-log.md) the decision trace of such answers names the entry, for
example `JustZone: *.home.example` or `JustZone: cloud.home.example → my.dyndns.org`.

## Address objects

Entries can point at the address objects of the DNS rewrites. Change an object's IPs and every
entry answers with the new addresses at once. Rename an object and the zones follow. An object
a zone still uses cannot be deleted.

## Last used

The table shows when a DNS query last matched each entry. Newly created entries show *never*
until the first query arrives. The timestamp is saved every five minutes and on shutdown and
survives a restart.

## Certificate

Every entry can link a certificate, just like a [DNS rewrite](rewrites.md#linking-a-certificate):
no certificate, an existing one or a new one through JustACME. It is checked against the full
name of the entry, for a `*` entry that is the wildcard. The row shows the state with a lock.

## Cluster and backup

Zones apply on every node of a [cluster](high-availability.md), each zone is synced on its own.
They live in `zones.json` in the data directory (change it with `JUSTDNS_ZONES_PATH`) and are
part of the [backup](backup.md). Restoring an older backup without zones leaves the existing
zones as they are. Nothing to do on update: without the file there are no zones.

In a cluster, update every node first, then switch the module on. Older nodes only pass the
zones along and do not answer them.
Only nodes from this version on know pass on entries. An older node cannot read a zone holding
one, so update every node before the first pass on entry.
