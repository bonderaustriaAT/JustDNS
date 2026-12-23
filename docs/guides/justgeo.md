# JustGeo

*Eine deutsche Fassung dieser Anleitung liegt in [justgeo.de.md](justgeo.de.md).*

DNS responses contain IP addresses. **JustGeo** checks every resolved address
against the GeoIP database and blocks the entire response when the country is
on the block list. This lets you prevent devices from connecting to servers in
certain countries without having to know individual domains.

The **JustGeo** page is in the menu under *Protection*, right after *Phishing*.

## How it works

1. A device queries a domain; JustDNS resolves it as usual.
2. The response contains one or more IP addresses (A and AAAA records).
3. JustGeo looks up each address in the GeoIP database and reads the country.
4. If the country is on the block list, the **entire response** is blocked.
5. Private addresses (LAN, loopback) and CDN-protected networks are skipped.
6. If there is no GeoIP entry for an address, it is allowed through (fail-open).

The check runs **after** the Response-IP filter and **before** delivery.

## Using the page

- A **master toggle** at the top enables or disables JustGeo entirely.
  When off, no country check takes place.
- The **world map** shows all countries. Click a country to toggle it between
  allowed (default) and blocked (red). A segmented control switches between
  the *Blocked* and *Allowed* views.
- Below the map, **country tags** appear as red chips with the country name
  and an X to remove. Use the **search field** to find countries by name and
  add them to the block list.

## Presets

Three presets make it easy to get started:

- **Common Threats** (RU, CN, IR, KP) — countries with high threat activity.
- **Restricted Regions** (BY, SY, CU, VE, MM) — additional risk countries.
- **DACH + EU only** — blocks everything outside the EU plus Switzerland,
  Liechtenstein, Iceland and Norway. For networks that should only reach
  European services.

Each preset is a toggle of its own. They can be combined, and individual
countries can be added or removed afterwards.

## CDN protection

Large CDN providers serve content through globally distributed nodes. Without
protection, a server in a blocked country would prevent access to sites hosted
on Cloudflare, for example. JustGeo therefore maintains a **CDN allow list**
with the networks of the largest providers:

| Provider        | ASN    |
| --------------- | ------ |
| Cloudflare      | 13335  |
| Google          | 15169  |
| Akamai          | 20940  |
| AWS CloudFront  | 16509  |
| Microsoft Azure | 8075   |

Addresses in these networks are **always allowed**, even when the country is
on the block list.

## GeoIP database

JustGeo uses a local MaxMind-compatible database (mmdb format) to map IP
addresses to countries. The database is **not** queried over the internet;
everything happens locally.

On the JustGeo page, the **GeoIP database** section shows:

- **Status** — *Up to date* (green), *Outdated* (yellow, older than 45 days),
  or *Unavailable* (red).
- **File age** — how many days old the database file is.
- **Reload database** — reloads the mmdb files, for example after a manual
  file update.

JustDNS automatically checks once a day whether the mmdb files on disk have
been updated and reloads them without a restart.

## Query log and Decision Trace

Blocked queries appear in the [query log](query-log.md) with a **JustGeo**
badge and a country flag. The detail view of a row shows the full Decision
Trace including the `geo_block` step and the detected country code.

## Interaction with other modules

JustGeo checks **after** the Response-IP filter and **after** blocklists and
phishing. If a domain is already blocked by another rule, JustGeo does not
come into play. Conversely, JustGeo can block a response that no other filter
flagged.

CNAME chains are already resolved by the pipeline; JustGeo sees the final IP
addresses.
