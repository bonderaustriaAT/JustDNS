# Block & allow lists

*A German version of this guide is in [lists.de.md](lists.de.md).*

This is where you decide what JustDNS blocks for the whole network by default, and
what it should always let through. Open the **Block/Allow** page.

Everything here sets the **global default** — the baseline every client gets. To make
exceptions for one device or group, see [policies](policies.md).

## The three things on this page

In the sidebar, **Block/Allow** opens into two sub-pages: **Your own lists by URL**
holds *Always allow*, *Always block* and the feeds you add by URL; **Ready-made
lists** holds the catalogue.

### 1. Always allow

Domains on this list are **never** blocked — even if an active block list would block
them. This is how you fix a *false positive*: a site you want that some list catches
by mistake.

- Add a domain (e.g. `my-bank.example`), optionally with a note explaining why.
- An entry automatically covers all subdomains: `example.com` also allows
  `www.example.com`. To allow just one host, enter exactly that host
  (`login.example.com`).
- A name needs at least one dot; a bare name like `nas` is rejected. A name typed
  with umlauts (`bücher.example`) is stored in its ASCII form (punycode,
  `xn--bcher-kva.example`), which is the form queries arrive in, so it matches.

**An allow always wins over a block.** It is the strongest rule in the system.
An allow of your own (global, group, device, schedule) holds against every block
source: block lists and subscriptions, your own rules, blocked services, schedules
and internet pauses, the phishing and NRD block, CNAME uncloaking (an allowed domain
stays open even when its CNAME target is on a list) and the response-IP filter
(threat IPs). It applies exactly in its scope and to all subdomains, so do not allow
whole hosters like `github.io`. Entries from subscribed allow lists only lift block
lists and services, never phishing, NRD, CNAME uncloaking or threat IPs.

The hostnames of your configured upstream servers (DoT/DoH) are automatically
allowed, so a block list (e.g. a DoH block list) cannot accidentally block your
own upstream servers. This automatic allow adjusts itself on every upstream change.

An allow can be entered the way you have it at hand: as a domain, as an Adblock
exception (`@@||example.com^`, also with `$important`), as `||example.com^` or as a
URL (`https://www.example.com/page` allows `www.example.com`). The same goes for
allows on devices, groups and schedules and for allow subscriptions in AdGuard format.
Rules with narrowing options (`$client=`, `$dnstype=`) are skipped, and
`||example.com^$important` without `@@` is a block, not an allow.

Allows that only apply to one device or group show up in the same card under
**Only for single devices or groups**, with the device or group name. Remove them right
there with the ✕. They come from the page analysis via **Only {device}**, from the log, or
from the query log.

### 2. Always block

Your own manual block list — domains you want gone regardless of any subscription.
Same subdomain rule applies (`tracker.example` also blocks `ads.tracker.example`).

#### A switch per entry

Every one of your own entries in **Always allow** and **Always block** has its own
switch. Switch it off and the entry stays put, note and all, but stops working: it no
longer counts towards the active domains and no longer appears in any allow or block
set, as if it were not there. Switch it back on and it takes effect again. That is how
you test whether an entry really is the cause of a problem without losing it. Adding
the same domain again switches a switched-off entry back on.

#### The two numbers on a card

The top right of each card says how many of your own entries are stored: exactly the
rows listed below it. Under the list sits a second number, **allowed in effect** or
**blocked in effect**. That one counts the names that actually come together: your own
entries plus the active lists (for allows, the upstream servers too), each name once.
The two numbers may therefore differ. That is neither an error nor a loss.

#### Entries with no effect

An entry marked **no effect** is one whose spelling JustDNS no longer reads as a
domain, so it does nothing. Such an entry can come from an old backup or from a sync
between nodes. It stays listed so nothing disappears silently. Remove it and add the
name again. On load and on restore, entries that come down to the same name (say
`Example.COM` and `*.example.com`) are also merged into one row; both notes are kept,
and an active entry stays active.

### 3. Custom lists

You can create named lists to group domains by topic, e.g. "Gaming without trackers"
or "Smart TV". Each list is either an allow list or a block list, has a name,
description, colour and optionally an emoji.

**Migration.** On first start after the update your existing entries from *Always
allow* and *Always block* are moved into two pre-created lists ("My Allows" /
"My Blocks"). No entries are lost. A notice appears when you first open the page.

**Creating.** Click **+ New list**, choose a name, type (allow or block), optionally
colour/emoji, and confirm. You can create up to 50 lists with up to 10,000 entries
each.

**Priority.** Entries in an allow list of your own count like *Always allow*, so they
also hold against phishing, NRD, CNAME uncloaking and threat IPs. Allow lists
subscribed by URL only lift block lists and services.

