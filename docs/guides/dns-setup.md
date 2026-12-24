<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Setting up DNS on your devices

*The German version of this guide is at [dns-einrichten.de.md](/guides/dns-einrichten/).*

For JustDNS to filter, your device (or your router) must send DNS queries to
JustDNS. Replace `JUSTDNS-IP` everywhere with the IP address of the machine
running JustDNS (e.g. `192.168.1.100`).

## In your router

The simplest method: **every device on the network** is protected immediately,
without touching each one.

1. Open your router's web interface (usually `192.168.1.1` or `192.168.0.1`).
2. Find the DNS setting — depending on the brand it is under *Internet*, *LAN*,
   *DHCP server* or *Network*.
3. Enter `JUSTDNS-IP` as the **primary DNS server**. Leave the secondary empty
   or set it to `JUSTDNS-IP` as well. A fallback DNS (e.g. `8.8.8.8`) bypasses
   the filter whenever JustDNS is unreachable.
4. Save. Devices pick up the new DNS on the next DHCP renewal (a restart or
   toggling Wi-Fi speeds it up).

### Common routers

| Router | Path |
|---|---|
| Fritz!Box | Internet > Account Information > DNS Server |
| Unifi / EdgeRouter | Settings > Networks > (network) > DHCP Name Server |
| TP-Link | Advanced > Network > DHCP Server > Primary DNS |
| Netgear | Advanced > Setup > Internet Setup > DNS Address |
| Mikrotik | IP > DHCP Server > Networks > DNS Servers |

## Windows

1. **Settings** > **Network & Internet** > **Wi-Fi** or **Ethernet** >
   properties of the connected network.
2. Click **Edit** next to **DNS server assignment**.
3. Switch to **Manual**, turn on **IPv4**.
4. Preferred DNS: `JUSTDNS-IP`. Alternate DNS: empty or `JUSTDNS-IP`.
5. Save.

Or in PowerShell (as administrator):

```powershell
Set-DnsClientServerAddress -InterfaceAlias "Wi-Fi" -ServerAddresses "JUSTDNS-IP"
```

## macOS

1. **System Settings** > **Network** > connected network > **Details** >
   **DNS**.
2. Remove all existing entries.
3. Add `JUSTDNS-IP`.
4. **OK** > **Apply**.

Or in Terminal:

```sh
sudo networksetup -setdnsservers Wi-Fi JUSTDNS-IP
```

## Linux

### systemd-resolved (Ubuntu, Fedora, Arch)

```sh
sudo resolvectl dns eth0 JUSTDNS-IP
```

Permanent: add to `/etc/systemd/resolved.conf` under `[Resolve]`:

```
DNS=JUSTDNS-IP
```

Then `sudo systemctl restart systemd-resolved`.

### /etc/resolv.conf (without systemd-resolved)

```sh
echo "nameserver JUSTDNS-IP" | sudo tee /etc/resolv.conf
```

## Android

1. **Settings** > **Network & internet** > **Private DNS**.
2. Choose **Private DNS provider hostname** and enter your DoT hostname
   (e.g. `dns.example.com`) if you set up
   [encrypted DNS](encrypted-dns.md).

Without DoT: tap the connected Wi-Fi > **Advanced** > **IP settings** to
**Static** > DNS 1: `JUSTDNS-IP`.

## iOS / iPadOS

1. **Settings** > **Wi-Fi** > blue (i) next to the connected network.
2. **Configure DNS** > **Manual**.
3. Delete existing servers, add `JUSTDNS-IP`.
4. **Save**.

For DoT/DoH: install a configuration profile, see
[Encrypted DNS](encrypted-dns.md).

## Verify

Open the JustDNS dashboard under **Overview**. As soon as you open a web page
on the configured device, queries should appear. If not:

- Flush the DNS cache (`ipconfig /flushdns`, `sudo dscacheutil -flushall`,
  `sudo resolvectl flush-caches`).
- Check that the device has the right DNS: `nslookup example.com JUSTDNS-IP`.
- Some browsers use their own DoH resolver (e.g. Firefox). In the browser
  settings under DNS/security, force the system DNS.
