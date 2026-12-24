# Import from Pi-hole and AdGuard Home

*A German version of this guide is in [uebernahme.de.md](uebernahme.de.md).*

Moving from Pi-hole or AdGuard Home to JustDNS should not mean typing your lists, rules and
device names a second time. The import reads the old install and creates whatever JustDNS can
express. It **only adds**: existing subscriptions, rules and devices stay untouched, duplicates
are skipped and only counted. Nothing is replaced and nothing is deleted.

## No accounts, no passwords

Users, passwords, sessions and API tokens of the source are **never** taken over. Your JustDNS
login stays the one you created yourself.

The credentials you enter to reach Pi-hole or AdGuard are used for that single run only. They
go into no setting, no backup, no report and no log. A later run asks for them again. Pi-hole's
`setupVars.conf` is never read, because it holds the web password.

## When to use it

- On the first start of JustDNS: next to **Set up fresh** and **Restore a backup**, the setup
  wizard also offers **Import from Pi-hole or AdGuard**.
- Any time later: **Settings → Import**. Administrators only, and in a cluster only on the
  managing node.

Both ways walk the same three steps: **Source**, **Preview**, **Done**.

## Step 1: Source

There are two ways in.

**Connect live.** You give the address of the running source, e.g. `http://192.168.1.2` or
`http://pi.hole:3000`, plus the password. AdGuard Home also needs the user name of its web
interface; for Pi-hole that field stays empty. The kind of source is detected, or you pick it.
**Check source** reports kind and version without reading or writing anything. Only that exact
address is contacted, no redirect is followed. If the address starts with `http://`, the user
name and password travel the network in the clear; on your own network that is usually
acceptable, across someone else's use `https://` or upload the source's file instead. The
interface says so as soon as you type an `http://` address.

**Upload a file.** Pi-hole v5 has no usable interface, but it has a Teleporter archive under
**Settings → Teleporter**. A directly uploaded `gravity.db` works as well. From AdGuard Home,
the `AdGuardHome.yaml` fits. A file may be up to 64 MB.

## Step 2: Preview

The preview reads the source and writes nothing. Each area carries three figures:

| Figure | Meaning |
|---|---|
| **new** | not in this JustDNS instance yet, would be created |
| **duplicate** | already there, skipped |
| **rejected** | JustDNS cannot express it, the reason is listed below |

Each area has a checkbox. Whatever you uncheck is not written.

Below that come the items not taken over, grouped by reason with examples, and the areas that
are only counted. Both are listed in full in the report.

## Step 3: Done

After the import the same layout shows **created**, **duplicate** and **failed**. **Download
report** hands you a text file with every figure and every item not taken over; it contains no
credentials. Reports are kept for one hour only, so download it right away.

If a run stops early, that is said plainly, together with the number of entries already
created. Those stay. Running the same source again creates only what is missing, because
anything already there then counts as a duplicate.

## What comes over

| From the source | Becomes in JustDNS |
|---|---|
| Pi-hole `adlist`, AdGuard `filters` | blocklist subscriptions, disabled ones stay disabled |
| Pi-hole exact deny, AdGuard block lines | block rules, entries disabled in the source stay disabled |
| Pi-hole exact allow, AdGuard `@@` lines | allow rules, entries disabled in the source stay disabled |
| the allow entry `shop.example.com` | an allow for `shop.example.com` **and every subdomain** |
| `*.example.com` | `example.com`, since JustDNS matches subdomains by suffix anyway |
| Pi-hole wildcard written as the regex `(\.\|^)name\.tld$` | a plain domain |
| Pi-hole `client`, named AdGuard `clients` | devices, with the IP or CIDR as target |

In Pi-hole the device name sits in the comment, not in the `name` field; that one is the
resolved hostname and often empty. Devices without a name are not created, they are listed.

**An imported allow entry reaches further in JustDNS than in the source.** JustDNS matches by
suffix, so an exact entry covers every subdomain as well. In Pi-hole and AdGuard Home an exact
allow covers only the name itself. `shop.example.com` therefore also allows
`ads.shop.example.com`. For block rules that is what you want; for allow entries it is a
widening, so the preview says so explicitly and it is worth walking through the imported allow
entries afterwards.

