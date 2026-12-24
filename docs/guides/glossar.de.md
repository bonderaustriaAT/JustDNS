<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Glossar

*The English version of this guide is at [glossary.md](/en/guides/glossary/).*

Fachbegriffe, die in der Dokumentation und im Dashboard auftauchen, kurz
erklärt.

## A

**A-Record** — DNS-Eintrag, der einen Domainnamen auf eine IPv4-Adresse zeigt.

**AAAA-Record** — wie A-Record, aber für IPv6-Adressen.

**ASN** (Autonomous System Number) — eindeutige Nummer eines Netzwerks im
Internet. Provider, Rechenzentren und große Firmen haben jeweils eine eigene.

## B

**Blockliste** — Datei mit Domainnamen, die JustDNS sperrt. Kann lokal
gepflegt oder als Abo von einer URL bezogen werden.

**Blockmodus** — bestimmt, was JustDNS antwortet, wenn eine Domain geblockt
wird: `NXDOMAIN` (Domain existiert nicht), `0.0.0.0` (Null-IP) oder eine
eigene IP.

## C

**Cache** — Zwischenspeicher für DNS-Antworten. Bereits aufgelöste Domains
werden für die Dauer ihrer TTL aus dem Cache beantwortet, ohne den Upstream
erneut zu fragen.

**CIDR** (Classless Inter-Domain Routing) — Schreibweise für IP-Bereiche,
z. B. `192.168.1.0/24` für alle Adressen von `192.168.1.0` bis
`192.168.1.255`.

**CNAME** (Canonical Name) — DNS-Eintrag, der einen Domainnamen als Alias auf
einen anderen zeigt. JustDNS kann CNAME-Ketten entschleiern (Uncloaking), um
Tracker hinter eigenen Subdomains zu erkennen.

## D

**DHCP** (Dynamic Host Configuration Protocol) — vergibt IP-Adressen
automatisch an Geräte im Netz. JustDHCP ist das optionale DHCP-Modul von
JustDNS.

**DNS** (Domain Name System) — übersetzt Domainnamen (z. B. `example.com`) in
IP-Adressen. JustDNS ist ein DNS-Server, der dabei filtert.

**DNSSEC** (DNS Security Extensions) — kryptographische Signaturen auf
DNS-Antworten, die Fälschung erkennen. JustDNS kann DNSSEC-Signaturen der
Upstream-Antworten prüfen.

**DoH** (DNS over HTTPS) — verschlüsselte DNS-Anfragen über HTTPS (Port 443
oder 8443). Schützt vor Mitlesen im Netz.

**DoT** (DNS over TLS) — verschlüsselte DNS-Anfragen über TLS (Port 853).
Wie DoH, aber ein eigenes Protokoll statt HTTP.

## F

**Freigabeliste** — Domains, die nie geblockt werden, auch wenn sie auf einer
Blockliste stehen. Hat Vorrang vor Blocklisten.

## G

**GeoIP** — Zuordnung von IP-Adressen zu Ländern anhand einer Datenbank.
JustDNS nutzt GeoIP für die Weltkarte und für JustGeo.

## H

**HA** (High Availability) — Cluster aus mehreren JustDNS-Instanzen, die
sich synchronisieren. Fällt eine aus, übernehmen die anderen.

## N

**NRD** (Newly Registered Domains) — frisch registrierte Domainnamen.
Viele davon werden für Phishing, Malware oder Spam genutzt. JustDNS kann
NRDs automatisch sperren.

**NXDOMAIN** — DNS-Antwort: "Diese Domain existiert nicht." JustDNS kann
NXDOMAIN als Blockmodus verwenden.

## P

**PTR-Record** — DNS-Eintrag für die Rückauflösung: von einer IP-Adresse
zurück zum Domainnamen.

**Punycode** — Kodierung für Domainnamen mit Sonderzeichen (z. B.
`münchen.de` → `xn--mnchen-3ya.de`). JustDNS zeigt beide Formen.

## R

**Rewrite** — DNS-Umschreibung: JustDNS antwortet mit einer eigenen IP statt
der echten. Nützlich für lokale Dienste oder Split-DNS.

## S

**Serve Stale** — JustDNS liefert abgelaufene Cache-Einträge kurzzeitig
weiter, wenn der Upstream nicht antwortet, statt mit einem Fehler.

## T

**TLS** (Transport Layer Security) — Verschlüsselungsprotokoll. JustDNS
nutzt TLS für DoT, DoH und das Dashboard (HTTPS).

**TTL** (Time to Live) — Gültigkeitsdauer einer DNS-Antwort in Sekunden.
Nach Ablauf fragt JustDNS den Upstream erneut.

## U

**Upstream** — der DNS-Server, an den JustDNS Anfragen weiterleitet, wenn die
Domain nicht geblockt oder im Cache ist. Kann verschlüsselt (DoT/DoH) oder
unverschlüsselt sein.
