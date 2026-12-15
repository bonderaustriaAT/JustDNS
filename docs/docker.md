<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Running JustDNS in Docker

JustDNS ships as a published container image: a small Debian image with the
`justdns` binary, the embedded web UI and the bundled offline GeoIP databases. It
listens on UDP and TCP port 53 and forwards to the EU resolvers over DoT unless
told otherwise.

Images:

- `ghcr.io/bonderaustriaat/justdns` (GitHub Container Registry, the default)
- `docker.io/bonderosa/justdns` (Docker Hub mirror, same build)
- `ghcr.io/bonderaustriaat/justdns-updater` (the updater sidecar for one-click updates)

The app and updater images are multi-arch (`linux/amd64`, `linux/arm64`); Docker
pulls the right variant by itself. For a Raspberry Pi see
[JustDNS on the Raspberry Pi](guides/raspberry-pi.md).

**Prerequisite:** Docker Engine with the Compose plugin. If it is not installed yet,
follow the official guide for your system:
[Debian](https://docs.docker.com/engine/install/debian/),
[Ubuntu](https://docs.docker.com/engine/install/ubuntu/),
[other Linux distributions](https://docs.docker.com/engine/install/).
Afterwards see [post-installation steps](https://docs.docker.com/engine/install/linux-postinstall/)
(run Docker without `sudo`, start on boot). Check with `docker compose version`.

## Network mode

The default compose file uses `network_mode: host`. The container shares the
host's network stack directly, so every client's real IP address (IPv4 and IPv6)
appears in the query log. No port mappings are needed because the container
listens on the host's interfaces. This is the recommended setup and what
Pi-hole and AdGuard Home recommend for the same reason.

**Trade-off:** the container is not isolated from the host network. Ports used
by JustDNS (53, 80, 443, 853, 8080, 8443, 9443) must be free on the host. On
a Proxmox LXC, `systemd-resolved` often holds port 53; stop it first or
reconfigure it.

### Bridge mode (alternative)

If you need container network isolation or cannot use host mode, remove
`network_mode: host` from the compose file and uncomment the `ports` block.
In bridge mode Docker translates (NATs) traffic, so IPv6 clients typically
appear as the Docker gateway address in the query log instead of their real IP.

## Recommended: Compose bundle

The [`deploy/`](../deploy) folder holds the official install: the resolver plus the
updater sidecar, which is the only container with the Docker socket. See the
[quick start in the README](../README.md#quick-start-docker).

```sh
cd deploy
cp .env.example .env
docker compose up -d
```

## Single container (host mode)

```sh
docker run -d --name justdns \
  --network host \
  -v justdns-data:/data -v justdns-keys:/keys \
  ghcr.io/bonderaustriaat/justdns:latest
```

For bridge mode (port mappings needed):

```sh
docker run -d --name justdns \
  -p 53:53/udp -p 53:53/tcp -p 8080:8080/tcp -p 9443:9443/tcp \
  -v justdns-data:/data -v justdns-keys:/keys \
  ghcr.io/bonderaustriaat/justdns:latest
```

New installs serve the dashboard over HTTPS on port `9443` out of the box and
redirect HTTP (`8080`) there. Open <https://localhost:9443> (accept the self-signed
certificate warning once) or <http://localhost:8080> (redirects automatically).
Without the sidecar the one-click update in the dashboard is not available.
In host mode no `-p` flags are needed; in bridge mode publish only the ports
you use.

Always mount both volumes:

- `/data` holds the query log, the configuration, accounts, lists, devices, groups,
  schedules, the audit log, reports, certificates, HA state and the diagnostic logs.
  A data format marker (`/data/.justdns-format`) lets a release refuse to start on
  data written by a newer one.
- `/keys` holds the at-rest master key (`master.key`), kept apart from the data on
  purpose. It is generated on first boot. Back it up separately: without it the
  encrypted files cannot be read. If the key is missing but the configuration is
  already encrypted, JustDNS stops with a clear message instead of creating a new key.

The dashboard HTTPS port `9443` is active on new installs by default. DoT (853)
and DoH (8443) stay off until switched on in the dashboard; the module web
server (80, 443) runs as soon as JustHome has a portal or JustPort a web page
name. In host mode all ports are available automatically. In bridge mode,
publish the ports you need and recreate the container to add more (Docker only
reads the port list at creation time).

On a Proxmox LXC the container host often already runs a resolver on port 53
(`systemd-resolved`). Either stop it, or use bridge mode with a spare port for
testing:

```sh
docker run --rm -p 5353:53/udp -p 5353:53/tcp -p 8080:8080 \
  -v justdns-data:/data -v justdns-keys:/keys \
  ghcr.io/bonderaustriaat/justdns:latest
```

The container has a health check against `GET /api/health`. It answers `200` when
everything runs and `503` when a background task has stalled.

## Configuration

Everything is set through environment variables; the defaults give a working
forwarder. Most settings are made in the dashboard afterwards: values such as
`JUSTDNS_IPV6` only seed `config.json` on the first start, after that the file is the
source of truth.

The "Default" column shows the value the image sets (or the built-in default when
the image sets none). Outside the image, data paths without `JUSTDNS_DATA_DIR` resolve
in the working directory.

### Network

| Variable | Default | Meaning |
| --- | --- | --- |
| `JUSTDNS_LISTEN` | `[::]:53` | DNS address and port to listen on. The image sets `[::]:53` (dual-stack, IPv4 + IPv6); the built-in binary default without the image is `0.0.0.0:53`. |
| `JUSTDNS_WEB_LISTEN` | `0.0.0.0:8080` | Address and port for the web UI and API. |
| `JUSTDNS_WEB_HTTPS_LISTEN` | `0.0.0.0:9443` | Dashboard over HTTPS, on for new installs. The HTTP port stays open and redirects here. |
| `JUSTDNS_DOT_LISTEN` | `0.0.0.0:853` | DNS-over-TLS listener, used when DoT is switched on in the dashboard. |
| `JUSTDNS_DOH_LISTEN` | `0.0.0.0:8443` | DNS-over-HTTPS listener, used when DoH is switched on in the dashboard. |
| `JUSTDNS_PORTAL_HTTP_LISTEN` | `0.0.0.0:80` | Module web server (JustHome, JustPort) over HTTP. The old name `JUSTDNS_BLOCKPAGE_HTTP_LISTEN` still works. |
| `JUSTDNS_PORTAL_HTTPS_LISTEN` | `0.0.0.0:443` | Module web server over HTTPS. The old name `JUSTDNS_BLOCKPAGE_HTTPS_LISTEN` still works. |

### DNS

| Variable | Default | Meaning |
| --- | --- | --- |
| `JUSTDNS_IPV6` | `false` | Answer AAAA queries. Seeds the setting on first start. |
| `JUSTDNS_DNSSEC` | `false` | Validate DNSSEC on upstream answers. The compose file sets `true`. |
| `JUSTDNS_CACHE_CAPACITY` | `10000` | Maximum cached entries. |
| `JUSTDNS_UPSTREAMS` | *(EU defaults)* | Comma-separated plain resolvers (`ip` or `ip:port`, port defaults to 53) to use instead of the shipped DoT resolvers. Pins the resolver pool; the speed profile then only tunes the cache. |

### Data and keys

| Variable | Default | Meaning |
| --- | --- | --- |
| `JUSTDNS_DATA_DIR` | `/data` | Data directory. File paths not set explicitly resolve under it. Also holds `ha.json` and the update request files (`update/`). |
| `JUSTDNS_SECRET_KEY_PATH` | `/keys/master.key` | At-rest master key. Not placed under the data directory. |
| `JUSTDNS_DB_PATH` | `/data/queries.duckdb` | Query log database. |
| `JUSTDNS_CONFIG_PATH` | `/data/config.json` | Runtime configuration. |
| `JUSTDNS_AUTH_PATH` | `/data/auth.json` | Accounts. |
| `JUSTDNS_LISTS_PATH` | `/data/lists.json` | Own lists and subscriptions. |
| `JUSTDNS_LISTS_CACHE` | `/data/lists-cache` | Cache of downloaded feeds. |
| `JUSTDNS_REWRITES_PATH` | `/data/rewrites.json` | DNS rewrites. |
| `JUSTDNS_JUSTPORT_PATH` | `/data/justport.json` | JustPort short names. |
| `JUSTDNS_ZONES_PATH` | `/data/zones.json` | JustZone zones. |
| `JUSTDNS_JUSTACME_PATH` | `/data/justacme.json` | JustACME providers, certificates and account keys (encrypted). |
| `JUSTDNS_CLIENTS_PATH` | `/data/clients.json` | Devices and groups. |
| `JUSTDNS_SCHEDULES_PATH` | `/data/schedules.json` | Schedules. |
| `JUSTDNS_AUDIT_PATH` | `/data/audit.log` | Security audit log. |
| `JUSTDNS_REPORTS_PATH` | `/data/reports.json` | Generated reports. |
| `JUSTDNS_TLS_DIR` | `/data/tls` | TLS material of older releases, migrated once into the certificate store. |
| `JUSTDNS_CERTS_DIR` | `/data/certs` | Certificate store. |
| `JUSTDNS_LOCAL_CA_DIR` | `/data/local-ca` | JustDNS CA (one per cluster) and the certificates for `.justdns` names (JustPort); the certificate store's generated certificates are issued from it. |
| `JUSTDNS_DUCKDB_MEMORY_MB` | *(automatic)* | Memory budget for the query log database. Unset: a quarter of the container memory limit, or of the host RAM without a limit (128 to 1024 MB, 256 MB if the RAM cannot be read), 2 threads. Larger queries spill to `/data/duck-tmp`. When no query runs, the database cache is emptied every 5 minutes once it holds 32 MB or more; the next report reads from disk again. |
| `MALLOC_ARENA_MAX` | `2` | glibc malloc arenas. JustDNS sets 2 itself, which keeps freed memory from piling up per thread, and returns free memory to the system every 5 minutes. Set the variable only to override the arena count. |

### Logging

| Variable | Default | Meaning |
| --- | --- | --- |
| `JUSTDNS_SYSLOG` | on | Rotating diagnostic log file. `0`, `off`, `false` or `no` switches the file off. |
| `JUSTDNS_SYSLOG_DIR` | `/data/logs` | Directory of the diagnostic log files. |
| `JUSTDNS_SYSLOG_RETENTION` | `24` | Hours of hourly log files kept (folder capped at 100 MB). |
| `RUST_LOG` | `info` | Log filter (e.g. `justdns=debug`). |

### Security

Switches count as on for any value except empty, `0` and `false`.

| Variable | Default | Meaning |
| --- | --- | --- |
| `JUSTDNS_COOKIE_SECURE` | off | Force the login cookie `Secure` flag. Usually not needed: the flag is set automatically when `X-Forwarded-Proto: https` is present. Use this override when HTTPS is in front but the proxy does not send the header. |
| `JUSTDNS_TRUST_PROXY_SETUP` | off | Allow the first-run setup through a reverse proxy. By default a setup request with forwarding headers (`X-Forwarded-For`, `Forwarded`, `X-Real-IP`) is refused; setup is only accepted directly from a local or private address. |
| `JUSTDNS_ALLOW_PLAINTEXT_MIGRATION` | off | Load a plaintext `auth.json` although an encrypted one was seen before. Only for a deliberate manual migration. |
| `JUSTDNS_METRICS_TOKEN` | *(empty)* | Bearer token for `GET /metrics`, used when no token is set in the dashboard. Empty leaves the endpoint off. |

### GeoIP

| Variable | Default | Meaning |
| --- | --- | --- |
| `JUSTDNS_GEOIP_COUNTRY_DB` | `/usr/share/justdns/geoip/dbip-country-lite.mmdb` | Country database (MMDB). Empty switches it off. |
| `JUSTDNS_GEOIP_ASN_DB` | `/usr/share/justdns/geoip/dbip-asn-lite.mmdb` | Network (ASN) database (MMDB). Empty switches it off. |

See [GeoIP](guides/geoip.md) for your own MaxMind files.

### High availability

Normally set up in the dashboard; see [High availability](guides/high-availability.md).

| Variable | Default | Meaning |
| --- | --- | --- |
| `JUSTDNS_SYNC_KEY` | *(unset)* | Shared sync key, overrides the key from the HA assistant. Must be identical on all nodes. |
| `JUSTDNS_NODE_ID` | *(generated)* | Node id. Generated and stored in `ha.json` when unset. |
| `JUSTDNS_SYNC_INTERVAL` | `30` | Seconds between sync cycles (minimum 5). |

### Updates

| Variable | Default | Meaning |
| --- | --- | --- |
| `JUSTDNS_UPDATE_REPO` | `bonderaustriaAT/JustDNS` | GitHub repository checked for releases. |
| `JUSTDNS_UPDATE_CHANNEL` | `stable` | Release channel (`stable` or `beta`) until one is chosen in the dashboard, which stores it per node. |

The updater sidecar reads these (set in `deploy/docker-compose.yml`):

| Variable | Default | Meaning |
| --- | --- | --- |
| `JUSTDNS_IMAGE` | *(required)* | Image repository the sidecar pulls and recreates. |
| `JUSTDNS_SERVICE` | `justdns` | Compose service to recreate. |
| `JUSTDNS_COMPOSE_FILE` | `/project/docker-compose.yml` | Compose file inside the sidecar. |
| `JUSTDNS_ENV_FILE` | `/project/.env` | `.env` file in which `JUSTDNS_TAG` is pinned. |
| `JUSTDNS_DATA_DIR` | `/data` | Shared data volume with the request and status files. |
| `JUSTDNS_KEYS_VOLUME` | `justdns-keys` | Named volume the sidecar pins `/keys` to, and copies an anonymous key volume into. Give a second JustDNS on the same host a name of its own. See [encryption at rest](guides/secrets-at-rest.md). |
| `JUSTDNS_UPDATE_POLL` | `10` | Seconds between checks for an update request. |
| `JUSTDNS_UPDATE_HEALTH_TIMEOUT` | `180` | Seconds the new container has to report healthy; otherwise the sidecar rolls back to the previous version. |
| `JUSTDNS_UPDATE_PULL_TIMEOUT` | `600` | Upper bound in seconds for one image pull. |
| `JUSTDNS_UPDATER_SELFUPDATE` | `1` | `0` stops the updater from updating itself (before an update and when idle). |
| `JUSTDNS_UPDATER_SELF_PULL_TIMEOUT` | `120` | Upper bound in seconds for pulling the updater's own new image. |
| `JUSTDNS_UPDATER_SYNC_SECS` | `600` | Seconds between idle checks whether JustDNS is newer than the updater. |
| `JUSTDNS_UPDATER_PORTFIX_AUTO` | `1` | Recreate the container while idle when a wanted port (80, 443, 9443) is missing and free on the host. `0` only writes the override file. |

The `.env` file of the bundle sets `JUSTDNS_TAG` (default `latest`, pinned by the
updater after each update), `JUSTDNS_IMAGE`, `JUSTDNS_UPDATER_IMAGE` and
`JUSTDNS_UPDATER_TAG` (default `latest`; the updater keeps itself current and does
not write it).

### Listening interfaces

`JUSTDNS_LISTEN` takes one address and port. The image sets `[::]:53`
(dual-stack), which listens on both IPv4 and IPv6 at once. The server splits
this into separate IPv4 and IPv6 UDP sockets internally, so replies always
carry the correct source address. To restrict it to a single interface, give
that interface's address, for example `JUSTDNS_LISTEN=192.168.1.5:53`. Only
one bind address is supported, so it is either the wildcard (all interfaces) or
one specific address, not a hand-picked list of several.

In Docker the address is seen from inside the container, so `[::]` is normally
what you want. In host mode the container's interfaces are the host's
interfaces, so `[::]` listens on every host address directly. In bridge mode
which host interfaces are reachable is decided by the port mapping (`-p`).

Point it at a plain upstream instead of the encrypted defaults:

```sh
docker run --rm -p 5353:53/udp -p 5353:53/tcp \
  -v justdns-data:/data -v justdns-keys:/keys \
  -e JUSTDNS_UPSTREAMS=9.9.9.9,1.1.1.1 \
  ghcr.io/bonderaustriaat/justdns:latest
```

## Test with dig

Against the mapped port:

```sh
dig @127.0.0.1 -p 5353 example.com A
```

IPv6 is disabled by default, so an AAAA query returns NOERROR with no answer
section:

```sh
dig @127.0.0.1 -p 5353 example.com AAAA
```

Set `-e JUSTDNS_IPV6=true` on a fresh data volume (or switch IPv6 on in the
dashboard) to have AAAA queries forwarded upstream.

Force TCP to check the length-prefixed path:

```sh
dig +tcp @127.0.0.1 -p 5353 example.com A
```

## Building the image from source (developers)

To build the image yourself instead of pulling it, run from the repository root:

```sh
docker build -t justdns:dev .
```

Then use `justdns:dev` in place of the published image name in the commands above.
A local build reports its version as `dev`.
