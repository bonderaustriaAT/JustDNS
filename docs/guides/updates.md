# Updating JustDNS

*A German version of this guide is in [updates.de.md](updates.de.md).*

JustDNS checks for new releases on its own and, when one exists, shows it on the
**System & diagnostics** page with the changelog and an **Update now** button.
One click takes a backup, pulls the new version and restarts the container — no
SSH, no `docker` commands. If the new version does not come up healthy, the updater
rolls back to the previous one by itself.

## Seeing that an update is available

Every instance quietly checks GitHub for the latest release tag every thirty minutes
(no account or token needed, it only reads public tags), and opening the System &
diagnostics page triggers a fresh check too. When a newer version exists:

- A **green banner** appears at the top of the dashboard for admins, with a link
  to the update.
- The **System & diagnostics** page shows an **Update** card with the new version,
  what's new (straight from the changelog), and the **Update now** button.

You can force a fresh check any time with **Check again** on that card. Nothing is
ever downloaded or installed without your click. For an air-gapped install the
background check can be switched off with the `updateChecks` setting (set it to
`false` through the settings API); the dashboard has no switch for it.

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

### After the update

Nothing to do. After a successful update the host keeps exactly two images, the
version you just installed and the one before it, so a manual rollback is always one
step away while older images are cleared automatically. The updater prunes them right
after the update; there is no button to press.

### Rolling back by hand

Each release stamps the data volume with its data format (`/data/.justdns-format`). A
release refuses to start on data written in a newer format than it understands, and
says so in its log, instead of damaging it: update again, or restore the pre-update
backup. Going back further than the release before the current one is not always
possible: releases below v0.48.1 cannot read the HA state file (`ha.json`), and
releases below v0.47 cannot read IP feeds. In a cluster, update the followers before
the main node.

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

The default image comes from the **GitHub Container Registry** (`ghcr.io`), built
by GitHub Actions on each release, so it works anywhere with no login. To self-host
the image, point `JUSTDNS_IMAGE` (and `JUSTDNS_UPDATER_IMAGE`) in `.env` at your own
registry.

---

## For the technically curious

**The process never touches Docker.** Giving the internet-facing DNS/API process
the Docker socket would be a needless risk, and a container cannot recreate itself
or delete its own image anyway. So the web process only ever *reads* GitHub and
*writes* a small request file onto the shared data volume
(`/data/update/request.json`). The isolated updater sidecar watches that file,
runs the pull/recreate and then prunes old images, and writes progress back to
`/data/update/status.json` (phases `pulling`, `recreating`, `done`, `failed` and
`rolled_back`). A heartbeat file (`/data/update/updater.json`) tells the UI the
sidecar is alive and which features it supports, so it can offer one-click vs. the
guided command.

**The new version has to prove it is healthy.** After `docker compose up -d` the
sidecar polls the recreated container for up to 120 seconds
(`JUSTDNS_UPDATE_HEALTH_TIMEOUT`). The image's Docker healthcheck probes
`/api/health`, which answers 503 while a critical background task has stalled, so a
version that starts but does not work counts as unhealthy. A container that turns
unhealthy, exits or never gets healthy in time is replaced by the previous version:
the sidecar restores the old `JUSTDNS_TAG` in `.env`, recreates the service and
reports `rolled_back`. A container without a healthcheck counts as healthy once it has
been running for 15 seconds. The image pull itself is bounded too
(`JUSTDNS_UPDATE_PULL_TIMEOUT`, 600 seconds by default).

**Old images are pruned automatically.** After a successful update the sidecar
keeps exactly the new image and its immediate predecessor and removes anything
older, so the host never accumulates stale images yet a one-step rollback is always
available. There is nothing for the admin to decide or click.

**Only a version crosses the boundary.** The request carries just a release
version string (validated as `vX.Y.Z`, or `vX.Y.Z-rcN` for the beta channel). The
sidecar builds the image name from its own fixed `JUSTDNS_IMAGE` environment variable,
so even a compromised web process cannot make it pull or delete an arbitrary image.
The recreate is a plain `docker compose up -d justdns` with the new tag pinned in
`.env`; the updater keeps running throughout, which is how it can report that the
update finished or was rolled back.

**Source and changelog.** The latest release is the highest version tag from the
GitHub tags API that belongs to this node's channel (Stable ignores `-rcN`
pre-releases, Beta includes them; non-version tags are always ignored); the changelog
shown is the matching section of `CHANGELOG.md` at that tag. Both are public, so this
works out of the box with no token. Override the repository with
`JUSTDNS_UPDATE_REPO` for a fork.

**Only once the build is done.** A new tag is offered only after its image build on
GitHub (workflow `image.yml`: image, updater, upgrade test, Docker Hub) has finished
green and the image is in the registry. While the build runs or after it failed, the
previous version stays the offer. If the GitHub API cannot be reached, only the image
check decides, as before.

**All of it is admin-only and audited.** The `/api/update*` endpoints require the
Admin role; starting an update is recorded in the [audit log](users-roles-mfa.md#the-audit-log-administrators). Pruning
old images is the sidecar's own housekeeping and needs no endpoint.
