<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Glossary

*The German version of this guide is at [glossar.de.md](/guides/glossar/).*

Technical terms used in the documentation and in the dashboard, briefly
explained.

## A

**A record** — DNS record that points a domain name to an IPv4 address.

**AAAA record** — like an A record, but for IPv6 addresses.

**ASN** (Autonomous System Number) — unique number of a network on the
internet. Providers, data centres and large companies each have their own.

## B

**Block list** — file containing domain names that JustDNS blocks. Can be
maintained locally or subscribed from a URL.

**Block mode** — determines what JustDNS answers when a domain is blocked:
`NXDOMAIN` (domain does not exist), `0.0.0.0` (null IP) or a custom IP.

## C

**Cache** — temporary store for DNS answers. Already-resolved domains are
answered from the cache for the duration of their TTL, without asking the
upstream again.

**CIDR** (Classless Inter-Domain Routing) — notation for IP ranges, e.g.
`192.168.1.0/24` for all addresses from `192.168.1.0` to `192.168.1.255`.

**CNAME** (Canonical Name) — DNS record that points a domain name as an alias
to another. JustDNS can uncloak CNAME chains to detect trackers hidden behind
custom subdomains.

## D

**DHCP** (Dynamic Host Configuration Protocol) — automatically assigns IP
addresses to devices on the network. JustDHCP is the optional DHCP module in
JustDNS.

**DNS** (Domain Name System) — translates domain names (e.g. `example.com`)
into IP addresses. JustDNS is a DNS server that filters along the way.

**DNSSEC** (DNS Security Extensions) — cryptographic signatures on DNS
answers that detect forgery. JustDNS can validate DNSSEC signatures from
upstream answers.

**DoH** (DNS over HTTPS) — encrypted DNS queries over HTTPS (port 443 or
8443). Protects against eavesdropping on the network.

**DoT** (DNS over TLS) — encrypted DNS queries over TLS (port 853). Like
DoH, but a dedicated protocol instead of HTTP.

## F

**Allow list** — domains that are never blocked, even when they appear on a
block list. Takes priority over block lists.

## G

**GeoIP** — mapping of IP addresses to countries using a database. JustDNS
uses GeoIP for the world map and for JustGeo.

## H

**HA** (High Availability) — cluster of multiple JustDNS instances that
synchronise with each other. If one fails, the others take over.

## N

**NRD** (Newly Registered Domains) — freshly registered domain names. Many
are used for phishing, malware or spam. JustDNS can block NRDs automatically.

**NXDOMAIN** — DNS answer meaning "this domain does not exist." JustDNS can
use NXDOMAIN as the block mode.

## P

**PTR record** — DNS record for reverse resolution: from an IP address back
to the domain name.

**Punycode** — encoding for domain names with special characters (e.g.
`münchen.de` → `xn--mnchen-3ya.de`). JustDNS shows both forms.

## R

**Rewrite** — DNS rewrite: JustDNS answers with a custom IP instead of the
real one. Useful for local services or split DNS.

## S

**Serve Stale** — JustDNS continues to serve expired cache entries briefly
when the upstream does not respond, instead of returning an error.

## T

**TLS** (Transport Layer Security) — encryption protocol. JustDNS uses TLS
for DoT, DoH and the dashboard (HTTPS).

**TTL** (Time to Live) — validity period of a DNS answer in seconds. After
it expires, JustDNS asks the upstream again.

## U

**Upstream** — the DNS server JustDNS forwards queries to when the domain is
not blocked or cached. Can be encrypted (DoT/DoH) or plain.
