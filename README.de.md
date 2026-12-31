<p align="center"><img src="docs/assets/logo.svg" width="120" alt="JustDNS-Logo"></p>

<h1 align="center">JustDNS</h1>

**Sieh, welche Firmen deine Geräte kontaktieren, und blocke sie. Selbst gehostetes DNS, ohne Cloud.**

<p align="center">
  <a href="https://www.justdns.justfuture.at"><img src="https://img.shields.io/badge/Website-www.justdns.justfuture.at-0e1a1a?style=for-the-badge&labelColor=3fd69a" alt="Website von JustDNS"></a>
  <a href="https://discord.gg/nbGQkjyz8B"><img src="https://img.shields.io/badge/Discord-Zur_Community-5865F2?style=for-the-badge&logo=discord&logoColor=white" alt="JustDNS auf Discord"></a>
</p>

[![Release](https://img.shields.io/github/v/tag/bonderaustriaAT/JustDNS?label=release&sort=semver&color=2ea043)](https://github.com/bonderaustriaAT/JustDNS/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/bonderaustriaAT/JustDNS/image.yml?event=push&label=build)](https://github.com/bonderaustriaAT/JustDNS/actions/workflows/image.yml)
[![Container](https://img.shields.io/badge/container-ghcr.io-2496ED?logo=docker&logoColor=white)](https://github.com/bonderaustriaAT/JustDNS/pkgs/container/justdns)
[![License](https://img.shields.io/badge/license-AGPL--3.0-blue)](LICENSE)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-dea584?logo=rust&logoColor=white)](https://www.rust-lang.org)

*Auf Englisch lesen: [README.md](README.md).*

JustDNS ist ein filternder DNS-Resolver, den du selbst betreibst. Richte deinen
Router darauf aus, und jede Namensauflösung aller Geräte läuft durch eine Stelle. Was
es abhebt: Es listet nicht nur die geblockten Domains auf, sondern ordnet sie in
Klartext den **Firmen hinter den Namen** zu (dieser Fernseher hat heute 240-mal Google
kontaktiert) und zeigt auf einer Offline-Weltkarte, wohin Antworten auflösen.
Deine Blocklisten entscheiden, was geblockt wird, den Rest beantworten deine
gewählten Upstream-Server über eine verschlüsselte Verbindung, und nichts verlässt deine
Maschine: keine Konten, keine Cloud.

> Status: aktiv in Entwicklung. Einstellungen und Details können sich zwischen
> Versionen noch ändern; der [Änderungsverlauf](CHANGELOG.de.md) listet jede Änderung.

<p align="center">
  <img src="docs/assets/dashboard.jpg" alt="Die JustDNS-Übersicht: eine 24-Stunden-Tagesuhr aus erlaubten und geblockten Anfragen, die aktivsten Geräte und die am häufigsten geblockten Domains" width="820">
</p>

<p align="center">
  <img src="docs/assets/privacy-dashboard.jpg" alt="Das Privacy-Dashboard: welche Firmen jedes Gerät kontaktiert, der geblockte Anteil und eine Aufschlüsselung pro Gerät" width="820">
</p>

<p align="center">
  <img src="docs/assets/world-map.jpg" alt="Eine Offline-Weltkarte, die jedes Land danach einfärbt, wie viele Antworten dorthin auflösten, samt der Netze (ASN) dahinter" width="820">
</p>

## Highlights

- **Sieh, welche Firmen deine Geräte kontaktieren.** Ein Privacy-Dashboard ordnet
  jede Anfrage der Firma dahinter zu (Werbung, Analyse, Social Media,
  Fingerprinting), mit Aufschlüsselung pro Gerät und einer Weltkarte, wohin
  Antworten auflösen. Ein Klick blockt eine Firma überall oder nur für ein
  einzelnes Gerät. Dazu eine **DACH-Trackerliste** (INFOnline/IVW, ÖWA), die
  internationale Listen kaum abdecken.
- **Blockt Werbung, Tracker und Malware** über Blocklisten deiner Wahl, etwa die
  kuratierten [Hagezi](https://github.com/hagezi/dns-blocklists)-Listen aus dem
  Katalog. Geblockt wird erst, wenn du eine Liste einschaltest. Ergänze jederzeit
  eigene Block- und Freigabe-Einträge oder Listen-Abos und gib jedem **Gerät oder
  jeder Gruppe** eigene Regeln obendrauf.
- **Blockt schlechte Antworten, nicht nur schlechte Namen.** Eine Response-IP-Liste
  verwirft jede Antwort, die auf eine bekannte Schad-Adresse zeigt (IPv4 und CIDR),
  sodass ein Name mit bösartiger Adresse auch dann gestoppt wird, wenn er selbst auf
  keiner Liste steht. Mit der **JustDNS Threat-IPs**-Liste aus unserem eigenen
  Honeypot-Netz, und eigene IP-Listen lassen sich per URL einbinden.
- **Läuft als Cluster statt als Single Point of Failure.** Vernetze **bis zu acht
  gleichberechtigte Knoten** im Mesh, die synchron bleiben — was du auf einem
  Knoten änderst, fließt zu allen anderen. Nimm einen zum Neustarten oder Aktualisieren
  vom Netz, ohne dass es jemand merkt, und ein **rollendes Cluster-Update** hebt
  jeden Knoten einzeln auf eine neue Version — ohne DNS-Ausfall. Standardmäßig aus;
  schalte es ein, wenn du es brauchst.
- **Privat von Anfang an.** Standardmäßig datenschutzfreundliche Upstream-Server aus der EU
  (DNS4EU, Quad9) über **DNS-over-TLS**, um die Wette abgefragt. Nutze eigene
  Upstream-Server — Klartext, DoT oder DoH — oder wähle ein Profil **Privatsphäre /
  Ausgewogen / Tempo**.
- **Schnell.** Ein Antwort-Cache mit Vorab-Erneuerung und Serve-Stale sowie warme
  verschlüsselte Verbindungen halten wiederholte Anfragen nahezu sofort.
- **Lokale Rewrites.** Eigene Namen aus festen Adressen beantworten (A / AAAA) —
  praktisch für ein NAS, eine Homelab-Kiste oder Split-Horizon.
- **Safe Search.** Google, YouTube, Bing und DuckDuckGo netzweit auf ihre
  gefilterten Endpunkte zwingen.
- **Alles im Blick.** Ein Live-Dashboard und ein durchsuchbares Anfrage-Protokoll
  (was gefragt wurde, von welchem Gerät, wie es beantwortet wurde und worauf es
  auflöste).
- **Home Assistant.** Eine HACS-Integration zeigt Anfragen, Blocks und den Zustand der
  Nodes in Home Assistant und bringt Schutz-Schalter, Pause-Buttons und Dienste für
  Automationen, angemeldet mit einem widerrufbaren API-Token. Siehe
  [Home Assistant](docs/guides/home-assistant.de.md).
- **Richtlinien pro Gerät & Gruppe.** Gib einem einzelnen Gerät oder einer ganzen
  Gruppe eigene Blocklisten sowie Block- und Freigabe-Regeln. Die Regeln stapeln sich —
  globale Vorgabe → Gruppe → Gerät — du stellst also nur ein, was abweicht.
- **Gehärtet für den echten Betrieb.** DNSSEC-Validierung, Benutzerkonten mit
  **Rollen und Zwei-Faktor-Anmeldung (TOTP)** und jedes Geheimnis (Passwort-Hashes,
  TOTP-Schlüssel, Wiederherstellungscodes) **verschlüsselt gespeichert**. Ein
  benannter TLS-Zertifikatsspeicher bedient Dashboard, Modul-Webserver und
  verschlüsseltes DNS.
- **Geführte Einrichtung.** Ein Assistent beim ersten Start führt durch
  Administratorkonto, Upstream-Server und Aufbewahrung. Oberfläche auf **Deutsch und
  Englisch**.

## Ein Blick hinein

<table>
  <tr>
    <td width="33%" valign="top">
      <img src="docs/assets/query-log.jpg" alt="Das Protokoll mit Quell-Filtern"><br>
      <sub><b>Protokoll</b>: jede Anfrage, welches Gerät fragte und wie sie beantwortet wurde, mit Live-Filtern.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/blocked-services.jpg" alt="Der Katalog unter Dienste blocken"><br>
      <sub><b>Dienste blocken</b>: ganze Dienste (TikTok, YouTube, …) global oder pro Gerät abschalten.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/settings-notifications.jpg" alt="Der Einstellungsabschnitt Benachrichtigungen"><br>
      <sub><b>Benachrichtigungen</b>: Webhook-Benachrichtigungen bei Node-Ausfall, Update, ablaufendem Zertifikat, Geräte-Spike oder einem beobachteten Land oder Netz.</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <img src="docs/assets/devices.jpg" alt="Die Geräte-Seite mit dem geblockten Anteil je Gerät der letzten 24 Stunden"><br>
      <sub><b>Geräte</b>: jedes Gerät mit seinen Anfragen und dem geblockten Anteil der letzten 24 Stunden.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/lists.jpg" alt="Die fertigen Blocklisten mit den Treffern von heute je aktiver Liste"><br>
      <sub><b>Blocklisten</b>: fertige Listen per Klick aktivieren, jede aktive Liste zeigt ihre Treffer von heute.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/dashboard-dark.jpg" alt="Die Übersicht im dunklen Theme"><br>
      <sub><b>Dunkles Theme</b>: helles und dunkles Theme, folgt dem System oder per Hand gewählt.</sub>
    </td>
  </tr>
</table>

## Im Vergleich

JustDNS spielt in derselben Liga wie Pi-hole, AdGuard Home, Node64 und Numa.
Hier sind die Unterschiede. Node64 ist ein Mehrzweck-Homeserver; DNS64 ist eines
von vielen Modulen und setzt eine eigene Node64-Installation voraus. Numa ist
ein Rust-basierter DNS-Resolver mit Caching, Werbeblocker und lokalem
Service-Proxy (.numa-Domains).

| | **JustDNS** | **Pi-hole** | **AdGuard Home** | **Node64 DNS64** | **Numa** |
|---|---|---|---|---|---|
| **Sichtbarkeit und Kontrolle** | | | | | |
| Firmen-Privacy-Dashboard + Weltkarte | ✅ | ❌ | ❌ | ❌ | ❌ |
| Firmen mit einem Klick sperren | ✅ global oder pro Geraet | ❌ | ❌ | ❌ | ❌ |
| Phishing-Erkennung + Seitenanalyse | ✅ Echtzeit | ❌ | ❌ | ❌ | ❌ |
| Response-IP-Blocklisten (IPv4 + CIDR) | ✅ + eigene Threat-IPs | ❌ | ❌ | ❌ | ❌ |
| **DNS-Filterung** | | | | | |
| Blocklisten-Katalog | ✅ | ✅ | ✅ | ✅ | ⚠️ Hagezi Pro fest |
| Pro-Geraet-/Gruppen-Regeln | ✅ | ⚠️ eingeschraenkt | ✅ | ✅ | ⚠️ CIDR, nur Config |
| Zeitplaene (zeitgesteuerte Regeln) | ✅ | ❌ | ✅ | ❌ | ❌ |
| Verschluesselter Upstream (DoT/DoH) | ✅ Standard | ⚠️ Zusatz | ✅ | ✅ | ✅ DoT/DoH/ODoH |
| DNSSEC-Validierung | ✅ | ✅ | ✅ | ✅ | ⚠️ nur rekursiv |
| Lokale DNS-Zonen (SOA, MX, SRV) | ✅ JustZone | ❌ | ❌ | ✅ | ❌ |
| DHCP-Server | ✅ | ✅ | ✅ | ✅ | ❌ |
| **Hochverfuegbarkeit** | | | | | |
| Natives Multi-Node HA | ✅ Mesh, bis zu 8 Nodes | ⚠️ Drittanbieter | ❌ | ⚠️ Sync ohne Failover | ❌ |
| Rolling Update ohne DNS-Ausfall | ✅ | ❌ | ✅ | ✅ | ❌ |
| **Sicherheit** | | | | | |
| Benutzer + Rollen + TOTP | ✅ | ⚠️ ein Passwort | ❌ | ✅ | ⚠️ Token, keine Rollen |
| Secrets verschluesselt gespeichert | ✅ | ❌ | ❌ | ✅ | ❌ |
| **Eingebaute Module** | | | | | |
| Reverse Proxy + lokale CA | ✅ JustPort | ❌ | ❌ | ✅ | ⚠️ .numa-Proxy + lokale CA |
| SSH im Browser | ✅ JustConnect | ❌ | ❌ | ❌ | ❌ |
| ACME / Let's Encrypt | ✅ JustACME | ❌ | ❌ | ✅ | ❌ |
| Home Assistant Integration | ✅ | ❌ | ✅ | ✅ | ❌ |
| **Plattform** | | | | | |
| Komplett deutsche UI + Handbuch | ✅ | ⚠️ teilweise | ⚠️ teilweise | ✅ | ❌ |
| Ein-Klick-Update | ✅ | ⚠️ CLI | ✅ | ✅ | ❌ |
| Open Source | ✅ AGPL-3.0 | ✅ EUPL | ✅ GPL-3.0 | ✅ Apache-2.0 | ✅ MIT |
| Cloud-frei, kein Account | ✅ | ✅ | ✅ | ⚠️ opt. ipv64-Key | ✅ |

Alle fuenf sind solide Projekte. Pi-hole und AdGuard Home haben die groessten
Communities und die laengste Historie. Numa ist ein schlankes Rust-Einzelbinary
fuer Entwickler und lokales Service-Routing. Greif zu JustDNS, wenn du **natives
HA mit Failover ueber bis zu acht Knoten** willst, echte Konten und
Zwei-Faktor-Anmeldung, verschluesselte Secrets und eine durchgaengig deutsche
Oberflaeche.

## Schnellstart (Docker)

Empfohlen ist das Zwei-Container-Bundle in [`deploy/`](deploy): der **Resolver +
Web-UI** plus ein kleines **Updater-Sidecar**, das One-Click-Updates aus dem
Dashboard ermöglicht. Der Hauptprozess fasst den Docker-Socket nie an — nur das
Sidecar —, damit das Aktualisieren sicher bleibt. Beide Images kommen aus der öffentlichen
GitHub Container Registry, es ist also nichts zu bauen.

**Voraussetzung:** Docker Engine mit Compose-Plugin. Falls noch nicht installiert,
folge der offiziellen Anleitung für dein System:
[Debian](https://docs.docker.com/engine/install/debian/),
[Ubuntu](https://docs.docker.com/engine/install/ubuntu/),
[andere Linux-Distributionen](https://docs.docker.com/engine/install/).
Danach die [Schritte nach der Installation](https://docs.docker.com/engine/install/linux-postinstall/)
(Docker ohne `sudo`, Start beim Booten). Prüfen mit `docker compose version`.

Aus einem Checkout dieses Repositorys:

```bash
cd deploy
cp .env.example .env     # optional: Version festnageln, Metrics-Token setzen
docker compose up -d
```

Die `docker-compose.yml` im Wurzelverzeichnis ist dieselbe Datei (mit Updater), `docker compose up -d`
geht also auch direkt dort. Nur einen der beiden Wege nutzen, beide heißen `justdns`.

Kein Checkout? Hol dir die zwei Dateien direkt von GitHub und starte sie irgendwo:

```bash
mkdir justdns && cd justdns
curl -fsSL https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/docker-compose.yml -o docker-compose.yml
curl -fsSL https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/.env.example -o .env
docker compose up -d
```

Dann **https://<dein-host>:9443** öffnen, der Einrichtungs-Assistent übernimmt ab
hier. Neuinstallationen liefern das Dashboard über HTTPS aus; das selbstsignierte
Zertifikat löst einmalig eine Browser-Warnung aus, **http://<dein-host>:8080** leitet
dorthin um. Richte das DNS eines Geräts (oder deines Routers) auf die IP des Hosts, um
loszulegen. Öffne den Assistenten direkt aus deinem lokalen Netz: Über einen Reverse
Proxy wird die Ersteinrichtung abgelehnt, außer du setzt `JUSTDNS_TRUST_PROXY_SETUP=true`.

Der Zustand (Protokoll, Konfiguration, Konten, Listen, Geräte, Zeitpläne und Caches)
liegt im Volume `justdns-data`, der Schlüssel für die Verschlüsselung im eigenen
Volume `justdns-keys`. Beide überstehen Neustarts und Updates; sichere das
Schlüssel-Volume getrennt. Ab hier ist Aktualisieren ein Klick auf der *System*-Seite des
Dashboards: Der Updater prüft, dass die neue Version gesund startet, und rollt sonst
auf die vorige zurück. Siehe [JustDNS aktualisieren](docs/guides/updates.de.md).

> **Einzelner Container (ohne In-App-Updates).** Wenn du nur den Resolver willst und
> selbst aktualisierst, kannst du nur das eine Image starten — dann ist das
> One-Click-Update aber nicht verfügbar, weil es das Sidecar braucht:
>
> ```bash
> docker run -d --name justdns -p 53:53/udp -p 53:53/tcp -p 8080:8080/tcp -p 9443:9443/tcp -v justdns-data:/data -v justdns-keys:/keys ghcr.io/bonderaustriaat/justdns:latest
> ```

### Docker Hub

Das Resolver-Image wird zusätzlich auf Docker Hub veröffentlicht, unter
[`bonderosa/justdns`](https://hub.docker.com/r/bonderosa/justdns). Es wird aus
demselben Build gespiegelt (identischer Digest), du kannst also aus der Registry
ziehen, die dir lieber ist. Einzelner Container:

```bash
docker run -d --name justdns -p 53:53/udp -p 53:53/tcp -p 8080:8080/tcp -p 9443:9443/tcp -v justdns-data:/data -v justdns-keys:/keys docker.io/bonderosa/justdns:latest
```

Für das Zwei-Container-Bundle über Docker Hub zeigst du das App-Image in deiner
`.env` dorthin:

```bash
JUSTDNS_IMAGE=docker.io/bonderosa/justdns
```

Das Updater-Sidecar bleibt in der GitHub Container Registry, und die One-Click-Updates
funktionieren weiter: Der Updater liest die GitHub-Release-Tags und zieht das passende
App-Image aus der Registry, die `JUSTDNS_IMAGE` nennt.

ghcr.io bleibt die primäre Registry und der Standard. Docker Hub begrenzt die Pull-Rate
für anonyme Nutzer (aktuell 100 Pulls pro 6 Stunden pro IP-Adresse); das reicht für eine
normale Installation locker, und mit einem kostenlosen Docker-Login steigt sie auf 200.

### Raspberry Pi

JustDNS läuft auf dem Raspberry Pi, und zwar mit einem **64-bit-Betriebssystem**
(Raspberry Pi OS Lite (64-bit)). Die Images gibt es für `linux/amd64` und
`linux/arm64`, Docker holt automatisch die passende Variante, und das Update per
Klick funktioniert wie überall. Ein 32-bit-System wird nicht unterstützt.

| Modell | Einschätzung |
|---|---|
| Pi 5, Pi 500, CM5 | Empfohlen |
| Pi 4, Pi 400, CM4 (ab 2 GB) | Empfohlen |
| Pi 4 (1 GB), Pi 3 B, Pi 3 B+ | Läuft, aber knapp, für kleine Haushalte |
| Pi Zero 2 W | Nicht unterstützt, zu wenig RAM (512 MB) |
| Pi 1, Zero, Zero W, Pi 2 B v1.1 | Nicht möglich, kein 64-bit |

Schritt für Schritt vom leeren Pi bis zum laufenden Filter:
[JustDNS auf dem Raspberry Pi](docs/guides/raspberry-pi.de.md).

## Konfiguration

Nach der Einrichtung ist alles über die Weboberfläche konfigurierbar. Einiges
wird beim Start über Umgebungsvariablen gesetzt:

| Variable | Standard | Wirkung |
|---|---|---|
| `JUSTDNS_LISTEN` | `[::]:53` | Adresse/Port, auf dem der DNS-Server lauscht (Dual-Stack im Container) |
| `JUSTDNS_WEB_LISTEN` | `0.0.0.0:8080` | Adresse/Port für Weboberfläche und API (leitet auf HTTPS um) |
| `JUSTDNS_WEB_HTTPS_LISTEN` | `0.0.0.0:9443` | Dashboard über HTTPS, bei Neuinstallation an |
| `JUSTDNS_IPV6` | `false` | AAAA-Anfragen (IPv6) beantworten |
| `JUSTDNS_CACHE_CAPACITY` | `10000` | Maximale Anzahl zwischengespeicherter Antworten |
| `JUSTDNS_UPSTREAMS` | *(EU-Standard)* | Kommagetrennte Klartext-Upstream-Server (`ip` oder `ip:port`) statt der mitgelieferten, praktisch, um auf einen lokalen Upstream-Server zu zeigen |
| `JUSTDNS_DNSSEC` | `false` | DNSSEC der Upstream-Antworten validieren (die Compose-Datei setzt `true`) |
| `JUSTDNS_TRUST_PROXY_SETUP` | `false` | Ersteinrichtung über einen Reverse Proxy erlauben |

Alle unterstützten Variablen samt Standardwert stehen in
[JustDNS in Docker betreiben](docs/docker.md#configuration) (Englisch).

Der DNS-Server bindet eine einzelne Adresse. Das Image setzt `[::]:53`
(Dual-Stack), lauscht also auf IPv4 und IPv6 gleichzeitig. Um ihn auf ein
Interface zu beschränken, setze `JUSTDNS_LISTEN` auf dessen Adresse, etwa
`192.168.1.5:53`. Es wird eine Bind-Adresse unterstützt, also entweder die
Wildcard (alle Interfaces) oder eine bestimmte Adresse.

Der dauerhafte Zustand liegt im Image unter `/data` (`JUSTDNS_DATA_DIR`): Datenbank,
`config.json`, Konten, Listen, Geräte, Zeitpläne, Audit-Log, Berichte, Zertifikate und
HA-Zustand, dazu eine Datenformat-Markierung (`.justdns-format`). Der Hauptschlüssel
liegt unter `/keys`. Einmal gesetzt, ist die Konfigurationsdatei die maßgebliche
Quelle: Die Umgebung befüllt nur den ersten Start, und beim Speichern einer
Einstellung ändern sich nur die mitgeschickten Felder.

## Aus dem Quellcode bauen

Benötigt eine Rust-Toolchain (Edition 2024, rustc ≥ 1.85) und Node.js für die
Weboberfläche. Die UI wird zuerst gebaut und in die Binärdatei eingebettet:

```bash
npm --prefix crates/justdns-web/ui ci
npm --prefix crates/justdns-web/ui run build
cargo build --release --bin justdns
```

Die Release-Binärdatei ist eigenständig (TLS-Wurzelzertifikate sind einkompiliert).
Oder nutze einfach das `Dockerfile`, das beide Schritte für dich erledigt.

## Wie es funktioniert

Jede Anfrage läuft durch eine einzige Pipeline: Zuerst hat ein lokaler
**Rewrite** Vorrang, dann die **Block**-Prüfung (ein Name, den die Richtlinie oder der
Phishing-Schutz blockt, wird vor jeder Auflösung abgelehnt), dann **Safe Search**, der
**Cache** und schließlich die **Upstream**-Server über die gewählte
Übertragungsart. Aufgelöste Antworten werden noch einmal geprüft: Ein CNAME auf einen
geblockten Tracker und eine Antwort-Adresse auf einer Response-IP-Liste werden
ebenfalls geblockt. Jede behandelte Anfrage wird in einem lokalen
DuckDB-Protokoll festgehalten, das das Dashboard speist — und die Maschine nie
verlässt.

## Anleitungen

Schritt-für-Schritt-Anleitungen zu jedem Feature, in Klartext (Deutsch und
Englisch), liegen im **[Handbuch](docs/README.de.md)** ([English](docs/README.md)).
Neu bei JustDNS? Starte mit der [Ersteinrichtung](docs/guides/setup.de.md), dann
[die Übersicht](docs/guides/overview.de.md).

## Fahrplan & Änderungsverlauf

- Wohin sich JustDNS entwickelt: [ROADMAP.de.md](ROADMAP.de.md)
  ([English](ROADMAP.md)).
- Was in jeder Version neu ist: [CHANGELOG.de.md](CHANGELOG.de.md)
  ([English](CHANGELOG.md)).

## Community

Fragen, Ideen oder Lust zu sehen, was andere damit machen? Komm auf unseren
[Discord](https://discord.gg/nbGQkjyz8B). Der Link steht auch in der Fußzeile des
Dashboards und auf der Anmeldeseite.

Ihr könnt uns bei Fragen oder Anregungen auch gerne eine Mail senden an
[justdns@justfuture.at](mailto:justdns@justfuture.at).

## Mitstreiter gesucht

JustDNS ist ein junges Projekt und wir freuen uns ehrlich über jede Hilfe. Ob
Bugfix, neues Feature, bessere Doku oder eine Übersetzung — Beiträge sind herzlich
willkommen. Wirf einen Blick in die
[offenen Issues](https://github.com/bonderaustriaAT/JustDNS/issues), öffne ein
neues für eine Idee, oder lies [CONTRIBUTING.md](CONTRIBUTING.md) für den Einstieg.
Kein Coder? Ein Stern, ein Fehlerbericht oder schlichtes Feedback hilft genauso. 😉

## Einsatz von KI

Die UI wurde großteils mit KI entwickelt, und auch die Doku wurde zu Großteilen mit KI generiert.
Auch in der übrigen Entwicklung setzen wir KI ein. Jeder Code, ob nur ein Snippet oder ein
größerer Block, wird dabei **immer** von den Entwicklern überprüft, bevor er ins Projekt kommt.

## Lizenz

[AGPL-3.0-or-later](LICENSE). Beiträge werden unter derselben Lizenz angenommen;
siehe [CONTRIBUTING.md](CONTRIBUTING.md).
