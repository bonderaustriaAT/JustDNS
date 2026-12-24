# Updating JustDNS

*A German version of this guide is in [updates.de.md](updates.de.md).*

JustDNS checks for new releases on its own and, when one exists, shows it on the
**System & diagnostics** page with the changelog and an **Update now** button.
One click takes a backup, pulls the new version and restarts the container — no
SSH, no `docker` commands. If the new version does not come up healthy, the updater
rolls back to the previous one by itself.

This guide describes the Docker route. If JustDNS runs without Docker as a systemd
service, it works the same way for you; what differs underneath is in
[install without Docker](#install-without-docker-systemd).

## Seeing that an update is available

Every instance quietly checks the Docker registry (ghcr.io) for the latest release tag
every thirty minutes (no account or token needed, it only reads public tags; the GitHub
API is only queried for the changelog; see [GitHub request limit](#github-request-limit)),
and opening the System & diagnostics page triggers a fresh check too. When a newer version exists:

- A **green banner** appears at the top of the dashboard for admins, with a link
  to the update.
- The **System & diagnostics** page shows an **Update** card with the new version,
  what's new (straight from the changelog), and the **Update now** button.

You can force a fresh check any time with **Check again** on that card. Nothing is
ever downloaded or installed without your click. For an air-gapped install the
background check can be switched off with the `updateChecks` setting (set it to
`false` through the settings API); the dashboard has no switch for it.

### Changelog language

The changelog on the update page is displayed in the language selected in the UI
(German or English).

### GitHub request limit

The version check itself runs against the Docker registry (ghcr.io) and is not subject
to any rate limit. GitHub is only queried for the changelog and workflow status (at most
one call per check, down from four before). If the GitHub limit is still reached, the
update is still detected and offered, just without the changelog; the card shows
**GitHub request limit reached** with the time when the changelog will be available
again.

If this happens often, give JustDNS a GitHub token: set `JUSTDNS_GITHUB_TOKEN` on the
JustDNS container (a fine-grained token with no permissions is enough, it only reads
public data). With a token the limit is 5000 requests per hour, and unchanged answers
(HTTP 304) do not count at all.

### Update channel

The card also lets you pick the **Update channel** of this node: **Stable** (vetted
releases only, the default for every node) or **Beta** (pre-release builds such as
`v1.2.0-rc1`, for testing). The choice is per node and is kept on the data volume
(`/data/update/channel`); `JUSTDNS_UPDATE_CHANNEL` sets the default when nothing is
stored yet. A beta update needs an updater sidecar recent enough to accept
pre-release versions; the card says so when the sidecar is too old.

## Running a one-click update

Press **Update now**. A dialog opens that:

1. Asks for an **encryption password**, typed twice to catch a typo. The safety
   backup is encrypted with it, so it is never readable in the clear. Keep the
   password: there is no recovery, and without it the backup cannot be restored.
2. **Pre-fills a backup path** on the data volume (e.g.
   `/data/backups/justdns-backup-…`). It must be a new file name directly under
   `/data/backups`, so the backup survives the container being recreated (that is the
   whole point); an existing file is never overwritten. The server writes this
   backup **on its own, before anything else happens**, so the update never depends
   on a download.
3. Optionally offers **Download restore file**, so you also keep a copy of
   your configuration on your own computer. The step is voluntary — feel free to
   skip it on your phone, where a downloaded file is of no use to anyone.

Press **Start update**. JustDNS writes the encrypted safety backup, then the updater
pulls the new image and recreates the container. The card shows the progress
(*downloading → recreating → waiting for restart*); the dashboard briefly
reconnects while the new version comes up, then reports success and reloads into the
new version.

**If the new version does not come up healthy**, the updater puts the previous version
back and recreates the container with it. The card then reports the update as failed,
with a message naming the version it rolled back to. Nothing is lost: the data volume
and the safety backup stay as they were.

In a [high-availability](high-availability.md) cluster with a main node, updates are
managed from the main node: a follower's card says so, and the main node can update
single nodes or the whole cluster in a safe order.

### Big version jumps (tested steps)

An install that sat untouched for a long time does not jump to the newest
release in one go. JustDNS walks an old install up in steps, and those steps are
tested.

The steps are a list in the source
(`crates/justdns-web/src/upgrade-baselines.txt`). From every step, the way to
the next one is proven in CI as long as the old images are still in the
registry: the old version starts, creates accounts, lists, devices and settings,
and the newer version has to find all of it unchanged. From the last entry, the
jump to each new release is proven on top of that, on both architectures.

If your install sits below a step that is itself older than the newest release,
the card shows **Next step: vX.Y.Z** and updates there instead of to the newest
release. The next update appears afterwards, until you have arrived at the top.
With the one-click update every step gets what a normal update gets: an
encrypted backup first, and an automatic fall back to the old version if the new
container does not come up healthy.

The fall back has one boundary worth knowing: since v0.37.0 the configuration,
the accounts and the backups are encrypted. A release older than that cannot read
this data and will not start on it. Coming from an install below v0.37.0, the way
back is therefore not the old container but the backup written before the update.
Above that boundary the fall back works as usual, and the test drives it on every
release.

Per route:

- **One-click update:** the target is the step, and the dialog names it.
- **By hand** (install without the sidecar): the command shown sets the step as
  `JUSTDNS_TAG`, not the newest release. This route has no backup and no
  automatic fall back, so download the restore file first.
- **Cluster:** the oldest node sets the target; nodes already above it are left
  alone. If the nodes are far apart it takes several runs, and between them the
  cluster runs on more than one version.

A step is only ever added, never removed: removing one would take an old
install's tested way up. If a step's image is gone from the registry, the
one-click route cannot get past it; the manual route with a tag that does exist
still works, and a note to us gets the step back.

Two things you may notice along the way: a version only shows up in the update
check once its release run finished green, upgrade test included. If that run
fails, the version stays out, even though the image already exists. And the jumps
are re-run weekly, so a route cannot quietly rot while nobody is looking.

### After the update

Nothing to do. After a successful update the host keeps exactly two images, the
version you just installed and the one before it, so a manual rollback is always one
step away while older images are cleared automatically. The updater prunes them right
after the update and on each of its own starts, there is no button to press.

### Rolling back by hand

Each release stamps the data volume with its data format (`/data/.justdns-format`). A
release refuses to start on data written in a newer format than it understands, and
says so in its log, instead of damaging it: update again, or restore the pre-update
backup. Going back further than the release before the current one is not always
possible: releases below v0.48.1 cannot read the HA state file (`ha.json`), and
releases below v0.47 cannot read IP feeds. In a cluster, update the followers before
the main node.

**Clusters on 0.57.12-rc1, -rc2 or -rc3.** These three beta releases cannot talk to
each other: their peer token bound the path including its query part while the
endpoint only knows its own fixed path, so the nodes answer each other with 401. As
a result the cluster update stops in the pre-update check, and the query log shows
only each node's own queries. The pre-update check runs before anything else, so no
node is touched and the cluster stays as it is. Fixed from 0.57.12-rc4 on.

Here is the way out of a cluster on rc1 to rc3, all of it from the **main node**,
under *Settings > High availability*: every node in the list has an **Update** there,
which updates that one node only and does without the pre-update check. Followers
first, one at a time and each one finished before the next, then the main node
itself. A follower cannot do it: its own update card only points at the main node,
and **Update now** on the main node is the cluster update, the very thing that
stops. Once one node runs rc4 or newer, the cluster update works again, mixed with
older nodes too.

## Installs without the updater (manual fallback)

One-click updates need the official install (see below), which bundles a small
**updater** container. On an install that does not have it, the **Update now**
dialog instead shows the exact command to run on your Docker host, and still lets
you download the restore file first. Updating is then one copy-paste.

## The official install (so one-click updates work)

The one-click update is driven by an **updater sidecar**: a tiny container that
has the Docker socket and recreates the JustDNS container for you. The DNS process
itself never gets the socket. Install with the bundled Compose file:

```sh
# from the deploy/ directory of a checkout, or the files copied to /opt/justdns
cp .env.example .env     # adjust JUSTDNS_IMAGE / JUSTDNS_TAG if needed
docker compose up -d
```

That starts two containers: `justdns` (the resolver and dashboard) and
`justdns-updater` (the sidecar, with no ports and no inbound network). From then
on, updates are one click in the dashboard.

### Any other install: add the updater

The updater does not depend on that Compose file. It works with a Compose stack
under any project name, with `docker run`, Portainer, Unraid and Synology. It
needs the Docker socket and the same data volume as JustDNS:

```sh
docker run -d --name justdns-updater --restart unless-stopped \
  -v /var/run/docker.sock:/var/run/docker.sock \
  -v justdns-data:/data \
  -e JUSTDNS_IMAGE=ghcr.io/bonderaustriaat/justdns \
  -e JUSTDNS_CONTAINER=justdns \
  ghcr.io/bonderaustriaat/justdns-updater:latest
```

On the beta channel use `justdns-updater:beta`. After that the updater keeps itself
current. Replace `justdns-data` with the volume (or host folder) mounted at `/data` in your
JustDNS container, and `justdns` in `JUSTDNS_CONTAINER` with the container's name
(the name, not the ID: the ID changes with every update).
Without `JUSTDNS_CONTAINER` the updater looks for the service `justdns` in its own
Compose project, then for a container named `justdns`, then for the only container
running the JustDNS image. If JustDNS has no data volume at all (anonymous
volumes), start the updater with `--volumes-from justdns` instead of `-v …:/data`.

The default image comes from the **GitHub Container Registry** (`ghcr.io`), built
by GitHub Actions on each release, so it works anywhere with no login. To self-host
the image, point `JUSTDNS_IMAGE` (and `JUSTDNS_UPDATER_IMAGE`) in `.env` at your own
registry.

---

## Refreshing the updater by hand

An updater from before v0.56.0 cannot update itself yet, and an install without an
updater only updates by hand. The **Health** page shows this per node in the
**Updater container** box:

- **Running**: reports regularly and renews itself. Nothing to do.
- **Outdated**: reports, but cannot renew itself. Refresh it once by hand; after that
  it keeps itself current.
- **Not set up**: there never was a heartbeat. Updates work by hand only until an
  updater is added.
- **No heartbeat**: see [Updater not responding](#updater-not-responding).

For **Outdated** and **Not set up** the **Health** page (under **Notes**) and the
**System & diagnostics** page (card **Update**) show the note "Refresh the updater
once" with the matching command to copy. Run it over SSH on that node's host; if
docker needs sudo there (for example Synology), run `sudo -i` first. The note goes away
by itself once the new updater runs (about a minute). JustDNS keeps running meanwhile.

- The command for **Outdated** pulls the current updater image and restarts only the
  updater, using the Compose details attached to the running updater container. A
  pinned updater tag in `.env` is set to `latest`.
- The command for **Not set up** reads name, image and data volume from the running
  JustDNS container and starts `justdns-updater` next to it.

In a cluster **Health** on the main node shows every node with its updater status. On Unraid no updater is suggested, Unraid manages
its containers itself. In an LXC or directly on the host there is no updater container,
so the box is not shown.

### Updater not responding

The updater writes a heartbeat to `/data/update/updater.json` every few seconds. If the
last one is older than 2 minutes, **Health** shows "No heartbeat" with the time of the
last signal. The updater was set up, but no longer runs or cannot reach `/data`.

The page deliberately shows no start command for this, because the container's name
and setup may differ. On the node's host, check:

```sh
docker ps -a --filter name=updater
```

- If the container is `Exited`, start it by the name from the list
  (`docker start <name>`) and look at `docker logs --tail 50 <name>` to see why it
  stopped.
- If it is missing, add it again as described under
  [Any other install: add the updater](#any-other-install-add-the-updater).
- If it runs but the heartbeat stays old, it is not attached to the same data volume as
  JustDNS. Recreate the updater with the same volume for `/data`.

## Install without Docker (systemd)

In an LXC without Docker everything above still applies in spirit, only the
machinery behind it differs. Setting it up is covered in
[LXC without Docker](lxc.md); these are the differences when updating:

- The new version comes from the files attached to a release, not from the
  registry. A tag without a matching archive is therefore never offered.
- Before anything is unpacked, the archive is checked against the checksum list
  published next to it. If it does not match, the updater stops and leaves
  everything untouched.
- Instead of a new container, the updater swaps the program and restarts the
  service through systemd. The previous build stays behind as `justdns.prev`.
- If the service does not come up cleanly, the updater goes back to that build and
  reports `rolled_back` in the interface. Coming up is not judged by "running"
  alone, but by the service not restarting for several seconds.
- Going from the last pre-release to the stable below it does not count as a
  downgrade and is allowed. Real downgrades are refused.

Rolling back by hand works like this:

```sh
systemctl stop justdns
mv /usr/local/bin/justdns.prev /usr/local/bin/justdns
mv /usr/share/justdns/version.prev /usr/share/justdns/version
systemctl start justdns
```

What the updater did is in `/var/lib/justdns/update/updater.log`, and therefore in
the diagnostics bundle as well. The full install output sits next to it in
`/var/lib/justdns-update/install.log`; when an update fails, the updater copies its
last lines into its own log.

An install set up with `JUSTDNS_WITH_UPDATER=no` has no updater. The interface then
only reports new versions; updating works like the first install, so fetch the
archive, check the checksum, run `./install.sh`.

## For the technically curious

**The process never touches Docker.** Giving the internet-facing DNS/API process
the Docker socket would be a needless risk, and a container cannot recreate itself
or delete its own image anyway. So the web process only ever *reads* GitHub and
*writes* a small request file onto the shared data volume
(`/data/update/request.json`). The isolated updater sidecar watches that file,
runs the check, the pull and the container swap, then prunes old images, and writes
progress back to `/data/update/status.json` (phases `checking`, `pulling`,
`recreating`, `done`, `failed` and `rolled_back`). A heartbeat file (`/data/update/updater.json`) tells the UI the
sidecar is alive and which features it supports, so it can offer one-click vs. the
guided command.

**The container is cloned, not rebuilt from a file.** The sidecar reads the running
JustDNS container through the Docker API and creates the new one with the same
settings: environment, volumes and bind mounts (with their real host paths),
ports, restart policy, networks and labels (Compose, Portainer and Unraid labels
included). Only the image changes. Values that came from the old image itself
(its default environment, command, healthcheck and labels) are left out, so the
new image brings its own. The version variables (`APP_VERSION`,
`JUSTDNS_UPDATER_VERSION`) are never carried over, even when a NAS app saved them in
the container; JustDNS reads its version from a file in the image anyway. Anonymous volumes (a `docker run` without `-v`) are
carried over by name, so no data is left behind. Because nothing depends on a
Compose file, a different project name, relative paths in your Compose file or an
install without any Compose file all update the same way. With Compose, the
sidecar still pins the new `JUSTDNS_TAG` in `.env`, so a later `docker compose up`
stays on the new version. The sidecar never goes back to an older version on its
own (`JUSTDNS_UPDATE_ALLOW_DOWNGRADE=1` on the updater allows it).

**Missing ports are added.** The module web server needs 80 and 443, the dashboard over
HTTPS needs 9443. Anyone who installed before those existed does not have them in their
Compose file, and an image update never changes that file. The sidecar therefore adds the
missing ports when it creates the new container and writes them into a
`docker-compose.override.yml` carrying its own marker line, so a later `docker compose up`
keeps them. Your own `docker-compose.yml` is never written, only read. The sidecar rewrites
the override file but keeps every entry already in it: a port you added there yourself
stays. If it holds anything beyond that, such as `environment` or a second service, the
sidecar leaves it alone entirely; the same goes for an override that is not ours. A file
named `compose.yaml`, `compose.yml` or `docker-compose.yaml` is found as well.

**The key volume is added too.** The same goes for `/keys`, the volume holding the key for
the encrypted files. When the compose file does not mention it, Docker mounts an anonymous
volume there, and a `docker compose down && up -d` swaps it for an empty one: the node then
no longer starts. The sidecar therefore writes the mount into the same override file. For
an anonymous volume it first copies the contents into the named volume `justdns-keys`,
overwriting nothing and comparing the result against the original; a bind or a named volume
is only pinned down. The old volume is left where it is. The details, and the manual route,
are in [encryption at rest](secrets-at-rest.md).

**A taken port only costs itself.** If the new container does not start because one of the
ports is already in use on the host, the sidecar tries again without exactly that port and
keeps publishing the others. Another service on 80 or 443 no longer costs you the
dashboard port 9443. The declined port is then listed in `/data/update/ports-declined` and
is not offered again; once the host port is free, remove the line there and recreate the
service.

**Added without a new version.** When a port is missing and free on the host, the sidecar
recreates the container with it while idle, instead of waiting for the next update. It is
the same path as an update: same image, same version, only the ports are added. The new
container has to start and turn healthy, otherwise the old one comes back. While they are
swapped the node does not answer for a few seconds. The port goes into the override file
as well, so a later `docker compose up -d` keeps it.

Each port is tried once. If it fails, the override entry is all that remains and the next
attempt comes with the next update. To turn this off, set
`JUSTDNS_UPDATER_PORTFIX_AUTO=0` on the sidecar; then only the override file is written
and the running container is left alone.

With `network_mode: host`, on macvlan and ipvlan nothing changes: there the container has
an address of its own and there are no ports to publish. If you use none of the modules,
delete the override file and recreate the service.

**The address stays the same on macvlan and ipvlan.** Docker gives a recreated
container a new address on these networks unless it has a fixed `ipv4_address`, and
since Docker 28 also a new random MAC address, which makes neighbours (and the main
node of a cluster) talk to a stale entry. The sidecar therefore writes the current
IP address (IPv4 and IPv6) into the new container's network settings and keeps its
MAC address. From the first update on, that address stays fixed in the container's
settings. A network without a configured subnet cannot take a fixed address;
the check before the update warns about that.

**The new version has to prove it is healthy.** The old container is stopped and
renamed (`<name>-update-old`), not deleted, and the new one starts under the
original name. The sidecar then polls it for up to 180 seconds
(`JUSTDNS_UPDATE_HEALTH_TIMEOUT`). The image's Docker healthcheck probes
`/api/health`, which answers 503 while a critical background task has stalled, so a
version that starts but does not work counts as unhealthy. A container that turns
unhealthy, exits or never gets healthy in time is removed and the old one comes
back under its name, with the same address, and the sidecar reports `rolled_back`.
Only once the new container is healthy is the old one removed. A container without
a healthcheck counts as healthy once it has been running for 15 seconds. The image
pull itself is bounded too (`JUSTDNS_UPDATE_PULL_TIMEOUT`, 600 seconds by default).

**DNS has to answer, not just the web page.** JustDNS asks its own DNS listener
every 10 seconds, over UDP and TCP, with a test name only it answers (no upstream,
no list involved). If the listener stops answering (three misses in a row, two
right after the start), `/api/health` reports `dns` as failing and the container
turns unhealthy, so an update whose DNS does not work is rolled back like any other
unhealthy version. A deliberate pause (failover test) does not count as a miss.

**Upstreams are compared too.** `/api/health` also says whether the DNS upstreams
answer (`"upstream":"ok"`, `"fail"` or `"unknown"`); this is a hint only and never
makes the container unhealthy. When the previous version reached its upstreams, the
sidecar watches the new one for up to 90 more seconds
(`JUSTDNS_UPDATE_UPSTREAM_TIMEOUT`) after it got healthy. Only if the new version
reports `fail` three times and never `ok` is it rolled back, with the reason "DNS
upstreams answer on the previous version but not on the new one". No answer in time
keeps the update. A container that stops or turns unhealthy in this time is rolled
back too. If the internet itself goes down during an update, the previous version
comes back although it is not to blame; the next try works once the line is up. The
comparison only runs when both versions report the field, so it starts with the
update after this one.

**A check runs first.** Before anything is pulled or stopped, the sidecar checks
that the Docker API answers, that it finds the JustDNS container, that it can build
the new container's settings, that the container was not started with `--rm`, and
that the data volume has at least 300 MB free. If anything fails, the update stops
with the reason (phase `failed`) and the running version is not touched. In a
cluster the main node runs this check on every node before the first one is
updated, see [high availability](high-availability.md#managing-the-whole-cluster-from-one-node).

**An interrupted update finishes or rolls back by itself.** The sidecar notes each
step of the swap in its own container (`/var/lib/justdns-updater`). If the sidecar or the host
restarts in the middle, the sidecar picks up from there on its next start: a new
container that is running and healthy is kept, otherwise the old one is restored.

**The updater keeps itself current.** You never update the updater by hand:

- *Updater first.* Before an update to a new version, the sidecar pulls the updater
  image of that version and starts it. The new updater removes the old one, takes
  over its name and runs the update with its own, newest logic.
- *Catching up when idle.* About every ten minutes the sidecar compares its version
  with the running JustDNS container. If JustDNS is newer (updated by hand, with
  Portainer or Watchtower), the updater moves to the same version.

Nothing is pinned in `.env` for this: if a later `docker compose up` puts the updater
back on `:latest`, it catches up again by itself. Every updater image carries its
version, so it never goes back to an older one and never moves below the running
JustDNS. If the updater image cannot be pulled (two minutes at most) or the new one
does not take over within 90 seconds, the current updater stays and does the update
itself. `JUSTDNS_UPDATER_SELFUPDATE=0` turns all of this off,
`JUSTDNS_UPDATER_SYNC_SECS` sets the idle check (600 seconds by default).

**An updater that needs refreshing by hand:** see
[Refreshing the updater by hand](#refreshing-the-updater-by-hand).

**Old images are pruned automatically.** After a successful update and on every start
the sidecar keeps exactly the running JustDNS image and its immediate predecessor, and
the same for the updater image. Everything else goes, untagged images included (such as
an old `:latest` after a new pull). So the host never accumulates stale images, yet a
one-step rollback is always available. An image a container still uses stays. There is
nothing for the admin to decide or click.

**Only a version crosses the boundary.** The request carries just a release
version string (validated as `vX.Y.Z`, or `vX.Y.Z-rcN` for the beta channel). The
sidecar builds the image name from its own fixed `JUSTDNS_IMAGE` environment variable,
so even a compromised web process cannot make it pull or delete an arbitrary image.
The updater keeps running throughout, which is how it can report that the update
finished or was rolled back.

**Source and changelog.** The latest release is the highest version tag from the Docker
registry (ghcr.io) that belongs to this node's channel (Stable ignores `-rcN`
pre-releases, Beta includes them; non-version tags are always ignored). The changelog
is read from `CHANGELOG.md` at that tag (one GitHub API call, only when a new release
is found). Both are public, so this works out of the box with no token. Override the
repository with `JUSTDNS_UPDATE_REPO` for a fork.

**Only once the build is done.** A new tag is offered only after its image build on
GitHub (workflow `image.yml`: image, updater, upgrade test, Docker Hub) has finished
green. While the build runs or after it failed, the previous version stays the offer.
If the GitHub API cannot be reached, what matters is whether the tag exists in the
registry. While the GitHub request limit is reached, only tags whose build is already
known to be green are offered.

**All of it is admin-only and audited.** The `/api/update*` endpoints require the
Admin role; starting an update is recorded in the [audit log](users-roles-mfa.md#the-audit-log-administrators). Pruning
old images is the sidecar's own housekeeping and needs no endpoint.
