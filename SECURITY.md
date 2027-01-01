# Security Policy

## Supported Versions

JustDNS is a self-hosted project. Security patches are provided exclusively for the current stable release. Older versions do not receive security updates.

| Version | Supported |
| --- | --- |
| Latest Stable | Yes |
| Older versions | No |

Always keep your installation up to date. JustDNS includes a built-in one-click update system.

## Reporting a Vulnerability

**Do not open a public issue for security vulnerabilities.**

Report vulnerabilities privately through one of the following channels:

- **GitHub Private Vulnerability Reporting:** [Report a vulnerability](https://github.com/bonderaustriaAT/JustDNS/security/advisories/new)
- **Email:** justdns@justfuture.at

Include as much detail as possible: affected version, steps to reproduce, and potential impact.

## Response Timeline

| Step | Timeframe |
| --- | --- |
| Acknowledgement | Within 24 hours |
| Initial assessment | Within 48 hours |
| Critical severity fix | Within 48 hours |
| High severity fix | Within 7 days |
| Medium / Low severity fix | Next stable release |

## Disclosure Policy

We follow a coordinated disclosure process with a 60-day window. After reporting:

1. You receive an acknowledgement within 24 hours.
2. We assess the vulnerability and respond with a severity rating within 48 hours.
3. We develop and test a fix within the timeframes above.
4. Once the fix is released, we publish a security advisory.
5. After 60 days, or once the fix is released (whichever comes first), the vulnerability may be disclosed publicly.

We credit reporters by name in our advisories, unless you prefer to remain anonymous.

## Out of Scope

The following are not considered vulnerabilities in JustDNS:

- Misconfiguration of self-hosted deployments (open ports, missing reverse proxy, default credentials)
- Denial of service through excessive DNS query volume (infrastructure-level concern)
- Issues in third-party dependencies without a demonstrated exploit path in JustDNS

---

# Sicherheitsrichtlinie

## Unterstützte Versionen

JustDNS ist ein Self-Hosted-Projekt. Sicherheitsupdates gibt es ausschließlich für die aktuelle Stable-Version. Ältere Versionen werden nicht gepatcht.

| Version | Unterstützt |
| --- | --- |
| Aktuelle Stable | Ja |
| Ältere Versionen | Nein |

Halte deine Installation immer auf dem neuesten Stand. JustDNS bietet ein integriertes Ein-Klick-Update-System.

## Sicherheitslücke melden

**Bitte erstelle kein öffentliches Issue für Sicherheitslücken.**

Melde Schwachstellen vertraulich über einen der folgenden Wege:

- **GitHub Private Vulnerability Reporting:** [Schwachstelle melden](https://github.com/bonderaustriaAT/JustDNS/security/advisories/new)
- **E-Mail:** justdns@justfuture.at

Beschreibe die Lücke so genau wie möglich: betroffene Version, Schritte zur Reproduktion und mögliche Auswirkungen.

## Reaktionszeiten

| Schritt | Zeitrahmen |
| --- | --- |
| Bestätigung | Innerhalb von 24 Stunden |
| Erste Einschätzung | Innerhalb von 48 Stunden |
| Fix bei kritischer Schwere | Innerhalb von 48 Stunden |
| Fix bei hoher Schwere | Innerhalb von 7 Tagen |
| Fix bei mittlerer / niedriger Schwere | Nächstes Stable-Release |

## Offenlegung

Wir folgen einem koordinierten Offenlegungsprozess mit einem 60-Tage-Fenster. Nach der Meldung:

1. Du erhältst innerhalb von 24 Stunden eine Bestätigung.
2. Wir bewerten die Schwachstelle und antworten innerhalb von 48 Stunden mit einer Einstufung.
3. Wir entwickeln und testen einen Fix innerhalb der oben genannten Zeitrahmen.
4. Sobald der Fix veröffentlicht ist, erstellen wir ein Security Advisory.
5. Nach 60 Tagen oder sobald der Fix verfügbar ist (je nachdem, was zuerst eintritt), darf die Schwachstelle öffentlich gemacht werden.

Finder werden in unseren Advisories namentlich genannt, sofern sie nicht anonym bleiben möchten.

## Nicht im Geltungsbereich

Folgendes gilt nicht als Sicherheitslücke in JustDNS:

- Fehlkonfigurationen von Self-Hosted-Installationen (offene Ports, fehlender Reverse Proxy, Standard-Zugangsdaten)
- Denial-of-Service durch übermäßiges DNS-Abfragevolumen (Infrastruktur-Thema)
- Probleme in Drittanbieter-Abhängigkeiten ohne nachgewiesenen Angriffsweg in JustDNS
