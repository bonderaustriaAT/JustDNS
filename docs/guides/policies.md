# Per-device & per-group policies

*A German version of this guide is in [policies.de.md](policies.de.md).*

By default JustDNS filters every device on your network the same way. **Policies**
let you change that: a single device, or a whole **group** of devices, can get its
own rules on top of the global default — stricter for the kids' tablets, looser for
your work laptop.

You manage all of this on the **Devices** page.

## What you can set per device or group

- **Which block lists are on.** Switch any built-in category (shown as *Werbung &
  Tracker* and *Schadsoftware*) or any block-list subscription **on** or **off** just
  for this scope. Subscriptions that are off globally are listed too, so you can
  switch a list on for one scope only. Allow feeds and IP block lists always apply
  to everyone and do not appear here.
- **Which [services](blocked-services.md) are blocked**, with the same three states.
- **Always allow** specific domains — they will never be blocked here, even if a
  list would block them.
- **Always block** specific domains — they are always blocked here, even if nothing
  else would.
- **Watch countries / Watch networks (ASN)**: answers that resolve into one of them
  are flagged in the log and can raise an alert. A marker only, it blocks nothing
  (see [world map](world-map.md)).

An **allow always wins over a block**, everywhere. If a name is on an "always
allow" list, it resolves — full stop.

## How the rules stack (inheritance)

Think of three layers, each building on the one above it:

```
Global default   ← Settings + Lists: applies to everyone
      │  (a group changes only what it wants to)
   Group          ← e.g. "Kids' room"
      │  (a device changes only what it wants to)
   Device         ← e.g. "Living-room tablet"
```

- The **global default** is what you set under [Settings](settings.md) (the Ads and
  Malware switches) and [Lists](lists.md) (your feed subscriptions and manual
  entries).
- A **group** inherits the global default and only changes what differs.
- A **device** inherits its group (or, if it has no group, the global default) and
  only changes what differs.

So you never re-enter everything — you set only the difference at each level. A
device with no group and no rules of its own behaves like the named
[range](devices.md#name-a-whole-range) it sits in, if that range has a group or rules,
and otherwise like the global default.

## Step by step

### Create a group

1. Open the **Devices** page.
2. The **Groups** section sits at the top, above the device list.
3. Type a name (e.g. *Kids' room*) and click **Add group**.

The group starts out identical to the global default. Click **Edit** on it to give
it rules.

### Give a device its own rules

1. On the **Devices** page, open the **Named & seen devices** list, find the device
   and click **Edit**. Only named devices have **Edit**; an unnamed client shows
   **Name** instead (see [Devices](devices.md)), so name it first.
2. **Group** — optionally put the device in a group.
3. **Block lists** — each list shows three buttons:
   - **Inherit** — use whatever the parent scope decided (the label shows whether
     that means on or off).
   - **On** — force this list on here.
   - **Off** — force this list off here.
4. **Services**: the same three buttons per service.
5. **Always allow / Always block**: type domains, one per line.
6. Watch the **Active here** line: it shows the block lists that actually apply once
   everything is folded together.
7. Click **Update**.

### Example: looser rules for one laptop

Your global default blocks ads for everyone, but a work tool keeps breaking on your
laptop. Edit the laptop, set **Ads & trackers → Off**, and add the tool's domain
under **Always allow** for good measure. Every other device still gets ads blocked.

### Example: stricter rules for the kids

Create a *Kids' room* group, turn an extra strict list **On** for it, and add a few
game sites under **Always block**. Assign each child's device to the group. Change
the group once and every device in it follows.

## Good to know

- A device is matched by its **IP address** or by a **range** (see the technical
  note below). The most specific match wins.
- When a device also asks JustDNS over IPv6, it arrives with a different address
  than over IPv4. An entry for `192.168.20.10` then does not cover its IPv6 queries,
  those run under the global default. For allows and rules to hold there too, add a
  range for the IPv6 network (say `2001:db8:1:2::/64`) or hand JustDNS to devices as
  DNS server over IPv4 only.
- Deleting a group does not delete its devices, they only lose the assignment and
  keep their own rules on top of the global default.
- [Schedules](schedules.md) add time-based rules on top of all of this.
- Everything here is included in your [backup](backup.md).
- Changes take effect immediately, for new lookups — there is nothing to restart.

---

## For the technically curious

**How a client is matched.** Each device entry has a *target*: either a single IP
(`192.168.20.10`) or a CIDR range (`192.168.30.0/24`). When a query arrives, JustDNS
looks at the client's source IP and picks the **most specific** matching device by
longest-prefix: an exact IP (a /32 or /128) beats a range, and a narrower range
beats a wider one. If nothing matches, the client gets the global default. A client
seen as an IPv4-mapped IPv6 address (`::ffff:192.168.20.10`) matches the plain IPv4
entry, and the other way round. A device that only carries a name (no group, no
rules) has no policy of its own: it takes the settings of the most specific named
range around it that has a group or rules, else the global default. A device with
its own group or rules uses only those; a surrounding range's group and rules are
not added on top. Allows are the exception: a device with rules of its own but no
group of its own keeps what is allowed for the range, its group or their schedules
active right now. A device with a group of its own inherits no allows, so a range
never loosens a stricter group.
Schedules aimed at a range also reach every device inside it, and a
schedule on one device keeps the group and rules it gets from its range.

**How inheritance is resolved.** Each scope stores only a *delta* against what it
inherits:

- `listsAdded` / `listsDisabled` — list IDs switched on or off relative to the
  parent. A list ID is a block-feed subscription's ID, the built-ins `ads` /
  `malware`, or a service as `svc:<id>`.
- `allow` / `block` — ad-hoc single domains.
- `watchCountries` / `watchAsns`: log markers only, never part of the blocking
  policy.

At rebuild time (on startup and after any change to lists, groups, devices,
schedules, blocked services or the ads/malware switches) JustDNS folds
`global → group → device`, then the schedules open right now, into **one finished
policy per device** plus one global policy. The DNS hot path never walks the
inheritance tree — it does a longest-prefix client lookup and then a normal
allow/block classification against a ready-made policy. That is why per-client
filtering adds no measurable latency.

**Precedence inside a policy.** Within the resolved policy the order is: allow set
first (an allow short-circuits and the name resolves), then block sources in a fixed
order: malware, your own manual block list, blocks from global schedules, group
ad-hoc blocks, blocks from group schedules, device ad-hoc blocks, blocks from device
schedules, your enabled feeds, blocked services, then ads. The first matching source
wins and is what the query log reports as the reason. The allow set is the union of
the global allow list (manual entries plus allow feeds), the group's and the device's
allow entries and those of any open schedule, so an allow at any level beats a block
at any level. An open pause schedule blocks everything that is not allowed.

**Before and after the policy.** A [DNS rewrite](rewrites.md) is answered before the
policy is consulted, for every client, and is never blocked. The troubleshooting
pause lifts every block but leaves rewrites alone. After the answer arrives,
[CNAME uncloaking](settings.md) and [response-IP lists](lists.md#response-ip-lists-block-by-answer-address)
can still refuse it.

**Why the cache is still shared.** Blocking, rewriting and Safe Search all run
*before* the response cache, and the cache only stores genuine upstream answers,
which are client-independent. So two clients with different policies safely share
one cache: the policy decides *whether* a client reaches the cache for a name, not
*what* the cached answer is.

**Persistence.** Groups and device deltas live in `clients.json` on the `/data`
volume, with every new field defaulted, so an older file loads unchanged and a file
written today still loads on an older build. They survive restarts and image
updates, and are part of backup/restore.
