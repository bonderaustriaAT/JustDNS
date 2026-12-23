# JustGeo

*Eine englische Fassung dieser Anleitung liegt in [justgeo.md](justgeo.md).*

DNS-Antworten enthalten IP-Adressen. **JustGeo** prueft jede aufgeloeste Adresse
gegen die GeoIP-Datenbank und blockt die gesamte Antwort, wenn das Land auf der
Sperrliste steht. So laesst sich z. B. unterbinden, dass ein Geraet Verbindungen
zu Servern in bestimmten Laendern aufbaut, ohne einzelne Domains kennen zu muessen.

Die **JustGeo**-Seite liegt im Menue unter *Schutz*, direkt nach *Phishing*.

## Wie es funktioniert

1. Ein Geraet fragt eine Domain an, JustDNS loest sie wie gewohnt auf.
2. Die Antwort enthaelt eine oder mehrere IP-Adressen (A und AAAA).
3. JustGeo schlaegt jede Adresse in der GeoIP-Datenbank nach und liest das Land.
4. Steht das Land auf der Sperrliste, wird die **gesamte Antwort** geblockt.
5. Private Adressen (LAN, Loopback) und CDN-geschuetzte Netze werden uebersprungen.
6. Gibt es keinen GeoIP-Eintrag fuer eine Adresse, wird sie durchgelassen (Fail-open).

Die Pruefung erfolgt **nach** dem Response-IP-Filter und **vor** der Auslieferung.

## Die Seite bedienen

- Ganz oben schaltet ein **Hauptschalter** JustGeo als Ganzes ein oder aus.
  Ist er aus, findet keine Laenderpruefung statt.
- Die **Weltkarte** zeigt alle Laender. Ein Klick auf ein Land schaltet es
  zwischen erlaubt (Standard) und geblockt (rot) um. Die Ansicht laesst sich
  per Segment zwischen *Geblockt* und *Erlaubt* umschalten.
- Unter der Karte erscheinen **Laender-Tags**: rote Chips mit dem Laendernamen
  und einem X zum Entfernen. Ueber das **Suchfeld** lassen sich Laender nach
  Name suchen und mit Klick zur Sperrliste hinzufuegen.

## Presets

Drei vorgefertigte Presets erleichtern den Einstieg:

- **Haeufige Threats** (RU, CN, IR, KP) — Laender mit hoher Threat-Aktivitaet.
- **Eingeschraenkte Regionen** (BY, SY, CU, VE, MM) — zusaetzliche Risikolaender.
- **Nur DACH + EU** — blockt alles ausserhalb der EU plus Schweiz, Liechtenstein,
  Island und Norwegen. Fuer Netze, die nur europaeische Dienste erreichen sollen.

Jedes Preset ist ein eigener Schalter. Es lassen sich mehrere kombinieren, und
einzelne Laender koennen danach manuell hinzugefuegt oder entfernt werden.

## CDN-Schutz

Grosse CDN-Anbieter liefern Inhalte ueber weltweit verteilte Knoten. Ohne
Schutz wuerde ein Server in einem geblockten Land den Zugriff auf z. B.
Cloudflare-gehostete Seiten sperren. JustGeo fuehrt deshalb eine
**CDN-Allow-Liste** mit den Netzwerken der groessten Anbieter:

| Anbieter       | ASN    |
| -------------- | ------ |
| Cloudflare     | 13335  |
| Google         | 15169  |
| Akamai         | 20940  |
| AWS CloudFront | 16509  |
| Microsoft Azure| 8075   |

Adressen in diesen Netzen werden **immer durchgelassen**, auch wenn das Land
auf der Sperrliste steht.

## GeoIP-Datenbank

JustGeo nutzt eine lokale MaxMind-kompatible Datenbank (mmdb-Format) fuer die
Zuordnung von IP-Adressen zu Laendern. Die Datenbank wird **nicht** ueber das
Internet abgefragt; alles geschieht lokal.

Auf der JustGeo-Seite zeigt der Bereich **GeoIP-Datenbank**:

- **Status** — *Aktuell* (gruen), *Veraltet* (gelb, aelter als 45 Tage) oder
  *Nicht verfuegbar* (rot).
- **Dateialter** — wie viele Tage die Datenbankdatei alt ist.
- **Datenbank neu laden** — laedt die mmdb-Dateien erneut ein, z. B. nach
  einem manuellen Update der Datei.

JustDNS prueft taeglich automatisch, ob die mmdb-Dateien auf der Festplatte
aktualisiert wurden, und laedt sie dann ohne Neustart neu.

## Protokoll und Decision Trace

Geblockte Anfragen erscheinen im [Protokoll](query-log.de.md) mit dem Badge
**JustGeo** und einer Laenderflagge. In der Detailansicht einer Zeile steht
der vollstaendige Decision Trace mit dem Schritt `geo_block` und dem erkannten
Laendercode.

## Zusammenspiel mit anderen Modulen

JustGeo prueft **nach** dem Response-IP-Filter und **nach** Blocklisten und
Phishing. Wenn eine Domain bereits durch eine andere Regel geblockt ist, kommt
JustGeo nicht mehr zum Zug. Umgekehrt kann JustGeo eine Antwort blocken, die
kein anderer Filter beanstandet hat.

CNAME-Ketten werden von der Pipeline bereits aufgeloest; JustGeo sieht die
finalen IP-Adressen.
