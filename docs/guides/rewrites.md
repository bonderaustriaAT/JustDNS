# DNS rewrites & address objects

*A German version of this guide is in [rewrites.de.md](rewrites.de.md).*

A **rewrite** tells JustDNS to answer a name itself, from a fixed address you choose,
instead of asking the internet. It is how you point your own names at your own
machines — `nas.home` → `192.168.20.5`, `blog.home` → your reverse proxy — so they
work everywhere on your network without editing files on each device. Open the
**DNS rewrites** page.

## Add a rewrite

1. Enter one or more **names** that should share the same answer (e.g. `nas.home`),
   separated by spaces or commas.
2. Enter one or more **IP addresses**, and/or pick one or more
   [address objects](#address-objects-reusable-addresses). IPv4 addresses become
   **A** records, IPv6 become **AAAA**.
3. Click **Save**.

A name is made of labels with ASCII letters, digits and hyphens (no leading or
trailing hyphen, up to 63 characters per label, 253 in total). A single label such
as `router` is fine for short LAN names. Names with umlauts are not converted: enter
their punycode form (`xn--…`).

From now on, anyone on your network who looks up that name gets your address,
answered instantly by JustDNS.

- A rewrite can be switched **off** without deleting it — it stays in the list but is
  no longer answered locally.
- You can **rename** a rewrite or change its addresses at any time.

## Address objects (reusable addresses)

If the same address is used by many names — say your reverse proxy at
`192.168.20.9` serves ten hostnames — you don't want to type that address ten times.
An **address object** gives the address a name of its own:

1. Under **Address objects**, create one, e.g. `reverse-proxy` = `192.168.20.9`. An
   object's name is a single label (letters, digits, hyphens, no dots); it may hold
   several IPv4 and IPv6 addresses.
2. When adding a rewrite, point it at the **object** instead of typing the address.
3. Change the object's address once, and **every rewrite that uses it updates
   automatically**.

An address object that is still used by a rewrite cannot be deleted — JustDNS tells
you which rewrite still points at it, so you never leave a rewrite dangling.

## Linking a certificate

When you add or edit a rewrite, pick under **Certificate** which certificate belongs to the
service behind the name:

- **No certificate** (default).
- **An existing one**: stored certificates and those from [JustACME](justacme.md). The ones
  that match the name come first, also through a wildcard like `*.example.com`. If one does
  not match, the dialog says so.
- **Request a new certificate**: adds a certificate for the names in JustACME and fetches it
  right away via DNS-01. If an existing JustACME certificate already covers the names, it is
  reused. The option is there only when JustACME is on, a DNS provider with an API token is
  set up and you are an admin. With several providers you pick one.

Public CAs only issue for real domains. Names like `nas.home.lan`, `nas.fritz.box` or `router.home.arpa`
therefore get no new certificate. The usual way is a name under your own domain, such as
`nas.example.com`, which the rewrite points at the internal address on your LAN.

Editors and admins see the picker and the lock. In the list a lock shows the state: green
valid, yellow expires within 30 days, still being requested or does not cover the name, red
expired, failed or gone.

The certificate does not change the DNS answer. JustDNS keeps it current, but it does not
reach the target device by itself. A linked certificate cannot be deleted under
[Certificates](certificates.md) or in JustACME while a rewrite points at it.

In a [cluster](high-availability.md) the link applies on every node. A node on an older version
does not show it, but passes it on unchanged when syncing.

## Good to know

- Rewrites and address objects are part of your [backup](backup.md).
- A rewrite answers the exact name (and is a local answer, so it is fast and never
  leaves your network).
- A rewrite wins over every block: block lists, services, schedules, phishing
  protection and the troubleshooting pause never touch it.
- For wildcards, TTL per entry or CNAME there is the [JustZone](justzone.md) module. A
  rewrite comes before every zone, so it also works as an exception below a wildcard.

---

## For the technically curious

Rewrites run **first** in the query pipeline — before Safe Search, before filtering,
before the cache. A matching rewrite is answered locally and the query never goes
upstream. Because it runs before filtering, a rewrite is global by design: it is the
same for every client (there is no per-client rewrite). A rewrite matches the **exact**
name; it does not wildcard subdomains the way block/allow entries do. The rewrite owns
the name for every record type: an `A` query gets the IPv4 addresses, an `AAAA` query
the IPv6 ones (only while IPv6 is enabled), and any other type, or a family with no
address, gets an empty answer (NOERROR without records) instead of going upstream.

Address objects are resolved into each rewrite's concrete address set whenever the
live table is rebuilt (on every change to a rewrite or an object), so editing an
object fans out to every referencing rewrite with no duplication. A rewrite answers
with its own addresses plus those of every object it references. The reference is
validated on save, you cannot point a rewrite at an object that doesn't exist, and
you cannot delete an object a rewrite still references.
Everything persists in `rewrites.json` on the `/data` volume.
