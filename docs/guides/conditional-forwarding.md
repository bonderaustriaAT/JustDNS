# Conditional forwarding

*A German version of this guide is in [conditional-forwarding.de.md](conditional-forwarding.de.md).*

With conditional forwarding, JustDNS sends queries for chosen zones to a DNS server of
your own instead of the normal upstreams. Typical cases:

- **Local device names:** `nas.fritz.box`, `printer.home.arpa` or `*.lan` to the router,
  so device names on your network resolve.
- **Reverse lookups:** PTR queries for your LAN (e.g. `192.168.20.0/24`) to the router.
  JustDNS then shows names instead of bare IP addresses in the log.
- **Company, VPN, Active Directory:** an internal domain to the company DNS.
- **Other DNS services:** e.g. `ts.net` to Tailscale (`100.100.100.100`).

## Switching it on

The module is off by default. Turn it on under **Modules → Overview** on the
**Conditional Forwarding** card. A **Conditional Forwarding** page then appears in the
menu under *Rules*. The first time you open it, a short three-step guide explains how a
rule works. With **Don't show again** it stays away, even if you cancel it; **Guide** at
the top of the page brings it back.

## Creating a rule

Click **+ New rule**. In the form you set:

- **Template:** *No template* by default. A template (FRITZ!Box, OPNsense/pfSense,
  UniFi, Tailscale, Active Directory, generic router) fills in the form; the preview shows
  which rules will be created. The FRITZ!Box template creates two rules, one for
  `fritz.box` and one for the reverse lookups of its network.
- **Type:** *Domain* or *Network (reverse)*.
  - A **domain** covers itself and all subdomains. Names with umlauts are stored as
    punycode.
  - A **network** is given as CIDR (`192.168.20.0/24` or an IPv6 prefix). JustDNS derives
    the reverse zones itself, also for boundaries that are not a whole octet (a `/20`
    gives 16 zones). IPv4 networks must be at least `/8`, IPv6 prefixes at least `/16`.
- **Target servers:** one to four servers, tried in order. For each you pick **DNS**
  (address, optionally with port), **DoT** or **DoH**; DoT and DoH need the server's TLS
  name, DoH optionally a path (default `/dns-query`). Each server gets at most 2 seconds;
  if none has answered after 4 seconds in total, the client gets SERVFAIL.
- **Applies to:** leave empty for all clients, or limit it to certain devices and groups
  (e.g. only the work laptop asks the company DNS).
- **Filter:** on (default) means blocklists, phishing protection and schedules still
  apply; only the target server is different. Off means the query goes straight to the
  target and is never blocked. Either way it is logged.
- **Validate DNSSEC:** off by default, because private zones are usually not signed and the
  check would otherwise treat them as failures. Turn it on only for signed zones.
- **Names in the log** (networks only): on (default) uses this rule to look up names for the
  client addresses in the log, see below.

## Which rule wins

1. The **most specific zone** wins: a rule for `nas.fritz.box` beats one for `fritz.box`.
2. For the same zone, the **most specific scope** wins: device before group before all
   clients. The order in the list does not matter.
3. **DNS rewrites** always come first.

## Testing

**Test** is available in the table and in the form, there also for a rule you have not
saved yet. In the dialog you enter an example name (prefilled with the zone) and
optionally the record type. The result shows whether it works, through which server and
how fast, the records found with their TTL, the response code and whether DNSSEC was
checked, plus for each target server whether it answers. If a matching reverse rule
exists, the name for the address is shown too. Anyone who can see the page may test,
viewers included; testing is limited to 10 tests per minute.

## Names in the log

When a network rule has **Names in the log** on, JustDNS looks up the names of client
addresses in that network in the background. The log then shows the name as a green pill
after the IP, with a small **PTR** marker. Devices you have named yourself keep their name.
Only private addresses are looked up; names are cached (5 minutes to 24 hours, names not
found for 10 minutes) and never stored permanently.

The names also show in the overview under **Busiest clients**. Rules that provide names
carry the **Names** tag in the list.

When you create a domain rule (such as `lan` or `fritz.box`) that points to a server in your
own network, the editor offers **Also fetch device names**. Switched on, saving also creates
a network rule for that server's /24 network, with the same server and **Names in the
log**. When a network rule already covers it, the switch is not shown. You can adjust the
network in the new rule afterwards.

Forwarded queries carry the **Forwarded · name** tag in the log. The decision trace names
the rule and the server.

## Roles and cluster

Admins and editors edit rules, viewers can only see them. In a cluster the rules apply to
every node: you maintain them on the main node, the followers take them over and are
read-only on this page. Older nodes during an update pass the rules on unchanged.

## For the technically curious

- The rules live in the configuration (`forwarding.rules`), the module switch under
  `modules.conditionalForwarding.enabled`. Saving the normal settings never changes the
  rules; only the dedicated endpoints under `/api/forwarding` do.
- Forwarded answers are cached per rule. A rule that applies to one device therefore never
  serves its answer to another device, and an edited rule uses its new servers at once.
- The query log shows the resolver as `forward:<rule name>`. The log format itself did not
  change, so a rollback stays possible.
