# Installation

*Eine deutsche Fassung dieser Anleitung liegt in [installation.de.md](installation.de.md).*

JustDNS runs on a Linux server, in a VM, in an LXC container or on a Raspberry Pi.
In most cases through Docker; the image is pre-built and multi-arch
(`linux/amd64`, `linux/arm64`). In a Debian LXC it also runs without Docker at all,
as a systemd service.

## Installation methods

| Method | Best for | Guide |
|--------|----------|-------|
| **Docker Compose** | Linux server, VM, LXC | [Docker guide](docker.md) |
| **Raspberry Pi** | Pi 3B+ / 4 / 5 (64-bit) | [Raspberry Pi guide](raspberry-pi.md) |
| **Unraid** | Unraid server (Community Apps) | [Unraid](#unraid) |
| **Proxmox LXC** | Proxmox VE, with Docker in the container | [Proxmox LXC](#proxmox-lxc) |
| **LXC without Docker** | Debian LXC, no Docker daemon | [LXC guide](lxc.md) |
| **Synology / QNAP** | NAS with Docker support | [NAS](#synology--qnap) |

## Requirements

- **Operating system**: Linux (amd64 or arm64), 64-bit
- **Docker**: Engine 20.10+ with Compose plugin (not needed for [LXC without Docker](lxc.md))
- **Network**: port 53 (DNS) must be free

## Docker Compose (recommended)

The fastest way on any Linux system with Docker:

```sh
mkdir justdns && cd justdns
curl -sO https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/docker-compose.yml
curl -sO https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/.env.example
cp .env.example .env
docker compose up -d
```

Then open `https://<IP>:9443` in a browser. The setup wizard walks you through the
first steps, see [Setup](setup.md).

The bundled compose file uses `network_mode: host`: the container shares the host's
network stack, port mappings are unnecessary, and the query log shows every device's
real address, for IPv4 as well as IPv6. If you need bridge mode instead, remove
`network_mode` and uncomment the `ports` block. JustDNS then sees the Docker gateway
as the sender rather than the device.

IPv6-only devices reach JustDNS once you turn on **Listen on IPv6** in the settings;
all listeners then bind on `[::]`. See [Settings](settings.md).

Full details on volumes, ports and options are in the [Docker guide](docker.md).

## Raspberry Pi

JustDNS runs on the Raspberry Pi 3B+, 4 and 5 with a **64-bit operating system**.
Installation is the same as Docker Compose — Docker automatically pulls the arm64
image.

Recommended models, storage tips and limitations (no NFS backup) are in the
[Raspberry Pi guide](raspberry-pi.md).

## Unraid

JustDNS is available in the **Unraid Community Apps** catalog:

1. In the Unraid dashboard → **Apps** → search for **JustDNS**
2. Click **Install**
3. Review ports and paths (defaults: DNS 53, dashboard 9443)
4. **Apply** — done

The template is in
[bonderaustriaAT/unraid-templates](https://github.com/bonderaustriaAT/unraid-templates).

## Proxmox LXC

There are two routes in an LXC. With Docker inside the container, as described here,
or without Docker at all as a systemd service, see
[LXC without Docker](lxc.md). Without Docker there is no `nesting`, less memory in
use and no second daemon in the container; with Docker everything stays the way you
know it from other containers.

JustDNS with Docker in a privileged or unprivileged LXC container on Proxmox VE:

1. Create a Debian or Ubuntu LXC (figures under [hardware](#hardware))
2. Install Docker inside the LXC (official guide)
3. Continue with [Docker Compose](#docker-compose-recommended)

For an unprivileged LXC, enable `nesting=1` in the container options so Docker can
run.

Port 53 is often already in use on the Proxmox host (systemd-resolved). Inside an
LXC this is not a problem since it has its own IP.

## Synology / QNAP

On a NAS with Docker support (Synology DSM 7.2+, QNAP Container Station):

1. Pull the image `ghcr.io/bonderaustriaat/justdns:latest`
2. Create a container with ports 53/udp, 53/tcp and 9443/tcp
3. Mount two volumes: `/data` and `/keys`
4. Start the container and open `https://<NAS-IP>:9443`

NAS interfaces put the container on a bridge network. The query log then shows the
Docker gateway's address instead of the device's. If your NAS offers a host network,
pick it and the client IPs are right.

### Hardware

The figures apply to both paths, with Docker and as a systemd service. Without
Docker it takes slightly less, because no second service runs alongside.

| Profile | What runs with it | Cores | RAM | Disk |
|---|---|---|---|---|
| **Minimum** | Default lists, 7 days of log retention, no extra modules | 1 | 512 MB | 4 GB |
| **Recommended** | Several block lists, 30 days of log retention, phishing protection without NRD, DoT/DoH, DHCP | 2 | 1 GB | 6 GB |
| **Full** | Plus NRD over 30 days, response addresses against IP lists, recursive mode, decision trace, 90 days of log retention, HA cluster | 2 | 2 GB | 8 GB |

To work it out more precisely, when only one feature is added:

| Feature | Added cost | Where |
|---|---|---|
| NRD detection, 14 days | around 86 MB | RAM |
| NRD detection, 30 days | around 184 MB | RAM |
| Block lists | roughly 25 to 30 MB per million domains | RAM |
| Recursive mode | its own cache instead of an upstream | RAM |
| Decision trace | a ring in memory | RAM |
| Log retention | grows with days and number of devices | disk |
| Update | keeps the previous build for a moment | disk |

One core is enough to answer queries; the second keeps a list refresh from slowing
resolution down.

## Next steps

After installation the [setup wizard](setup.md) walks you through the basic
configuration. Then we recommend:

- [Name your devices](devices.md) — so you can see which device queries what
- [Manage lists](lists.md) — add or remove block lists
- [Encrypted DNS](encrypted-dns.md) — set up DoT/DoH for clients