**Adding entries.** In a list's detail view, add domains just like in *Always
allow*/*Always block*. In the query log you can click **Add to list** to assign a
domain directly to a specific list.

**Export and share.** Click **Export** on a list to download it as a `.justlist`
file (JSON). The file contains name, description, author and all entries. Share it
via email, a forum or on GitHub.

**Import.** Click **Import** and choose a `.justlist` file. JustDNS creates a new
list with its entries.

**Subscribe.** Instead of a file you can also supply a URL to a `.justlist` file.
JustDNS downloads the list and refreshes it regularly. Local changes (disabled
entries) are preserved across refreshes.

**Scope.** Custom block lists appear automatically in the policies page: you can
toggle them per device or group, just like subscriptions.

### 4. Subscriptions & the catalogue

A **subscription** is an external block list (a "feed") that JustDNS downloads and
keeps updated — for example the curated
[Hagezi](https://gitlab.com/hagezi/mirror) lists. The **catalogue** offers a
set of ready-to-use feeds (Hagezi, OISD, StevenBlack, Frogeye, URLhaus, Phishing
Army and our own lists); switch one on and JustDNS fetches it at once. None is on
by default. A filter bar narrows the catalogue by category: *Ads*, *Security*,
*Threat IPs*, *Telemetry*, *Bypass* and *Allow*. The newly-registered-domain (NRD)
lists are not in this catalogue; they are switched on the
[phishing protection](phishing.md) page.

Each catalogue entry shows a **false-positive risk** (1 = negligible … 5 = high) so
you can judge how aggressive it is before turning it on. Some entries also carry a
**"Recommended"** badge, the sensible default picks when you would rather not weigh
every entry: currently *Hagezi Normal* for blocking ads/trackers, *Hagezi Threat
Intelligence* for security protection, *JustDNS DACH* for German-language
reach-measurement trackers and *JustDNS Threat-IPs* (see
[Response-IP lists](#response-ip-lists-block-by-answer-address)).

You can also add your own feed by URL under **Your own lists by URL**: a name
(required, blank spaces do not count), the URL (`http://` or `https://`) and its
kind (**Block list**, **Allow** or **IP block list**), then **Subscribe**. JustDNS downloads it right
away. A feed may be a plain list with one domain per line, a hosts file
(`0.0.0.0 ads.example.com tracker.example.com`, every name on the line counts) or
Adblock-style host rules (`||ads.example.com^`). Lines starting with `#` or `!` and
a trailing ` # comment` are ignored.

To change a feed's name, URL or kind after adding it, click the **pencil icon**
next to the feed. A dialog opens with the current values; edit them and click
**Save**. When a feed still carries its URL as the name, the name field starts
empty, so you can see at a glance which field the name belongs in. When the URL
changes, the old cache is cleared and the new URL is fetched right away.

Click **Refresh all lists** to re-download every feed now; otherwise they refresh
every 12 hours. A feed whose download failed is retried on its own after 5, then
15, then every 60 minutes until it works again.

**Test before you commit.** Each catalogue block list and every URL block feed
carries a **Test** button that measures the list against your own
[query log](query-log.md) over the last 24 hours or 7 days, without turning
anything on. It shows how many queries the list would newly block, broken down by
device and by domain, and flags any names you explicitly allow that it would catch,
so you see the effect and the collateral before committing. Allow feeds and IP
block lists have no Test button.

For a list you already subscribe to, the test uses the stored copy and answers at
once, even while a refresh is running. A catalogue list that has never been switched
on has to be downloaded first; that takes a moment, and an unreachable address ends
the test with a message.

## Response-IP lists (block by answer address)

The lists above all match on the **name** being looked up. A **response-IP list**
matches on the **address an answer resolves to** instead. When a resolver returns an
answer, JustDNS checks every IPv4 address in it against the list; on any hit the
**whole answer is refused** and the client gets the same block response as a blocked
name (null IP, else NXDOMAIN). This catches a malicious host even
when its domain is on no block list, and a changing domain that always points at the
same bad address.

- Add one as a subscription of kind **IP block list** and paste the feed URL, exactly
  like a domain feed. Lists hold single IPv4 addresses and CIDR ranges
  (e.g. `203.0.113.0/24`), one per line, with `#` comments.
- The catalogue ships **JustDNS Threat-IPs**, our own list of C2, dropper and malware
  addresses from our honeypot network (Recommended badge, not on by default).
- A hit is counted as **Blocked** in the [query log](query-log.md) with the reason
  `threat-ip`, so you can tell an answer-IP block from a name block.

Response-IP lists are **global** (they apply to every client) and currently cover
**IPv4** answers. An `AAAA` answer is refused too when the same name's `A` answer,
already in the cache, hits the list, so the block is not bypassed over IPv6. A domain on your Always-allow list does **not** override a
response-IP block: the address is the threat.

To stop a single flagged address inside a large shared CDN from taking a major
service offline, JustDNS always exempts the published IPv4 ranges of the big
eyeball networks (Google/YouTube, Cloudflare, Fastly) from response-IP blocking.
This built-in allowlist is always on, needs no setup and is not shown in the list
UI; it only matters while a response-IP list is active. A direct-IP threat is not
in that space and stays blocked, and a malicious **name** fronted by such a CDN is
still caught by the ordinary name block.

## Only configured lists block

JustDNS ships no built-in block list. Only what is on a list configured here gets
blocked: your own block list and enabled subscriptions. Without a list everything
resolves. After setup, turn on a block list under **Ready-made lists** or add your own
by URL.

## Good to know

- Allow and block entries, your subscriptions and which catalogue feeds are on are
  all part of your [backup](backup.md).
- Changes apply live to new lookups.

---

## For the technically curious

**Matching.** Entries are host rules matched by domain suffix: an entry for
`example.com` matches `example.com` and any `*.example.com`, but not `notexample.com`.
Full `*.example.com` wildcard syntax is accepted and treated the same as
`example.com`; partial wildcards like `ads.*.com` are not.

**Resolution order.** At rebuild time your manual allow entries and every enabled
*allow* feed merge into one allow set; your manual block entries and every enabled
*block* feed become block sources. The [policy engine](policies.md) then checks allow first (an allow
short-circuits), then block sources in a fixed order. The first matching block source
is what the [query log](query-log.md) names as the reason. A response-IP block runs
**after** the answer comes back (from cache or upstream), so a name that passes the
block check can still have its answer refused on its resolved address.

**Memory.** All block feeds share one compact table: a domain that is on several
feeds is stored once, with a note of which feeds carry it. Blocks still name the
exact feed, and a scope (group, device, schedule) can still switch single feeds on or
off. Each lookup checks all feeds in one pass. When the set of active feeds changes
or a feed is refreshed, the table is rebuilt in the background while the old one
keeps answering.

**Feeds on disk.** Subscriptions are cached under the `/data` volume so the blocker is
populated immediately on startup with no network round-trip; a scheduled refresh (and
the **Refresh all lists** button) re-fetches them. Your list configuration persists
across restarts and image updates.

**Refresh and safety rules.** The first background refresh runs 30 seconds after
start, then every 12 hours; failed feeds get their own retry after 5, 15 and then
every 60 minutes until the next full pass. A download is written to a temporary file
next to the cache and only replaces it when it passes these checks:

- **Empty feed:** a download with no usable rule (an error page, say) is refused
  and the last good copy stays in use.
- **Sharp shrink:** a feed that had more than 1,000 rules and now has fewer than a
  tenth of them is refused the same way.
- **Time limit:** a single download may take at most 120 seconds. There is no size
  limit, even very large lists are read in full.
- **Unchanged feed:** an identical download leaves the cache untouched and causes
  no rebuild.

A refused or failed download marks the feed's row with **Refresh failed** while the
last good copy keeps working. The reason sits right next to it in the row: for an error
response the HTTP status with the URL, otherwise named separately as a timeout, a DNS
error (host not found), a TLS error or a connection error. If the download yielded no rule
at all, the message names the number of lines read.

**Fetch guard (SSRF).** Feed URLs are fetched by the node itself, so JustDNS refuses
targets in the link-local range (including the cloud metadata address
`169.254.169.254` and IPv6 `fe80::/10`), known cloud metadata endpoints, the
unspecified and the broadcast address. A host name is resolved and every address is
checked, again on the addresses actually dialled. Loopback and private LAN addresses
stay allowed, so a self-hosted mirror works. JustDNS follows up to five redirects, and every
target goes through the same check. Each fetch carries a user agent of its own, so CDNs do
not turn the request away with **403**.

**Parsing.** Domain feeds accept bare domains, hosts lines (the address is dropped,
every following name is kept, `localhost`, `localhost.localdomain` and
`broadcasthost` are skipped) and `||domain^` rules. On top of that come the extended
adblock rules, subscribed lists are parsed for them automatically, see
[Extended adblock syntax](extended-syntax.md). Lines with a path, port or partial
wildcard are skipped, so a malformed line never becomes an over-broad rule. IP block lists accept single IPv4 addresses and IPv4 CIDR ranges
(`/0` to `/32`); lines starting with `#`, `;` or `!` are comments.

---

> **Downgrade notice:** Custom Lists are available from the version that introduced
> this feature. Downgrading to an older version removes custom lists from the UI.
> The data remains in `lists.json` and becomes visible again after upgrading back.
