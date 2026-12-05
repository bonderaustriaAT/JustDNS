<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# JustDNS on the Raspberry Pi

*A German version of this guide is in [raspberry-pi.de.md](raspberry-pi.de.md).*

JustDNS runs on the Raspberry Pi with a **64-bit operating system** (arm64). The
image is the same as on any other server: Docker picks the matching variant by
itself, and the one-click update works the same way. A 32-bit system (armhf) is
**not** supported.

> **Beta channel only for now.** The arm64 images exist since **v0.54.0-rc1**, a
> pre-release. Until the next stable version (v0.54.0) you therefore install the beta
> on the Pi. Step 7 shows how. Once v0.54.0 is out, the normal install is enough and
> you can switch the channel back to Stable.

> **No backups over NFS.** The Pi version (arm64) does not include NFS. On the Pi the
> automatic backup works **only to a Samba/SMB share**, so the interface does not offer
> NFS at all. Practically every NAS (Synology, QNAP, TrueNAS, Unraid, FRITZ!Box with USB
> storage) speaks SMB. The backup as a downloadable file works as usual.

## Which Pi fits

| Model | RAM | Verdict |
|---|---|---|
| Raspberry Pi 5, Pi 500, CM5 | 2 to 16 GB | Recommended. Most headroom, NVMe SSD possible. |
| Raspberry Pi 4, Pi 400, CM4 | 2 to 8 GB | Recommended. More than enough for any household. |
| Raspberry Pi 4 | 1 GB | Works, but tight. Keep the log retention short. |
| Raspberry Pi 3 B, 3 B+ | 1 GB | Works for small households. Slow network port, little headroom. |
| Raspberry Pi 2 B v1.2, 3 A+ | 1 GB / 512 MB | Not recommended. Too slow or too little RAM. |
| Raspberry Pi Zero 2 W | 512 MB | Not supported. Too little RAM for block lists and the query log database. |
| Raspberry Pi 1, Zero, Zero W, Pi 2 B v1.1 | | Not possible. These models cannot run 64-bit. |

For reference: with 2 GB of RAM you have plenty of room, even with many block lists.

## What you need

- A suitable Pi (see above) with the official power supply.
- An SSD over USB 3 (Pi 4/5) or NVMe (Pi 5). A microSD card of at least 16 GB also
  works, but wears out faster because the query log is written all the time. If you
  use a card, pick a good one ("High Endurance").
