<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Quick start

*The German version of this guide is at [quickstart.de.md](/guides/quickstart/).*

From zero to a running DNS filter in five minutes.

## 1. Start the container

```sh
docker run -d --name justdns \
  -p 53:53/udp -p 53:53/tcp -p 8080:8080/tcp -p 9443:9443/tcp \
  -v justdns-data:/data -v justdns-keys:/keys \
  ghcr.io/bonderaustriaat/justdns:latest
```

## 2. Open the dashboard

Open <https://localhost:9443> in your browser. Accept the self-signed
certificate warning once. The setup wizard appears.

## 3. Create an account

Choose a username and password. This becomes your administrator account.

## 4. Activate a block list

In the wizard, pick at least one block list. Without an active list nothing is
filtered. The suggested lists cover ads, tracking and malware.

## 5. Point your DNS

Enter the IP address of the machine running JustDNS as the DNS server:

- **In your router** (recommended): every device on the network is protected
  immediately. See [Setting up DNS on your devices](dns-setup.md#in-your-router).
- **On a single device**: only that device uses JustDNS. See
  [Setting up DNS on your devices](dns-setup.md).

## 6. Verify

Open the **Overview** in the dashboard. After a few seconds queries should
appear, some of them blocked (red). If nothing shows up: the device is still
using the old DNS — check the DNS setting or flush the DNS cache
(`ipconfig /flushdns` on Windows, `sudo dscacheutil -flushall` on macOS).

## What's next

- [Docker installation in detail](docker.md) — Compose, volumes, environment variables
- [First-time setup](setup.md) — what the wizard configures
- [Overview](overview.md) — understanding the dashboard
- [Lists](lists.md) — managing block lists
- [Devices](devices.md) — configuring individual devices
