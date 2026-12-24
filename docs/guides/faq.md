<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# FAQ & troubleshooting

*The German version of this guide is at [faq.de.md](/guides/faq/).*

## General

### JustDNS is not filtering / no blocked queries

1. **Block list active?** Without an active list nothing is blocked. Check
   under **Lists** that at least one list is active and has entries.
2. **DNS pointed?** The device must use JustDNS as its DNS server. Check with
   `nslookup example.com JUSTDNS-IP`. See
   [Setting up DNS on your devices](dns-setup.md).
3. **DNS cache:** browsers and operating systems cache DNS answers. Flush the
   cache (`ipconfig /flushdns`, `sudo dscacheutil -flushall`) and reload the
   page.
4. **Browser-own DoH:** Firefox, Chrome and Edge can resolve DNS past JustDNS
   via DoH. In the browser settings under DNS/security, force the system DNS
   or point the browser at JustDNS' own DoH endpoint.

### A specific site stopped working

The domain is probably on a block list.

1. Open the **Query log** and search for the domain name.
2. If the query is red (blocked), it shows which list blocked it.
3. Click the query and choose **Allow** to add the domain to the allow list.

### Dashboard unreachable

- **Port:** new installs use HTTPS on port `9443`. Try
  `https://JUSTDNS-IP:9443` and `http://JUSTDNS-IP:8080`.
- **Container running?** `docker ps` shows the status. If it says `unhealthy`,
  check `docker logs justdns`.
- **Firewall:** port 9443 (or 8080) must be reachable from the client.

### How do I update JustDNS?

Via the dashboard: **System & diagnostics** > **Update** card > **Update now**.
See [Updating JustDNS](updates.md).

### How do I reset my password?

See [Password reset](password-reset.md). Short version: start the container
with the environment variable `JUSTDNS_ADMIN_PASSWORD_RESET=newPassword`.

## DNS

### Port 53 is in use (systemd-resolved)

On many Linux distributions `systemd-resolved` occupies port 53. Either:

- Stop `systemd-resolved`: `sudo systemctl stop systemd-resolved`
- Or map JustDNS to a different port and enter that port as the DNS in your
  router.

See [Docker installation](docker.md#port-53-is-already-taken).

### DNS resolution is slow

1. **Check upstreams:** under **Settings** > **Upstream servers**, run the
   connection test. Slow upstream servers slow everything down.
2. **Cache size:** under **Settings**, check the cache capacity. The default is
   10,000 entries; increase it for large networks.
3. **DoT/DoH:** encrypted upstreams are slightly slower than plain ones, but
   more secure. The cache evens this out after a short time.

## Container & operations

### Container does not start

- **Volumes present?** Both volumes (`/data` and `/keys`) must be mounted.
- **Check logs:** `docker logs justdns` shows the startup messages.
- **Port conflict:** if port 53 or 9443 is taken, the container starts but
  cannot bind. See
  [Docker installation](docker.md#port-53-is-already-taken).

### Update fails

JustDNS creates a backup before every update. On failure it automatically rolls
back to the previous version. Check the diagnostic log under **System &
diagnostics** for error messages. See [Updating JustDNS](updates.md).

### Memory usage too high

- **Shorten log retention:** under **Settings**, reduce the number of days the
  query log is kept.
- **Database budget:** `JUSTDNS_DUCKDB_MEMORY_MB` limits the query log
  database's RAM. See [Docker environment variables](docker.md).
- See also [Health](health.md) for the current memory display.

## Cluster (HA)

### Nodes do not synchronise

1. **Reachability:** both nodes must be able to reach each other over the
   network.
2. **Same version:** all nodes must run the same JustDNS version.
3. **Diagnostic log:** under **System & diagnostics**, search for sync errors.

See [High availability](high-availability.md).