- A network cable. Wi-Fi works, but a DNS server in your home should be wired.
- A PC with the [Raspberry Pi Imager](https://www.raspberrypi.com/software/).

## 1. Install the operating system (64-bit)

1. Open the Raspberry Pi Imager.
2. **Device:** pick your Pi model.
3. **Operating system:** *Raspberry Pi OS (other)*, then **Raspberry Pi OS Lite
   (64-bit)**. Lite is enough, JustDNS needs no desktop. What matters is "64-bit"
   in the name.
4. **Storage:** the SSD or the microSD card.
5. When asked about OS customisation, choose **Edit settings**:
   - Hostname, e.g. `justdns`
   - Username and password
   - Time zone and keyboard
   - *Services* tab: **enable SSH**
6. Write, put the storage into the Pi, plug in the network cable, power on.

After a minute or two the Pi is on your network. Log in from your PC:

```bash
ssh yourname@justdns.local
```

If `justdns.local` does not work, look up the Pi's IP address in your router and use
that instead of the name.

## 2. Check that the system is 64-bit

```bash
dpkg --print-architecture
```

`arm64` means you are set. `armhf` means a 32-bit system is installed: write the
card again with **Raspberry Pi OS Lite (64-bit)**. `uname -m` is not a reliable test,
because a 32-bit system on Pi 4 and 5 can also report "aarch64".

## 3. Update the system

```bash
sudo apt update && sudo apt full-upgrade -y
sudo reboot
```

## 4. Fixed IP address

A DNS server needs an address that never changes, otherwise your devices lose it
after a restart. The easiest way is a **fixed assignment in your router** (often
called DHCP reservation or static lease). Restart the Pi once afterwards.

Note the address; below it is written as `192.168.1.10`.

## 5. Install Docker

Raspberry Pi OS (64-bit) is based on Debian, so the official
[Docker guide for Debian](https://docs.docker.com/engine/install/debian/) applies.
In short:

```bash
sudo apt install -y ca-certificates curl
sudo install -m 0755 -d /etc/apt/keyrings
sudo curl -fsSL https://download.docker.com/linux/debian/gpg -o /etc/apt/keyrings/docker.asc
sudo chmod a+r /etc/apt/keyrings/docker.asc
echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/debian $(. /etc/os-release && echo "$VERSION_CODENAME") stable" | sudo tee /etc/apt/sources.list.d/docker.list > /dev/null
sudo apt update
sudo apt install -y docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
```

To use Docker without `sudo`, add yourself to the `docker` group and log out and
back in once:

```bash
sudo usermod -aG docker "$USER"
exit
```

After logging in again with `ssh`, check:

```bash
docker compose version
```

From now on Docker starts on every boot by itself.

## 6. Check port 53

JustDNS needs port 53. On Raspberry Pi OS it is normally free. Check:

```bash
sudo ss -tulpn | grep ':53 '
```

No output means it is free. If `systemd-resolved` shows up (typical for Ubuntu
instead of Raspberry Pi OS), turn off its local listener. The second line keeps name resolution working on the Pi itself:

```bash
sudo sed -i 's/^#\?DNSStubListener=.*/DNSStubListener=no/' /etc/systemd/resolved.conf
sudo ln -sf /run/systemd/resolve/resolv.conf /etc/resolv.conf
sudo systemctl restart systemd-resolved
```

If another DNS filter (Pi-hole, AdGuard Home) already runs on the Pi, stop it first,
otherwise both fight over the port.

## 7. Start JustDNS

```bash
mkdir ~/justdns && cd ~/justdns
curl -fsSL https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/docker-compose.yml -o docker-compose.yml
curl -fsSL https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/.env.example -o .env
```

While Pi support is in the beta channel only, set the beta version in `.env`. The
stable images (`latest`) do not exist for arm64 yet:

```bash
sed -i 's/^JUSTDNS_TAG=.*/JUSTDNS_TAG=beta/' .env
sed -i 's/^JUSTDNS_UPDATER_TAG=.*/JUSTDNS_UPDATER_TAG=v0.54.0-rc1/' .env
```

`JUSTDNS_TAG=beta` always pulls the newest JustDNS pre-release,
`JUSTDNS_UPDATER_TAG` the matching updater sidecar. Once v0.54.0 ships as stable,
set `JUSTDNS_UPDATER_TAG=latest` and run `docker compose up -d` once, otherwise the
sidecar stays on v0.54.0-rc1. Then start:

```bash
docker compose up -d
```

The first start downloads the images (a few hundred MB), which takes a few minutes
on a Pi. Then:

```bash
docker compose ps
```

Both containers (`justdns`, `justdns-updater`) should show `running`, and `justdns`
also `healthy` after about half a minute. If something is wrong,
`docker compose logs justdns` helps.

## 8. Set up

Open **http://192.168.1.10:8080** (your Pi's address) in a browser. The setup
wizard walks you through the admin account, resolvers and retention, see
[First-run setup](setup.md). On a Pi with 1 GB of RAM, set the log retention to a
few days.

So that the next updates come from the beta channel too: on the *System &
diagnostics* page, set the **update channel** in the update card to **Beta**. Once
v0.54.0 is out you can set it back to **Stable** there, see
[Updating JustDNS](updates.md#update-channel).

## 9. Point your devices at JustDNS

The router is the most effective place: enter the Pi's address as the DNS server
for your home network there. Every device then uses JustDNS as soon as it renews
its address (at the latest after reconnecting).

To test first, set the DNS server of a single device to the Pi's address by hand.
From a Linux or Mac computer:

```bash
dig @192.168.1.10 example.com
```

On Windows:

```powershell
nslookup example.com 192.168.1.10
```

If an answer comes back, everything works. The query shows up in the dashboard
under *Log*.

## Updates

As everywhere: click **Update now** on the *System & diagnostics* page. The updater
fetches the arm64 variant of the new version by itself. In a cluster of a Pi and an
x86 server, "Update the whole cluster" works too; every node pulls the variant for
its architecture.

## Tips for running it long term

- **SSD instead of SD card:** the query log writes small amounts all the time. An
  SSD copes with that easily, an SD card wears out over the years.
- **Backup:** set up an automatic backup to a NAS under *Settings → Backup &
  restore*, see [Backup](backup.md). On the Pi this works **only over Samba/SMB**, NFS
  is not included in the arm64 build. Also back up the `justdns-keys` volume
  separately.
- **Memory:** the query log database may use a quarter of the RAM (128 to 1024 MB, on a
  1 GB Pi 256 MB). It needs that only during large reports and gives the memory back
  every 5 minutes when idle. To set it yourself, put e.g.
  `JUSTDNS_DUCKDB_MEMORY_MB=192` into `.env` and pass the variable through under
  `environment` in `docker-compose.yml`.
- **Two Pis:** for failover you can join two Pis (or a Pi and a server) into a
  cluster, see [High availability](high-availability.md).

## Troubleshooting

| Message | Cause and fix |
|---|---|
| `no matching manifest for linux/arm/v7` or `exec format error` | 32-bit system. Reinstall with Raspberry Pi OS Lite **(64-bit)**. |
| `no matching manifest for linux/arm64` | An image without an arm64 variant, usually `latest` before v0.54.0. Set `.env` to the beta as in step 7. |
| Backup error `NFS ist in dieser Version nicht enthalten` | The backup target is still set to NFS, for example because the setting came from a cluster with an x86 server. Switch to **Samba** under *Settings → Backup & restore*. |
| `address already in use` on port 53 | Another service holds port 53, see step 6. |
| Container keeps restarting, the log says `Out of memory` | Too little RAM. Shorten the retention, reduce lists or set `JUSTDNS_DUCKDB_MEMORY_MB` lower. |
| Dashboard not reachable | Check `docker compose ps`; are the Pi's address and port 8080 right? |
