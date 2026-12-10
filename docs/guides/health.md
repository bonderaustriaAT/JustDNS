# Health

*A German version of this guide sits next to it: [health.de.md](health.de.md).*

The **Health** page (in the menu under *Settings*, admins only) shows how each node is
doing right now: DNS, container RAM, disk, version and updater. Without a cluster it
shows just this node, with [High availability](high-availability.md) every node of the
cluster. The page reloads every 10 seconds.

The page only displays. Updating happens under **System & diagnostics** (see
[Updates](updates.md)); cluster sync lives under **High availability**.

## At the top: the verdict

The header counts how many nodes are healthy and says whether anything needs doing. If
a new version is available it is shown there with a link to **System & diagnostics**.
In a cluster a link leads to **High availability**.

## One card per node

- **Container RAM**: memory used by the container, the limit (from Docker or the LXC)
  and the peak since start. It is measured in the container's cgroup, like
  `docker stats`, so without the file cache the kernel can drop at any time. Host RAM
  is not counted. When JustDNS runs directly on the host the field is called
  **Service RAM** and the limit is the system's RAM; directly inside an LXC it is the
  LXC's RAM. A Docker container without a limit of its own cannot see the limit above
  it (LXC or host): the bar then runs to just above the **peak** (peak at 80 %), marked
  **No container limit visible**. See [Showing the RAM limit inside a container](#showing-the-ram-limit-inside-a-container).
  **OOM** counts how often the kernel stopped the container because of the limit.
- **Container disk**: free space and size of the file system `/data` lives on, plus how
  much JustDNS itself uses. Below it says where the data lives: a named **volume**, a
  host **folder** (bind mount), the LXC disk or the system disk. Docker usually does
  not assign a fixed disk size to a container; then this is the free space of the
  volume or folder on the host.
- **Version**, with a note when a newer one is available.
- **Running for**: time since the last start.
- **Upstreams**: whether the upstreams are reachable.
- **CPU**: share of the CPUs the container may use, averaged over up to 5 minutes.
  Right after opening the page it briefly says "measuring".
- **List entries**: loaded rules. A yellow dot means the last list refresh failed.
- **Runtime**: Docker, Podman, LXC or directly on the host, for Docker with the
  network mode.
- **Updater container**: Running, Outdated, No heartbeat or Not set up. What to do is
  described under [Refreshing the updater by hand](updates.md#refreshing-the-updater-by-hand).
- At the bottom the DNS front ends (UDP, TCP, DoT, DoH), queries per second and active
  devices.

The card's colour is its worst value: green **Healthy**, yellow **Check**, red
**Problem**, grey **Unknown** (the node does not report its health yet, for example
because it runs an older version).

## Notes

Below the cards is what needs doing, each with a link to the right page or guide: a
node is unreachable, a part failed, no upstream reachable, an OOM stop or container RAM
almost full, disk running low, list refresh failed, updater outdated, not set up or
without heartbeat.

## Data not in a volume

If `/data` is neither a volume nor a host folder but lives inside the container,
settings, lists and logs are lost on the next update. The card then turns red. To fix
it, first take a backup under **Settings**, then recreate the container with a volume
for `/data` (see [Setup](setup.md)) and restore the backup.

## Showing the RAM limit inside a container

A Docker container without a limit may use as much RAM as the system above it has, but
it cannot see that limit: inside the container `/proc/meminfo` shows the host's RAM,
even when Docker runs in an LXC. Health then scales the bar to the peak. Two ways:

- **Set a Docker limit** (recommended): in the compose file add `mem_limit: 1g` to the
  JustDNS service (with `docker run`: `--memory 1g`), with room above the **peak** shown
  on the card. Docker enforces it and Health shows "of 1 GB".
- **Docker inside an LXC (Proxmox)**: pass the LXC's RAM into the container, in the
  compose file under `volumes:` add `- /proc/meminfo:/proc/meminfo:ro`. This only works
  when the LXC uses LXCFS (the Proxmox default). Health then shows "of 4 GB available"
  with the LXC's RAM. Check inside the LXC:
  `docker run --rm -v /proc/meminfo:/proc/meminfo:ro alpine head -1 /proc/meminfo`
  must show the LXC's RAM, not the host's.

Then recreate the container (`docker compose up -d`).

## Restart

The Health page shows a restart button on each node card.
Only administrators may use it.

- **Own node**: the service is stopped and the supervisor (Docker, Podman, systemd,
  init) starts it again. DNS pauses briefly.
- **Other node**: only the primary may restart a peer. The command is sent over
  the encrypted HA channel.
- **Bare host**: when the service runs directly on the host without a container,
  a warning explains it only comes back if a supervisor is watching it.

When a setting needs a restart, a banner appears at the top of the UI after saving.
Clicking "Restart now" triggers the restart; "Later" dismisses the banner until the
next visit.

The restart feature is searchable via Ctrl+K as "Restart" and opens the Health page.

## Where the values come from

Every node measures its own values and sends them along with each cluster sync. For
another node the page therefore shows the state of its last sync; if it is
unreachable, that is said at the top of its card.

- `GET /api/cluster/health`: **admin only**. Returns per node id, role, address,
  version, start time, last sync, updater state (with `beatMs`, the last heartbeat) and
  `health` with `ram`, `cpuPct`, `disk`, `listeners`, `upstream`, `failing`, `qps`,
  `activeClients`, `cacheEntries`, `listEntries`, list refresh and available version.

Sources: `/proc/self/cgroup` and the files of the own cgroup (`memory.current`,
`memory.max`, `memory.peak`, `memory.stat`, `memory.events`, `cpu.stat`, `cpu.max`;
the matching files on cgroup v1), `statvfs` for `/data` and `/proc/self/mountinfo` for
where the mount comes from.