An entry the source keeps switched off arrives switched off: it sits in your list and does not
apply until you switch it on. The preview already says per area how many those are, and so does
the report.

## What is explicitly not taken over

Some of it lands in the report, with a count and the names, so you know what to add by hand.
What is reported depends on where it was read from: not every source hands over every area.

| Area | Pi-hole v6 (API) | Pi-hole v5 (Teleporter) | Pi-hole v5 (`gravity.db`) | AdGuard (API) | AdGuard (`.yaml`) | Where you add it |
|---|---|---|---|---|---|---|
| Groups | names | names | names | no | no | [Policies](policies.md) |
| DNS rewrites and CNAME | names | names | no | names | names | [DNS rewrites](rewrites.md) |
| Local A records | names | names | no | no | no | [JustZone](justzone.md) |
| Resolvers | count only | no | no | no | no | [Settings](settings.md) |
| Reverse servers | count only | no | no | no | no | [Settings](settings.md) |
| Accounts of the source | no | no | no | no | count only | [Users & roles](users-roles-mfa.md) |

"Names" means the report lists the items one by one, up to 50 per area. "Count only" means the
report says how many there are. "No" means the source does not hand that area over on this
path, and the area does not appear in the report at all.

These areas are never read, and therefore never reported:

| Area | Why | Where you add it |
|---|---|---|
| Users, passwords, tokens | never taken over and never read | [Users & roles](users-roles-mfa.md) |
| DoH/DoT, Safe Search, block mode, cache | settings of this instance | [Settings](settings.md) |
| DHCP server | optionally via [JustDHCP](dhcp.md) (beta module), otherwise in your router | [JustDHCP](dhcp.md) or router |
| Statistics and query log | belong to the old instance | nothing |

These individual items are in the report line by line, each with its reason:

| Item | Why | Where you add it |
|---|---|---|
| Free-form regex rules | JustDNS filters without a regex engine | rebuild as a domain in [Lists](lists.md) |
| Rules with narrowing options (`$dnstype=`, `$client=`) | cannot be expressed | a device or a list, case by case |
| Devices known by MAC address or ClientID only | JustDNS addresses by IP or CIDR | [Devices](devices.md) with a fixed IP |
| Devices without a name | a device needs a name | [Devices](devices.md) |
| Devices with several addresses in the source | a device in JustDNS has exactly one address | one [device](devices.md) per address |
| AdGuard cosmetic rules (`##`, `#%#`, `#@#`) | they hide parts of a page and have nothing to do with name resolution | nothing, an ad blocker in the browser |
| Subscription addresses pointing at the node itself or into your own network | are not fetched | add the subscription by hand in [Lists](lists.md) |

## Adding the rest by hand

The report is your worklist. Work through it top to bottom:

1. **Regex lines**: check which ones you actually need. Usually it is a domain with its
   subdomains, and that goes in as a plain block rule, JustDNS matches subdomains by itself.
2. **Rewrites and local records**: name and target are in the report. Single names become a
   [DNS rewrite](rewrites.md), a whole zone with a wildcard belongs in [JustZone](justzone.md).
3. **Groups**: the names are in the report. In JustDNS you rebuild them as
   [policies per device or group](policies.md).
4. **Devices by MAC or without a name**: give the device a fixed address in your router, then
   add it under [Devices](devices.md).
5. **Settings of the old instance**: resolvers and block behaviour are set once under
   [Settings](settings.md).

## When it does not work

The message says what went wrong and tells three cases apart:

| Message | What happened | What you do |
|---|---|---|
| Login at the source was refused | The source answered and refused the password | Check the password, and the user name for AdGuard Home |
| Source cannot be reached | Nobody answered, or the connection broke | Check address, port and firewall |
| The source's certificate is not accepted | `https://` against a certificate of its own, as Pi-hole and AdGuard often carry on a home network | Use `http://`, or upload the source's file instead |
| `/api/domains` answered with HTTP 500 | The login worked, a single request did not | Path and status name the endpoint, so look at the source's log |

## Running it twice

Running the same import again does no harm. Anything already there counts as a duplicate and is
skipped. That is also the way to go when you added something in the old install afterwards, or
when a run stopped early.
