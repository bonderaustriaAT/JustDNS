# High availability (node mesh)

*A German version of this guide is in [high-availability.de.md](high-availability.de.md).*

A single JustDNS is a single point of failure: when it reboots, updates or
crashes, name resolution on your network stops. High availability lets you run
**up to eight JustDNS nodes** that stay in sync, so any one of them can answer on
its own and you can take one down without the network noticing.

A cluster normally runs with a **main node**. You pick it once on the High
availability page (**Make main node**), and from then on you manage everything
there: every change made on the main node flows to all the others. The other nodes
are **read-only followers**. They answer DNS, open their dashboard and stay in sync,
but refuse changes; only their High availability page stays usable, so you can
repair the cluster or take over from a follower. As long as no main node is
designated, every node is writable and changes merge in both directions (see
[Managing the whole cluster from one node](#managing-the-whole-cluster-from-one-node)).
JustDNS keeps the configurations in sync and shows you each node's health; it does
**not** switch traffic over for you (see
[Why there is no automatic failover](#why-there-is-no-automatic-failover)).

The nodes form a **full mesh**: every node syncs directly with every other, so one
node going down never interrupts the sync among the rest, and a node coming back
catches up automatically. You only ever connect a new node to **one** existing node
by hand — it discovers and meshes with the others itself.

The feature is **off by default**. Nothing syncs, and the node-to-node endpoint
stays closed, until you turn it on and join the nodes yourself.

## What gets synced

Everything you set in the dashboard:

- **Settings**: all server settings (resolvers, DNSSEC, speed profile, the
  automatic backup target, …).
- **Lists** — your allow and block entries, and your feed subscriptions.
- **Rewrites** — DNS rewrites and the reusable address objects they reference.
- **Devices and groups** — named clients, their groups and per-scope policies.
- **Schedules** — the recurring time windows.
- **Certificates** — the whole [certificate store](certificates.md), **including the
  private keys**, so a certificate you add, upload or renew on one node is present on
  all of them (its key travels only over this authenticated node-to-node sync, never
  to a client). The module web server's certificate selection rides along; the DoT/DoH
  selections stay node-local, since each node serves its own hostname.
- **JustConnect**: folders, connections, rights, trusted host keys and the stored SSH
  keys and passwords, so a connection works the same from every node. Keys and
  passwords travel only over the encrypted node-to-node sync and are sealed again with
  each node's own key on disk. Open SSH sessions are not moved: a session runs on the
  node you are signed in to.
- **JustACME**: DNS providers with their tokens, certificates, account and account keys.
  Only the primary orders and renews (without a primary no node does); the certificates reach the other nodes through the
  certificate store.
- **Dashboard over HTTPS**: switch, certificate and HTTP redirect apply on every node, set
  on the main node. The redirect only applies on a node once it has been opened over HTTPS
  there.
- **Users and logins** — every account with its role, password and second factor
  (TOTP secret and recovery codes). The same logins, enforced MFA included, apply on
  every node. With a main node, accounts follow the main node: change a password or
  MFA there (a follower refuses account changes, since the next sync would undo
  them). Signing in on a follower works as usual, and a recovery code used on a
  follower stays used on every node. Without a main node, confirmed MFA is treated as
  sticky: once a node has it for an account, the sync keeps it and spreads it to the
  others, so a stray older copy can never silently switch two-factor off. The
  trade-off is deliberate: **in a cluster without a main node, to remove MFA from an
  account, clear it on each node**, or a node that still has it will re-add it on the
  next sync.

- **Query log / statistics history** — each node also pulls the **other nodes'
  query-log entries**, so the *Query log* explorer on any node shows the whole
  cluster's traffic over the retention window, and the lifetime statistics do not
  reset to zero after you fail over to another node. Only the explorer and the
  running totals union; the live dashboard (the recent ring, today's activity,
  per-device and per-resolver views) stays this node's own. Each log row carries a
  small **node badge** showing which node it came from. How far back this reaches
  is the **log retention** you set under *Settings → Query log* (seven days by
  default): that window now both prunes the local log and bounds what is synced.

- **Protection pause** — when you temporarily turn protection off (the
  troubleshooting pause on the dashboard), it applies to the **whole cluster** until
  the same expiry, not just the node you armed it on. Otherwise a device that uses
  more than one node as its DNS would, after a short while, hit a node that never
  paused and see blocking resume. It stays runtime-only: a full cluster restart
  clears it.

What is **not** synced, on purpose: anything node-local — the node id, this node's
own address and display name, its DoT/DoH **hostname** and certificate selections,
the **module web server IP** (each node is reached at its own), the mesh
membership, **login sessions** (you sign in on each node separately), and
operational state. Turning HA off on one node therefore never switches it off on the
others.

## Setting it up

You set up **each JustDNS instance the normal way first**, each on its own host.
Then, on **every** node:

1. **Open *High availability*** in the sidebar (admin only).
2. **Turn high availability on** (step 1 of the wizard).
3. **Set the shared key** (step 2): a long, random secret (at least 32 characters from
   at least two character classes: uppercase, lowercase, digits, special characters).
   It must be **exactly the same on every node**; it is how they prove themselves to
   each other. You can also pin it with an environment variable (below). Whichever
   way you set it, a node keeps it **encrypted at rest** together with its other
   secrets (see [encryption at rest](secrets-at-rest.md)).
4. **Set this node's own address** (step 3) — the web address the other nodes
   reach it at (e.g. `http://192.168.20.5:8080`). It is prefilled from the address
   you opened the page at. This is advertised across the cluster so newly joining
   nodes can mesh back to this one; without it, this node can pull from others but
   stays invisible to new joiners. **Both `http` and `https` work.** If you have the
   dashboard open over HTTPS, the HTTPS address goes in here and joining still works:
   nodes do not check each other's certificate, because no public root store knows a
   certificate from the JustDNS CA. What protects the sync is not the certificate but
   the shared key every payload is sealed under.
5. **Join the cluster** (step 4) — enter the address of **any one** node already in
   the cluster (e.g. `http://192.168.20.6:8080`). JustDNS checks the connection with
   the shared key and, on success, meshes with that node — then discovers and
   connects to all the others on its own.

The **first** node you set up has no one to join yet; it simply waits at step 4
until another node joins it, then switches to the cluster view by itself.

Once a node is meshed, the page becomes the **cluster list**: this node and every
peer, each with a health dot, address, version and last-sync time, plus the buttons
**Sync now** and **Leave cluster**, and a per-peer **Remove node** (the × on a peer's
card).

Finally, **pick the main node**: on the node you want to manage from, press **Make
main node** on its card. The designation syncs to every node, and the others turn
into read-only followers.

### Removing a node

Removing a peer with the **×**, or pressing **Leave cluster** yourself, asks you to
confirm first and then **tells the remaining nodes**, so the node is dropped across
the whole mesh at once instead of lingering as an unreachable entry that every node
keeps trying to reach. The removed node is told directly too and leaves the cluster;
if it is offline at that moment, it leaves on its next sync once it sees the removal.
The removal is sticky: another node's copy of the membership can no longer bring it
back, and a node that left is never pulled back in on its own.

A node removed by mistake **rejoins by joining again explicitly**, from either side:
on the removed node with **Join**, or by entering its address on a cluster node. Its
data on the other nodes is kept, so it converges cheaply. A node that left also
forgets its old main node, so it can join another cluster cleanly.

**Removing the main node clears the designation**, so the remaining nodes are not left
read-only: they become writable again, and you pick a new main node with **Make main
node**.

A node that is only **temporarily offline** should be left in place: it catches up on
its own when it returns. A node that was down for **more than 30 days** takes the
cluster's state once when it returns, so entries deleted meanwhile do not come back.

### Automatic eviction after 7 days

A peer that has not synced successfully for **7 days** is automatically removed from
the cluster. The evicted node is tombstoned in the roster and all remaining nodes are
notified, just as with a manual removal. Starting from **day 3**, each offline node's
card shows a warning with the remaining days until eviction.

When the evicted node starts up again, it sees its own tombstone and enters the
*detached* state: it clears its peers, roster and foreign data. To rejoin the cluster,
the admin must explicitly join again (via the HA wizard or by entering a seed address).
This prevents a forgotten node from silently reconnecting with stale data.

For a home lab, **two nodes** are the recommended setup: one main node and one
follower give you redundancy without extra complexity.

To add more nodes, open **Add another node** on the cluster list.
It walks you through it and shows a live node count (e.g. *2/8 nodes*): set the new
node up, turn HA on, and then, on the new node, set the **same shared key** (**Show
key** reveals it here for copying once you enter your current password, plus your MFA
code if you use one) and enter **one** seed address of this cluster (the panel offers
this node's address to copy). The new node meshes with all of them automatically, up
to eight nodes in total; past eight, the panel says the cluster is full.

### Who wins when a node joins

Each node was set up separately, so it already has its own settings, its own admin,
perhaps overlapping list entries.

**If the cluster has a main node**, the joining node always takes over the main
node's configuration and accounts, whatever you pick in the join step (the join step
says so). Anything that exists only on the joining node is not kept, so move it to the
main node first if you need it.

**If the cluster has no main node**, you make **one choice** when a node joins: *the
cluster* (the default: this node adopts the cluster's configuration) or *this
instance* (this node's configuration wins). That choice settles **every real
conflict** at once: the same setting, list entry, group, device name, user, and so on.
Anything that exists on **only one** side is always kept, a join is a union, never a
deletion. After the join the nodes converge, and from then on the ordinary rule
applies: **the more recent change wins**. (That is also why re-enrolling MFA on one
node propagates it everywhere: a fresh enrollment is simply the most recent change.)

### Pinning the key with an environment variable

Instead of typing the key into the wizard you can set it on every node:

```
JUSTDNS_SYNC_KEY=<a long random string>
```

When it is set this way the wizard shows the key as managed outside the app and
does not let you change it there. Two more optional variables tune the sync:

```
JUSTDNS_NODE_ID=<stable id>        # auto-generated and persisted if unset
JUSTDNS_SYNC_INTERVAL=30           # seconds between sync cycles (minimum 5)
```

### Security: treat the key like the password database

Now that users are synced, the snapshot a node pulls from its partner carries **every
account, password hash and TOTP secret**, plus the private certificate keys. That
payload travels **encrypted** — each node derives a symmetric key from the shared key
(HKDF-SHA256) and seals every peer response with ChaCha20-Poly1305. A sniffer on the
wire sees only ciphertext, and the shared key itself **never** travels — a node proves
it holds the key by sending a payload that opens under it. This holds even over an open
`http` link on the same network. The shared key is therefore still the crown jewel:
whoever holds it can derive the same key, read and change the snapshot (and so defeat
MFA). So:

- **Use a long, random key** (at least 32 characters from at least two character
  classes: uppercase, lowercase, digits, special characters; the wizard requires it).
  A short or guessable key hands over the credential database.
- **TLS is now optional hardening, not a requirement.** The payload is encrypted either
  way; an HTTPS address for the partner only lays a second layer over it.
- **Revealing the key needs your password.** **Show key** asks for the current
  password (and the MFA code when MFA is on), so a stolen session alone cannot read it.
- **If you suspect the key is compromised:** change the key on every node **and**
  reset every password, since the old key could already have copied the hashes.

> **Mixed versions during an update.** Nodes on different releases keep syncing: an
> older node keeps data it cannot read from a newer one and passes it on unchanged
> instead of deleting it. Update the followers before the main node (**Update cluster**
> under **System & diagnostics** does this for you). Releases from before the encrypted peer sync
> cannot talk to current ones at all; there, sync pauses until every node is updated,
> while resolution keeps running the whole time.

## Managing the whole cluster from one node

The **main node** (the primary) is the normal way to run a cluster. Pick it on the
High availability page with **Make main node** on that node's card. From then on:

- **The main node is where you manage.** Everything you change there syncs out to
  every node.
- **Every other node is a read-only follower.** Its dashboard still opens, so you can
  log in and look around to debug, but it shows a banner pointing at the main node and
  refuses changes, account changes included. (The High availability page itself stays
  usable on a follower, so you can still repair the cluster or take over.)
- **The main node's configuration always wins.** Followers mirror the main node's
  configuration as a whole, so an out-of-date node can never switch a setting off
  cluster-wide.

Without a designated main node, every node is writable and a change on any of them
syncs to the rest by last-writer-wins (the legacy mode). A cluster also falls back to
this mode when the main node is removed, because removing it clears the designation.

Each node also has a handful of settings that *never* sync, because they must differ per
node: its display name, its DoT/DoH hostname, which stored certificate it presents, and
its server address (each node is reached at its own). From the main node's
High availability page you can set these on **any** node: open that node's card,
edit **Node settings**, and save. You can also trigger a one-click update on any node
from there with **Update node** (it backs itself up first, encrypted with the password
you enter), so you never have to log into the other nodes at all.

You can also update the **whole cluster in one go** from the main node. On its
**System & diagnostics** page, **Update cluster** updates every node in a safe order:
each follower one at a time, and the main node **last**. It only moves on to the next node
once the one it just updated is back and serving the **new version** (so the cluster never
has more than one node down at a time), and it updates the main node itself only after every
follower is healthy. Each node pins the **same** version, backs itself up first (encrypted
with the one password you enter), and nothing requires logging into the other nodes.
Before the first node is touched, the main node has the updater on **every** node run a
check (Docker reachable, container found, new image available, enough disk space). If one
node reports a problem, nothing is updated and the reason is shown for that node. If a
node does not come back in time (or its updater rolled it back), the run **stops and the
main node is left untouched**, so you are never left with the whole cluster mid-update:
fix that node and run it again.

If the main node is ever gone, open any surviving node's High availability page and
choose **Take over as main node**. That node becomes the primary and is writable again.
If the old main node is gone for good, remove it from the cluster afterwards. There is
no button to clear the designation without picking a new main node; removing the main
node clears it, and so does the API (`POST /api/ha/primary` with an empty `nodeId`).

## Restarting nodes

On the **High availability** page, the primary can restart multiple nodes at once.
The "Restart nodes" button opens a picker:

- Followers are listed first; the primary is always last.
- Unreachable nodes are greyed out.
- **Sequential** restarts one at a time, waiting for each to respond before moving on.
  **Parallel** restarts all at once (briefly without redundancy).

Individual nodes can also be restarted directly from the **Health** page.

## History, diagnostics and tools

The **High availability** page has the tabs **Nodes**, **History & diagnosis** and
**Tools**. You start the cluster update on the main node under **System & diagnostics**.

**History & diagnosis** starts with a verdict (*All good*, *Attention* or
*Disrupted*) and these check points:

- **Nodes reachable**: every node syncs.
- **Sync on time**: share of successful syncs in the last 24 hours.
- **Same version**: all nodes run the same version.
- **Clock**: clocks differ by less than 5 seconds (otherwise check NTP).
- **Same configuration**: all synced areas have the same checksum.
- **Devices per node**: how many devices asked more than one node in 24 hours. This
  is only a **note** (grey dot), not a finding: devices usually ask the first DNS
  address they have and switch only when it does not answer. Many devices asking
  only one node is normal, even with both nodes configured.

Below are key figures, the sync per node on a 15-minute grid over 24 hours, the
**Devices per node** list, the configuration compared per area, the link to each
node (sync duration, clock) and the cluster events. Uptime, container RAM, disk and
updater per node are on the [Health](health.md) page.

Under **Tools**:

- **Failover drill** takes one node out of DNS for a short time (it answers no
  queries) and then shows how many devices moved to another node. This tells you
  whether your devices really fall back. The drill ends by itself and only starts
  while another node is syncing.
- **Outage alerts** shows whether a webhook reports when the sync with a node fails for
  a longer time, and leads to the settings for it.

### Cluster update

The cluster update lives on the main node under **System & diagnostics** (**Update
cluster**). If a node's updater has to be refreshed by hand once (an old updater from
before v0.56.0, or none at all), the [Health](health.md) page on the main node
shows that for every node, with the command to copy. Run the command over SSH on that node's host; the note goes away
once the new updater runs. The main node updates one follower after the other and
itself last. While a node restarts, its row shows how long the main node still waits
(at most 15 minutes). The run stops early, with the main node unchanged, when:

- the check before the update finds a problem on a node. At that point no node has
  been touched; the reason is shown on the node's row.

- the updater on that node reports that the update failed or was rolled back. The
  reason is shown; the details are in `docker logs justdns-updater` on that node.
- the node does not report back on the new version within 15 minutes. With an
  older updater on **macvlan** this is usually a new IP after the restart. A current
  updater keeps the IP and MAC address of the container, also without a fixed
  `ipv4_address`, so it does not happen there.

If the node is updated but answers from another address than its cluster address,
the run goes on and the row shows the new address. Fix the address (fixed
`ipv4_address` or the new address in the cluster), otherwise the sync to that node
fails.

## Pointing your clients at both

Because JustDNS does not move traffic for you, your clients should be able to use
**either** node. Two common ways:

- **Two resolvers.** Hand out both JustDNS IPs by DHCP (or in each device's
  network settings). The operating system falls back to the second resolver when the
  first does not answer. Simple, and it works everywhere. Until then most devices
  only ask the first one; **Tools > Failover drill** shows whether the switch works.
- **A shared virtual IP.** Run something like `keepalived` in front of the pair so
  one floating IP always points at a live node. More moving parts, but clients only
  ever see one address.

**Encrypted DNS (DoT/DoH) with two nodes.** Give each node its own hostname, for
example `dns1.home.example` and `dns2.home.example`. Certificates sync across the
cluster, the hostname and certificate choice stay per node. Browsers take only one DoH
URL and do not fall back; how to get a real fallback on Windows 11 is in
[Encrypted client DNS](encrypted-dns.md). Do not put DoH behind a reverse proxy.

**Dashboard behind a reverse proxy.** Every node has its own dashboard, so create one
proxy entry per node (`dns1…` → node 1, `dns2…` → node 2). Day to day you manage
almost everything on the main node, settings reach the followers through the sync. The
entry for a follower is there so you can still reach it directly, for example while
the main node is down.

## Why there is no automatic failover

Automatic failover — one node deciding the other is dead and seizing its address —
is where high-availability setups usually go wrong: a brief network blip makes both
nodes think they are alone, both claim the address, and resolution breaks worse than
if nothing had failed over. Doing it safely needs quorum and fencing, which is a lot
of machinery for a home or small-office resolver.

JustDNS deliberately stops at **sync + status**. Keeping both nodes answering, with
your clients already able to reach either, gives you the resilience without the
split-brain risk. The operating-system resolver fallback *is* your failover, and it
is battle-tested.

---

## For the technically curious

**With a main node, the main node is authoritative.** Each sync cycle a follower pulls
the main node's snapshot and mirrors its configuration and ledger wholesale; it never
lets its own or another follower's copy win, and when it syncs with another follower it
keeps what it has. That is what stops an out-of-date node from clearing a setting (a
protection toggle, the privacy module, the main node designation itself) cluster-wide
just by saving something else with a newer stamp. One thing still merges from the
follower side: recovery codes consumed on a follower (when one side's code list is a
strict subset of the other, the smaller list wins). Each node then restores its
own identity fields, so mirroring never renames a node or repoints its certificates.

**Without a main node, the model is last-writer-wins with tombstones.** Each node keeps
a small *ledger* in `/data/ha.json`: for every synced entity (keyed `"<collection>/<id>"`)
it records a content hash, the time its current state was set, and which node set it.
Each sync cycle a node pulls the partner's ledger and collections, and for every key the
later `(timestamp, node-id)` wins. A deletion leaves a **tombstone**: a dated marker that
the entity is gone — so "deleted on A" beats "still present on B" instead of B
re-creating it on the next round. Tombstones are pruned after 30 days. A node that comes
back after more than those 30 days restamps its whole ledger to the oldest stamp once,
so every collision on that first merge goes to the cluster and deletions it never saw
are not undone.

**It converges because the merge is symmetric and commutative.** Every node runs the
same pull-and-merge against each of its peers every interval, and the merge is a pure
function over a *total* order of `(timestamp, node-id)` — the node-id breaks a tie
when two clocks read the same millisecond. `merge(A, B)` and `merge(B, A)` yield the
same result, and merging is idempotent, so all nodes settle on the identical
configuration regardless of who merged first or in what order. Because the snapshot
also carries the partner's ledger entries, a change propagates **transitively**: A's
edit reaches C through B even if A and C never spoke, which is why the same engine
works unchanged for two nodes or eight.

**The mesh assembles itself from a gossiped roster.** Alongside the config, each
snapshot carries a *roster* — node-id → address — merged by the same last-writer-wins
(a node is authoritative for its own address). When a node pulls a peer it also
announces its own id and address in the request headers, so even a node that only
ever pulls becomes known. Each cycle a node connects to any roster member it is not
yet meshed with, up to seven peers, so entering **one** seed address is enough for a
new node to find and mesh with the whole cluster. The roster carries **tombstones**
too: removing a node — or a node leaving — marks its roster entry as removed, stamped
at that moment, and that marker wins and gossips the same way, so a live copy on
another node cannot resurrect it and the auto-mesh stops reconnecting. The removing (or
leaving) node also posts the departure to the remaining peers and to the removed node
itself (`/api/ha/depart`), so the removal takes effect at once rather than waiting for
the next pull; a peer unreachable at that instant still learns it from the tombstone
later. A node that left or was removed is marked *detached*: it drops its peers and
roster, stops the auto-mesh, and forgets its old main node designation. Only an
explicit join restamps its own roster entry, which beats the old tombstone and ends the
detached state; the auto-mesh never does this, so a removed node is never pulled back
in by gossip. Unreadable state is never overwritten: a damaged `ha.json` is set aside
as `ha.json.bad-<time>` and HA starts switched off.

**A join is just a one-time timestamp bump.** The "the cluster / this instance"
choice is not a separate mode: the joining node's whole ledger is stamped once — far
back to adopt the cluster, or to now to win — so ordinary last-writer-wins then
settles every genuine collision, while entries unique to any node have no competitor
and simply survive. Auto-discovered peers never restamp; the seed already decided it.
A standalone node that joins with *the cluster* first drops any main node designation
left over from an earlier cluster, so the cluster being joined decides who the main
node is. Once the joining node learns the cluster's main node, the authoritative mirror
above applies and the choice no longer matters.

**MFA is reconciled so a sync can't switch it off.** A user record is resolved as a
whole by last-writer-wins, which — when nodes first began syncing users — could let a
node whose copy carried a later timestamp *without* a second factor strip MFA from
everyone. So in a cluster without a main node, MFA is merged on its own: if either side
has a *confirmed* factor for an account, the merged record keeps it. The pick is
deterministic and symmetric, so the nodes converge on "MFA on" rather than flapping.
The deliberate, fail-safe cost is that removing MFA does not propagate there: clear it
on each node. With a main node, accounts are mirrored from the main node, so removing
MFA on the main node does propagate.

**The query log syncs as an append-only union.** A query event is never edited or
deleted, so there is no conflict to resolve: each node pulls the *other* nodes'
events and adds them to its own durable log. A row carries an **origin** — empty for
a locally answered query, the peer's node id for a pulled one — and a node serves
**only its own** rows, so in a full mesh nothing is re-forwarded and there is no
loop. The pull is incremental: each node keeps a per-peer **watermark** (the newest
`at_ms` it has ingested) and asks only for rows at or after it, re-pulling the
boundary millisecond, which a natural-key dedup absorbs. A background prune deletes
rows past the retention window on every node, so the log stays bounded; the pull is
clamped to the same window, so no node fetches rows it would immediately drop. The
pulled rows feed the durable log and the lifetime totals, never the live hot view —
which is why the dashboard stays node-local while the explorer unions.

**The hash is stable across builds.** It is a 64-bit FNV-1a over each entity's
canonical JSON, not Rust's `DefaultHasher` (whose output can change between builds
and must never be persisted). That is what lets a node tell "unchanged" from "edited"
across restarts and versions.

**Rolling updates pass unknown data through.** A node that receives entries it cannot
read (a collection or list type from a newer release) keeps them aside and hands them
on unchanged in its own snapshots instead of deleting them, so a cluster mid-update
does not lose data written by the newer nodes.

**The peer endpoints authenticate and encrypt with the shared key, not a login.** A
node holds no dashboard session. From the shared key both sides derive the same AEAD
key (HKDF-SHA256). A call carries an `X-Ha-Auth` header holding a sealed, time-stamped
token (node id and own address, encrypted with ChaCha20-Poly1305); that it opens is
itself the proof of authenticity — the key never travels as a token, and a stamp
outside a 60-second window is rejected, which bounds replays. The responses from
`/api/ha/hello`, `/api/ha/snapshot` and `/api/ha/queries` are sealed the same way, so
the payload — certificate keys, password hashes, MFA secrets — never crosses the wire
in clear. Wrong-key attempts are throttled, so the key cannot be guessed at line rate.
The endpoints answer **404** until HA is enabled *and* a key is set, so the
sync surface does not exist on an instance that is not using the feature. An existing
pairing is deliberately **not** required (the key is the guard), or two fresh nodes
could never connect the first time. The management endpoints (enable, set key, reveal
key, connect, sync now, set main node) sit behind the normal admin login.

**The main node is enforced in two places.** The chosen primary's node id rides in the
synced configuration (`cluster.primaryNodeId`) as its own entry with its own stamp
(`primarySetAtMs`), which moves only on an explicit change (making or taking over a
main node, or the clearing when the main node is removed). The newest explicit choice
wins on every node, so an unrelated settings save can neither move nor clear it. On a
follower, the auth guard refuses every write (any request other than GET, HEAD or
OPTIONS) with a 403 that names the main node's URL. Only the `/api/ha` surface is
exempt, so you can repair or take over the cluster from a follower; account changes are
**not** exempt, because the next sync would replace the follower's user store from the
main node and silently undo them. The dashboard mirrors the same rule by turning off
its edit affordances, so you see a read-only view rather than buttons that would fail.
A node with HA off or without any peer is always writable, and so is every node once
the designated main node has been removed (its roster entry is a tombstone), so a
cluster can never be locked out by a main node that no longer exists. Designating an
**unknown** node id is refused for the same reason.

**Remote node management rides the sealed peer channel.** The four per-node fields and the
one-click update are set from the main node over the same key-authed, ChaCha20-Poly1305
channel as the snapshot — the body (including a remote update's backup password) is sealed,
never sent in clear. A node only ever writes its *own* identity fields and runs its *own*
update (the backup is written to its own data dir), so the main node asks rather than
reaches in. Only the node that *is* the current primary will drive remote management of
another node; a follower that is asked to do so refuses, so the "managed from one place"
rule holds for the management actions themselves, not only for ordinary edits. Holding the
shared key is already the cluster's root credential (it unseals every password hash in the
snapshot), so these add no new trust.

**The cluster update is orchestrated, not fired-and-forgotten.** "Update cluster"
runs a small state machine on the main node. It pins one target version for the whole run,
asks every node that needs the update for a check through its updater (`GET
/api/ha/update-check`, sealed like every peer call; the updater answers through
`/data/update/check.json`) and stops before touching anything if one reports a problem.
Nodes or updaters from before this check simply skip it. Then for each follower in turn: triggers that node's own update over the sealed channel
(sending the pinned version), then polls the node's `/api/ha/hello` until it answers with
that exact version — which only happens once the container has been recreated on the new
image and is serving again, so a node that merely restarted on the *old* image (or was
rolled back by its updater) is not mistaken for done. Only when every follower reports the
target version does the main node update itself. While it waits it also reads the
updater report the follower includes in its hello: a fresh `failed` or `rolled_back`
for the pinned version aborts at once instead of after the timeout. And it notes the
version each peer sends with its own sync calls (User-Agent) and the address they come
from: a follower that pulls on the new version for a minute from another IP, while its
cluster address does not answer, counts as updated, with the address it answers from shown as a hint
(typical for macvlan without a fixed IP). Any follower that fails or does not
return within the timeout aborts the run with the main node untouched, so the cluster is
never left with every node mid-update. The run state lives in memory on the main node (it
resets on the main node's own update at the end), which is why the dashboard briefly goes
away as the last step, that is the main node recreating itself.

**The read-only follower is a convenience, not a security boundary between admins.** The
main node answers "where is config edited", not "who may edit it". Because accounts and
roles sync, *any* admin account is a full admin on every node: a follower's read-only
dashboard is for the day-to-day "don't manage here" nudge and to stop accidental edits,
but an admin logged into a follower can at any time press **Take over as main node**, a
deliberate action, and that node becomes writable. So treat an admin login as
cluster-wide and fully privileged wherever it happens; do not rely on "it's only a
follower" to contain a session. The real boundaries are the admin login itself and the
shared HA key, not the primary flag.

**Clock drift matters.** Last-writer-wins and the peer tokens trust the clocks, so keep
every node on NTP. A node-id tiebreak keeps things from flapping when two stamps land on
the exact same millisecond, but a badly wrong clock can still let a stale edit win, the
usual caveat for any LWW system. If two nodes' clocks differ by more than 60 seconds, the
peer refuses the token and the node card shows a clock skew error ("clock skew over 60 s
between this node and the peer; check NTP/time sync on both") instead of an
authentication error.

**Settings merge as one unit.** Without a main node, the whole settings object is a
single ledger entry, so if two *different* settings are changed on two nodes at almost
the same moment, the older overall snapshot loses both. The module web server and the main node
designation travel as entries of their own, so an unrelated settings save cannot flip
them. For a home or small-office cluster that is an acceptable trade; with a main node
the question does not arise, because only the main node edits.

## Changing a node's IP address

The module web server IPv4/IPv6 addresses are tied to the node's network identity.
While a node is part of a cluster, those fields are **read-only** in the UI and
ignored by the API. This prevents accidental address mismatches between nodes.

### Single node (no cluster)

1. Change the IP in Docker / the host system.
2. Open Settings in the JustDNS UI and update Server IPv4 / IPv6.
3. If HA is enabled: update the Advertised URL to match the new address.

### In a cluster

1. On **every** node: leave the cluster (High availability > Leave cluster).
2. On **every** node: change the IP in Docker / the host system.
3. On **every** node: open Settings and update Server IPv4 / IPv6.
4. Rebuild the cluster: enable HA on the first node, then join the others via
   seed URL.
