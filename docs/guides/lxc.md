# JustDNS in an LXC without Docker

JustDNS runs in a Debian LXC without Docker as well, as an ordinary systemd
service. That skips the Docker layer inside the container, needs no `nesting=1`
and gets by on less memory. Updates still run from the web interface with one
click.

If you use Docker anyway, take the
[Docker route in an LXC](installation.md#proxmox-lxc) instead. This guide is for
everyone who does not want a Docker daemon inside the container.

## What you need

- Proxmox VE or another LXC host
- A Debian template, Debian 13 or newer
- 2 cores, 1 GB of memory and 6 GB of disk, as recommended under
  [hardware](installation.md#hardware). One core, 512 MB and 4 GB work too, then
  without extra modules and with short log retention.
- An IP address of its own for the container

An unprivileged container is enough. `nesting` is not needed.

## Create the container

On the Proxmox host:

```sh
pct create 120 local:vztmpl/debian-13-standard_13.6-1_amd64.tar.zst \
  --hostname justdns --cores 2 --memory 1024 --swap 512 \
  --rootfs local-lvm:6 --net0 name=eth0,bridge=vmbr0,ip=dhcp \
  --unprivileged 1 --onboot 1
pct start 120
```

Then enter it:

```sh
pct enter 120
```

## Install

The archive and the checksums are attached to the
[release](https://github.com/bonderaustriaAT/JustDNS/releases). Fill in the version
you want, and `arm64` instead of `amd64` on an ARM machine:

```sh
VER=v1.1.0
apt-get update && apt-get install -y curl
curl -fLO "https://github.com/bonderaustriaAT/JustDNS/releases/download/$VER/justdns-$VER-linux-amd64.tar.gz"
curl -fLO "https://github.com/bonderaustriaAT/JustDNS/releases/download/$VER/SHA256SUMS"
sha256sum -c --ignore-missing SHA256SUMS
tar -xzf "justdns-$VER-linux-amd64.tar.gz"
cd "justdns-$VER-linux-amd64"
./install.sh
```

The `sha256sum -c` line is not decoration: it has to say `OK` before you go on. The
installer checks the files inside the archive once more against the list that
travels with it, before it writes anything at all.

While doing so the script pulls in two packages the finished image carries anyway:
`smbclient` for backups to a share and `curl` for one-click updates. To keep it away
from the package manager, set `JUSTDNS_SKIP_DEPS=yes` in front of it; it then names
what is missing at the end.

At the end the script prints the address of the web interface. Open
`https://<container IP>:9443` and follow the [first run](setup.md).

## Where things go

| Path | Contents |
|------|----------|
| `/usr/local/bin/justdns` | The program |
| `/usr/local/lib/justdns/` | Updater and bundled libraries |
| `/usr/share/justdns/` | GeoIP databases and the version file |
| `/var/lib/justdns/` | Lists, logs, settings |
| `/var/lib/justdns-keys/` | The key for encrypted data |
| `/var/log/justdns/` | Syslog output |
| `/etc/justdns/env` | Paths and extra settings |

The service runs as its own user `justdns`, not as root. It gets port 53 through
`CAP_NET_BIND_SERVICE`, not through root privileges.

The key sits outside the data directory on purpose, so that a backup of the data
does not carry it along by accident. See
[encrypted data](secrets-at-rest.md) for more.

## Updates

Updates run from **Health** in the web interface, as usual. The bundled
`justdns-updater` service fetches the archive of the new version, checks it against
the published checksum list, swaps the program and restarts the service. If it does
not come up cleanly, the updater goes back to the previous version on its own.

A manual update works exactly like the first install: fetch the archive, check the
checksum, run `./install.sh`. Data, keys and `/etc/justdns/env` are left untouched.

If you do not want the updater:

```sh
JUSTDNS_WITH_UPDATER=no ./install.sh
```

The interface then only reports that a new version is out.

More details are in [updates](updates.md).

## DHCP

The DHCP server needs two more privileges than the default grants. They are not
preset, because `CAP_NET_RAW` also allows reading and forging packets on every
interface. If you use DHCP, add them:

```sh
systemctl edit justdns
```

Insert this:

```ini
[Service]
AmbientCapabilities=CAP_NET_BIND_SERVICE CAP_NET_RAW CAP_NET_BROADCAST
CapabilityBoundingSet=CAP_NET_BIND_SERVICE CAP_NET_RAW CAP_NET_BROADCAST
```

Then `systemctl restart justdns`.

## Port 53 is taken

Some templates ship `systemd-resolved`, which listens on port 53 itself. The
installer tells you, but changes nothing by itself. This frees the port:

```sh
mkdir -p /etc/systemd/resolved.conf.d
printf '[Resolve]\nDNSStubListener=no\n' > /etc/systemd/resolved.conf.d/justdns.conf
systemctl restart systemd-resolved
systemctl restart justdns
```

## Backup

Automatic backups to a NAS work as they do in the container, over SMB or NFS, see
[backup](backup.md). Both are ready right after the install: the installer brings
`smbclient` along, and the library for NFS travels in the archive.

By hand, three things need saving:

```sh
systemctl stop justdns
tar -czf justdns-backup.tar.gz /var/lib/justdns /var/lib/justdns-keys /etc/justdns
systemctl start justdns
```

Without `/var/lib/justdns-keys` the encrypted data in the backup is worthless.
Store the archive accordingly.

## Uninstall

```sh
cd "/root/justdns-$VER-linux-amd64"
./uninstall.sh
```

That removes both services and the program. Data, keys and settings are left in
place, so a later install can pick them up. To really get rid of everything:

```sh
rm -rf /var/lib/justdns /var/lib/justdns-keys /var/log/justdns /etc/justdns
userdel justdns
```

## When something does not work

Status and log of the service:

```sh
systemctl status justdns
journalctl -u justdns -n 50
```

If the service keeps restarting, `NRestarts` shows it:

```sh
systemctl show justdns -p NRestarts -p SubState
```

During an update the updater keeps two logs:

```sh
cat /var/lib/justdns/update/updater.log
cat /var/lib/justdns-update/install.log
```

The diagnostics bundle under **Health** contains `updater.log`, and after a failed
update the last lines of the install output are in there too. That is the quickest
way to report a problem.

## Differences from the container

- The service reports `systemd` as its supervisor and `lxc` as its runtime under
  **Health**. The warning that a restart would stop the service for good therefore
  does not appear.
- Memory and disk are shown for the container, not for the Proxmox host.
- Updates come from the files attached to a release, not from the registry. A tag
  without an archive is never offered in the first place.
