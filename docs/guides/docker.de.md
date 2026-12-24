<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# JustDNS in Docker betreiben

*Eine englische Fassung dieser Anleitung liegt in [docker.md](docker.md).*

JustDNS kommt als fertiges Container-Image: ein kleines Debian-Image mit dem
Programm `justdns`, der eingebauten Weboberfläche und den mitgelieferten
GeoIP-Datenbanken, die ohne Netz auskommen. Es nimmt DNS auf UDP und TCP Port 53
entgegen und leitet an die EU-Upstream-Server per DoT weiter, solange du nichts
anderes einstellst.

Images:

- `ghcr.io/bonderaustriaat/justdns` (GitHub Container Registry, der Standard)
- `docker.io/bonderosa/justdns` (Spiegel auf Docker Hub, derselbe Build)
- `ghcr.io/bonderaustriaat/justdns-updater` (Updater-Sidecar für das Update per Klick)

Beide Images sind multi-arch (`linux/amd64`, `linux/arm64`); Docker holt die
passende Variante von selbst. Für den Raspberry Pi siehe
[JustDNS auf dem Raspberry Pi](raspberry-pi.de.md).

**Voraussetzung:** Docker Engine mit Compose-Plugin. Ist es noch nicht
installiert, folge der offiziellen Anleitung für dein System:
[Debian](https://docs.docker.com/engine/install/debian/),
[Ubuntu](https://docs.docker.com/engine/install/ubuntu/),
[andere Linux-Distributionen](https://docs.docker.com/engine/install/).
Danach lohnen sich die
[Schritte nach der Installation](https://docs.docker.com/engine/install/linux-postinstall/)
(Docker ohne `sudo`, Start beim Hochfahren). Prüfen mit `docker compose version`.

## Empfohlen: das Compose-Paket

Der Ordner [`deploy/`](https://github.com/bonderaustriaAT/JustDNS/tree/main/deploy)
enthält die offizielle Installation: den Resolver samt Updater-Sidecar, der als
einziger Container den Docker-Socket bekommt. Siehe auch den
[Schnellstart in der README](https://github.com/bonderaustriaAT/JustDNS#quick-start-docker).

```sh
cd deploy
cp .env.example .env
docker compose up -d
```

Die mitgelieferte Compose-Datei nutzt `network_mode: host`: der Container teilt
sich den Netzwerk-Stack des Hosts, Port-Mappings entfallen, und im Protokoll steht
die echte Adresse jedes Geräts, bei IPv4 wie bei IPv6.

## Einzelner Container

```sh
docker run -d --name justdns \
  -p 53:53/udp -p 53:53/tcp -p 8080:8080/tcp -p 9443:9443/tcp \
  -v justdns-data:/data -v justdns-keys:/keys \
  ghcr.io/bonderaustriaat/justdns:latest
```

Neue Installationen liefern das Dashboard ab Werk per HTTPS auf Port `9443` aus und
leiten HTTP (`8080`) dorthin um. Oeffne <https://localhost:9443> (die Warnung zum
selbst ausgestellten Zertifikat einmal bestätigen) oder <http://localhost:8080>
(leitet automatisch weiter). Ohne den Sidecar steht das Update per Klick im
Dashboard nicht zur Verfügung.

Hänge immer beide Volumes ein:

- `/data` enthält das Anfrage-Protokoll, die Konfiguration, Konten, Listen,
  Geräte, Gruppen, Zeitpläne, das Audit-Log, Berichte, Zertifikate, den
  HA-Zustand und die Diagnose-Protokolle. Eine Format-Markierung
  (`/data/.justdns-format`) sorgt dafür, dass eine ältere Version nicht auf
  Daten startet, die eine neuere geschrieben hat.
- `/keys` enthält den Hauptschlüssel für die Verschlüsselung im Ruhezustand
  (`master.key`), mit Absicht getrennt von den Daten. Er entsteht beim ersten
  Start. Sichere ihn getrennt: ohne ihn sind die verschlüsselten Dateien nicht
  lesbar. Fehlt der Schlüssel, ist die Konfiguration aber bereits
  verschlüsselt, hält JustDNS mit einer klaren Meldung an, statt einen neuen
  Schlüssel anzulegen.

Der HTTPS-Port `9443` des Dashboards ist bei neuen Installationen ab Werk aktiv.
Die optionalen Funktionen brauchen ihre Ports ebenfalls veröffentlicht:
`-p 853:853/tcp` (DoT), `-p 8443:8443/tcp` (DoH) sowie
`-p 80:80/tcp -p 443:443/tcp` (Web-Server der Module). DoT und DoH bleiben aus,
bis du sie im Dashboard einschaltest; der Web-Server der Module läuft, sobald
JustHome ein Portal oder JustPort einen Web-Namen hat.

Einen Port bei einem schon laufenden Container nachzurüsten heißt, ihn neu
anzulegen: Docker übernimmt die Portliste nur beim Erzeugen, ein Neustart des
Containers oder des Hosts ändert also nichts. Mit Compose trägst du die Zeile
unter `ports` nach und rufst `docker compose up -d` auf; einen einzelnen
Container musst du entfernen und mit dem zusätzlichen `-p` neu starten.

In einem Proxmox-LXC läuft auf dem Container-Host oft schon ein Resolver auf
Port 53 (`systemd-resolved`). Entweder du hältst ihn an, oder du legst JustDNS
zum Testen auf einen freien Port:

```sh
docker run --rm -p 5353:53/udp -p 5353:53/tcp -p 8080:8080 -p 9443:9443 \
  -v justdns-data:/data -v justdns-keys:/keys \
  ghcr.io/bonderaustriaat/justdns:latest
```

Der Container hat eine Zustandsprüfung gegen `GET /api/health`. Sie antwortet
`200`, wenn alles läuft, und `503`, wenn eine Hintergrundaufgabe hängt.

## Konfiguration

Alles wird über Umgebungsvariablen gesetzt; die Vorgaben ergeben einen
funktionierenden Weiterleiter. Die meisten Einstellungen nimmst du danach im
Dashboard vor: Werte wie `JUSTDNS_IPV6` füllen nur beim ersten Start die
`config.json` vor, danach ist die Datei maßgeblich.

Die Spalte "Vorgabe" zeigt den Wert, den das Image setzt (oder die eingebaute
Vorgabe, wenn das Image keinen setzt). Außerhalb des Images lösen sich
Datenpfade ohne `JUSTDNS_DATA_DIR` im Arbeitsverzeichnis auf.

### Netzwerk

| Variable | Vorgabe | Bedeutung |
| --- | --- | --- |
| `JUSTDNS_LISTEN` | `[::]:53` | Adresse und Port für DNS. Das Image setzt `[::]:53` (Dual-Stack, IPv4 + IPv6); die eingebaute Vorgabe des Programms ohne Image ist `0.0.0.0:53`. |
| `JUSTDNS_WEB_LISTEN` | `0.0.0.0:8080` | Adresse und Port für Weboberfläche und API. |
| `JUSTDNS_WEB_HTTPS_LISTEN` | `0.0.0.0:9443` | Dashboard per HTTPS, bei neuen Installationen an. Der HTTP-Port bleibt offen und leitet hierher um. |
| `JUSTDNS_DOT_LISTEN` | `0.0.0.0:853` | Listener für DNS-over-TLS, genutzt sobald DoT im Dashboard an ist. |
| `JUSTDNS_DOH_LISTEN` | `0.0.0.0:8443` | Listener für DNS-over-HTTPS, genutzt sobald DoH im Dashboard an ist. |
| `JUSTDNS_PORTAL_HTTP_LISTEN` | `0.0.0.0:80` | Web-Server der Module (JustHome, JustPort) per HTTP. Der alte Name `JUSTDNS_BLOCKPAGE_HTTP_LISTEN` wirkt weiterhin. |
| `JUSTDNS_PORTAL_HTTPS_LISTEN` | `0.0.0.0:443` | Web-Server der Module per HTTPS. Der alte Name `JUSTDNS_BLOCKPAGE_HTTPS_LISTEN` wirkt weiterhin. |

### DNS

| Variable | Vorgabe | Bedeutung |
| --- | --- | --- |
| `JUSTDNS_IPV6` | `false` | AAAA-Anfragen beantworten. Füllt die Einstellung beim ersten Start vor. |
| `JUSTDNS_DNSSEC` | `false` | DNSSEC bei Antworten der Upstream-Server prüfen. Die Compose-Datei setzt `true`. |
| `JUSTDNS_CACHE_CAPACITY` | `10000` | Höchstzahl der Einträge im Cache. |
| `JUSTDNS_UPSTREAMS` | *(EU-Vorgaben)* | Unverschlüsselte Upstream-Server, durch Komma getrennt (`ip` oder `ip:port`, Port sonst 53), statt der mitgelieferten DoT-Server. Legt die Auswahl fest; das Tempo-Profil stellt dann nur noch den Cache ein. |

### Daten und Schlüssel

| Variable | Vorgabe | Bedeutung |
| --- | --- | --- |
| `JUSTDNS_DATA_DIR` | `/data` | Datenverzeichnis. Nicht ausdrücklich gesetzte Dateipfade liegen darunter. Enthält auch `ha.json` und die Dateien der Update-Anforderung (`update/`). |
| `JUSTDNS_SECRET_KEY_PATH` | `/keys/master.key` | Hauptschlüssel für die Verschlüsselung im Ruhezustand. Liegt nicht unter dem Datenverzeichnis. |
| `JUSTDNS_DB_PATH` | `/data/queries.duckdb` | Datenbank des Anfrage-Protokolls. |
| `JUSTDNS_CONFIG_PATH` | `/data/config.json` | Laufende Konfiguration. |
| `JUSTDNS_AUTH_PATH` | `/data/auth.json` | Konten. |
| `JUSTDNS_LISTS_PATH` | `/data/lists.json` | Eigene Listen und Abos. |
| `JUSTDNS_LISTS_CACHE` | `/data/lists-cache` | Cache der heruntergeladenen Listen. |
| `JUSTDNS_REWRITES_PATH` | `/data/rewrites.json` | DNS-Rewrites. |
| `JUSTDNS_JUSTPORT_PATH` | `/data/justport.json` | Kurznamen von JustPort. |
| `JUSTDNS_ZONES_PATH` | `/data/zones.json` | Zonen von JustZone. |
| `JUSTDNS_JUSTACME_PATH` | `/data/justacme.json` | Anbieter, Zertifikate und Kontoschlüssel von JustACME (verschlüsselt). |
| `JUSTDNS_CLIENTS_PATH` | `/data/clients.json` | Geräte und Gruppen. |
| `JUSTDNS_SCHEDULES_PATH` | `/data/schedules.json` | Zeitpläne. |
| `JUSTDNS_AUDIT_PATH` | `/data/audit.log` | Audit-Log der Sicherheitsereignisse. |
| `JUSTDNS_REPORTS_PATH` | `/data/reports.json` | Erzeugte Berichte. |
| `JUSTDNS_TLS_DIR` | `/data/tls` | TLS-Material älterer Versionen, einmalig in den Zertifikatsspeicher übernommen. |
| `JUSTDNS_CERTS_DIR` | `/data/certs` | Zertifikatsspeicher. |
| `JUSTDNS_LOCAL_CA_DIR` | `/data/local-ca` | JustDNS-CA (eine je Cluster) und die Zertifikate für `.justdns`-Namen (JustPort); die erzeugten Zertifikate des Speichers stammen von ihr. |
| `JUSTDNS_JUSTCONNECT_PATH` | `/data/justconnect.json` | Verbindungen und Konten von JustConnect. |
| `JUSTDNS_JUSTCONNECT_SECRETS_PATH` | `/data/justconnect-secrets.json` | Zugangsdaten von JustConnect (verschlüsselt). |
| `JUSTDNS_JUSTDHCP_PATH` | `/data/justdhcp.json` | DHCP-Konfiguration von JustDHCP (Beta-Modul). |
| `JUSTDNS_JUSTSPEED_PATH` | `/data/justspeed.json` | Konfiguration von JustSpeed. |
| `JUSTDNS_DUCKDB_MEMORY_MB` | *(automatisch)* | Speicherbudget der Protokoll-Datenbank. Nicht gesetzt: ein Viertel der Speichergrenze des Containers, ohne Grenze ein Viertel des Host-RAM (128 bis 1024 MB, 256 MB falls der RAM nicht lesbar ist), 2 Threads. Größere Abfragen lagern nach `/data/duck-tmp` aus. Läuft keine Abfrage, wird der Datenbank-Cache alle 5 Minuten geleert, sobald er 32 MB oder mehr hält; der nächste Bericht liest wieder von der Platte. |
| `MALLOC_ARENA_MAX` | `2` | Arenen des glibc-malloc. JustDNS setzt selbst 2, damit freigegebener Speicher sich nicht je Thread anhäuft, und gibt freien Speicher alle 5 Minuten ans System zurück. Setze die Variable nur, um die Zahl der Arenen zu übersteuern. |

### Protokollierung

| Variable | Vorgabe | Bedeutung |
| --- | --- | --- |
| `JUSTDNS_SYSLOG` | an | Rotierende Diagnose-Protokolldatei. `0`, `off`, `false` oder `no` schaltet die Datei ab. |
| `JUSTDNS_SYSLOG_DIR` | `/data/logs` | Verzeichnis der Diagnose-Protokolldateien. |
| `JUSTDNS_SYSLOG_RETENTION` | `24` | Stunden, für die stündliche Protokolldateien aufbewahrt werden (Ordner auf 100 MB begrenzt). |
| `RUST_LOG` | `info` | Filter der Protokollierung (etwa `justdns=debug`). |

### Sicherheit

Schalter gelten bei jedem Wert als an, außer bei leer, `0` und `false`.

| Variable | Vorgabe | Bedeutung |
| --- | --- | --- |
| `JUSTDNS_COOKIE_SECURE` | aus | Das `Secure`-Kennzeichen des Login-Cookies erzwingen. Meist nicht nötig: es wird automatisch gesetzt, sobald `X-Forwarded-Proto: https` anliegt. Nutze es, wenn HTTPS davorsteht, der Proxy den Header aber nicht sendet. |
| `JUSTDNS_TRUST_PROXY_SETUP` | aus | Die Ersteinrichtung hinter einem Reverse Proxy zulassen. Ab Werk wird eine Einrichtungs-Anfrage mit Weiterleitungs-Headern (`X-Forwarded-For`, `Forwarded`, `X-Real-IP`) abgelehnt; die Einrichtung wird nur direkt von einer lokalen oder privaten Adresse angenommen. |
| `JUSTDNS_ALLOW_PLAINTEXT_MIGRATION` | aus | Eine unverschlüsselte `auth.json` laden, obwohl zuvor eine verschlüsselte da war. Nur für eine bewusste Migration von Hand. |
| `JUSTDNS_METRICS_TOKEN` | *(leer)* | Bearer-Token für `GET /metrics`, genutzt wenn im Dashboard keines gesetzt ist. Leer lässt den Endpunkt aus. |

### GeoIP

| Variable | Vorgabe | Bedeutung |
| --- | --- | --- |
| `JUSTDNS_GEOIP_COUNTRY_DB` | `/usr/share/justdns/geoip/dbip-country-lite.mmdb` | Länder-Datenbank (MMDB). Leer schaltet sie ab. |
| `JUSTDNS_GEOIP_ASN_DB` | `/usr/share/justdns/geoip/dbip-asn-lite.mmdb` | Netz-Datenbank (ASN, MMDB). Leer schaltet sie ab. |

Für eigene MaxMind-Dateien siehe [GeoIP](geoip.de.md).

### Hochverfügbarkeit

Normalerweise im Dashboard eingerichtet, siehe
[Hochverfügbarkeit](high-availability.de.md).

| Variable | Vorgabe | Bedeutung |
| --- | --- | --- |
| `JUSTDNS_SYNC_KEY` | *(nicht gesetzt)* | Gemeinsamer Sync-Key, übersteuert den Schlüssel aus dem HA-Assistenten. Muss auf allen Nodes gleich sein. |
| `JUSTDNS_NODE_ID` | *(erzeugt)* | Kennung der Node. Wird erzeugt und in `ha.json` abgelegt, wenn sie fehlt. |
| `JUSTDNS_SYNC_INTERVAL` | `30` | Sekunden zwischen den Sync-Läufen (mindestens 5). |

### Updates

| Variable | Vorgabe | Bedeutung |
| --- | --- | --- |
| `JUSTDNS_UPDATE_REPO` | `bonderaustriaAT/JustDNS` | GitHub-Repository, das auf Releases geprüft wird. |
| `JUSTDNS_UPDATE_CHANNEL` | `stable` | Release-Kanal (`stable` oder `beta`), bis im Dashboard einer gewählt wird; der wird je Node gespeichert. |

Der Updater-Sidecar liest diese Variablen (gesetzt in `deploy/docker-compose.yml`):

| Variable | Vorgabe | Bedeutung |
| --- | --- | --- |
| `JUSTDNS_IMAGE` | *(nötig)* | Image-Repository, das der Sidecar holt und neu anlegt. |
| `JUSTDNS_SERVICE` | `justdns` | Compose-Dienst, der neu angelegt wird. |
| `JUSTDNS_COMPOSE_FILE` | `/project/docker-compose.yml` | Compose-Datei im Sidecar. |
| `JUSTDNS_ENV_FILE` | `/project/.env` | `.env`-Datei, in der `JUSTDNS_TAG` festgeschrieben wird. |
| `JUSTDNS_DATA_DIR` | `/data` | Gemeinsames Daten-Volume mit den Anforderungs- und Statusdateien. |
| `JUSTDNS_KEYS_VOLUME` | `justdns-keys` | Benanntes Volume, auf das der Sidecar `/keys` festlegt und in das er ein namenloses Schlüssel-Volume kopiert. Gib einem zweiten JustDNS auf demselben Host einen eigenen Namen. Siehe [Verschlüsselung im Ruhezustand](secrets-at-rest.de.md). |
| `JUSTDNS_UPDATE_POLL` | `10` | Sekunden zwischen den Prüfungen auf eine Update-Anforderung. |
| `JUSTDNS_UPDATE_HEALTH_TIMEOUT` | `180` | Sekunden, die der neue Container Zeit hat, sich gesund zu melden; sonst fällt der Sidecar auf die vorige Version zurück. |
| `JUSTDNS_UPDATE_PULL_TIMEOUT` | `600` | Obergrenze in Sekunden für das Holen eines Images. |
| `JUSTDNS_UPDATER_SELFUPDATE` | `1` | `0` hält den Updater davon ab, sich selbst zu aktualisieren (vor einem Update und im Leerlauf). |
| `JUSTDNS_UPDATER_SELF_PULL_TIMEOUT` | `120` | Obergrenze in Sekunden für das Holen des eigenen neuen Updater-Images. |
| `JUSTDNS_UPDATER_SYNC_SECS` | `600` | Sekunden zwischen den Prüfungen im Leerlauf, ob JustDNS neuer ist als der Updater. |
| `JUSTDNS_UPDATER_PORTFIX_AUTO` | `1` | Den Container im Leerlauf neu anlegen, wenn ein gewünschter Port (80, 443, 9443) fehlt und auf dem Host frei ist. `0` schreibt nur die Override-Datei. |

Die `.env`-Datei des Pakets setzt `JUSTDNS_TAG` (Vorgabe `latest`, nach jedem
Update vom Updater festgeschrieben), `JUSTDNS_IMAGE`, `JUSTDNS_UPDATER_IMAGE` und
`JUSTDNS_UPDATER_TAG` (Vorgabe `latest`; der Updater hält sich selbst aktuell und
schreibt den Wert nicht).

### Schnittstellen, auf denen gelauscht wird

`JUSTDNS_LISTEN` nimmt genau eine Adresse samt Port. Das Image setzt `[::]:53`
(Dual-Stack), damit wird IPv4 und IPv6 zugleich angenommen. Der Server teilt das
intern in getrennte UDP-Sockets für IPv4 und IPv6 auf, sodass Antworten immer
die richtige Absenderadresse tragen. Willst du es auf eine einzelne Schnittstelle
beschränken, gib deren Adresse an, etwa `JUSTDNS_LISTEN=192.168.1.5:53`. Nur eine
Bind-Adresse wird unterstützt, es ist also entweder die Wildcard (alle
Schnittstellen) oder genau eine Adresse, keine handverlesene Liste.

In Docker gilt die Adresse aus Sicht des Containers, `[::]` ist dort also
normalerweise richtig: welche Schnittstellen des Hosts tatsächlich erreichbar
sind, entscheidet das Port-Mapping (`-p`) oder das Netz des Containers, nicht
diese Variable.

So zeigst du auf einen unverschlüsselten Upstream-Server statt auf die
verschlüsselten Vorgaben:

```sh
docker run --rm -p 5353:53/udp -p 5353:53/tcp \
  -v justdns-data:/data -v justdns-keys:/keys \
  -e JUSTDNS_UPSTREAMS=9.9.9.9,1.1.1.1 \
  ghcr.io/bonderaustriaat/justdns:latest
```

## Mit dig prüfen

Gegen den gemappten Port:

```sh
dig @127.0.0.1 -p 5353 example.com A
```

IPv6 ist ab Werk aus, eine AAAA-Anfrage liefert also NOERROR ohne
Antwort-Abschnitt:

```sh
dig @127.0.0.1 -p 5353 example.com AAAA
```

Setze `-e JUSTDNS_IPV6=true` auf einem frischen Daten-Volume (oder schalte IPv6
im Dashboard ein), damit AAAA-Anfragen weitergeleitet werden.

TCP erzwingen, um den Weg mit Längen-Präfix zu prüfen:

```sh
dig +tcp @127.0.0.1 -p 5353 example.com A
```

## Das Image selbst bauen (für Entwickler)

Willst du das Image selbst bauen, statt es zu holen, im Wurzelverzeichnis des
Repositorys:

```sh
docker build -t justdns:dev .
```

Nutze danach `justdns:dev` statt des veröffentlichten Image-Namens in den
Befehlen oben. Ein lokaler Build meldet seine Version als `dev`.
