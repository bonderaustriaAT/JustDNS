# Installation

*Eine englische Fassung dieser Anleitung liegt in [installation.md](installation.md).*

JustDNS läuft auf einem Linux-Server, in einer VM, in einem LXC-Container oder auf
einem Raspberry Pi. In den meisten Fällen über Docker; das Image ist fertig gebaut
und multi-arch (`linux/amd64`, `linux/arm64`). In einem Debian-LXC geht es auch
ganz ohne Docker, als systemd-Dienst.

## Installationswege

| Methode | Geeignet für | Anleitung |
|---------|-------------|-----------|
| **Docker Compose** | Linux-Server, VM, LXC | [Docker-Anleitung](docker.de.md) |
| **Raspberry Pi** | Pi 3B+ / 4 / 5 (64-bit) | [Raspberry-Pi-Anleitung](raspberry-pi.de.md) |
| **Unraid** | Unraid-Server (Community Apps) | [Unraid](#unraid) |
| **Proxmox LXC** | Proxmox VE, mit Docker im Container | [Proxmox LXC](#proxmox-lxc) |
| **LXC ohne Docker** | Debian-LXC, ohne Docker-Dienst | [LXC-Anleitung](lxc.de.md) |
| **Synology / QNAP** | NAS mit Docker-Unterstützung | [NAS](#synology--qnap) |

## Docker Compose (empfohlen)

Der schnellste Weg auf jedem Linux-System mit Docker:

```sh
mkdir justdns && cd justdns
curl -sO https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/docker-compose.yml
curl -sO https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/.env.example
cp .env.example .env
docker compose up -d
```

Danach im Browser `https://<IP>:9443` öffnen. Der Einrichtungs-Assistent führt
durch die ersten Schritte, siehe [Ersteinrichtung](setup.de.md).

Die mitgelieferte Compose-Datei nutzt `network_mode: host`: der Container teilt sich
den Netzwerk-Stack des Hosts, Port-Mappings entfallen, und im Protokoll steht die
echte Adresse jedes Geräts, bei IPv4 wie bei IPv6. Brauchst du stattdessen den
Bridge-Modus, nimm `network_mode` heraus und aktiviere die auskommentierten `ports`.
Dann sieht JustDNS als Absender die Adresse des Docker-Gateways statt der des Geräts.

Reine IPv6-Geräte erreichen JustDNS, sobald du unter Einstellungen **IPv6 empfangen**
einschaltest; dann binden alle Listener auf `[::]`. Siehe
[Einstellungen](settings.de.md).

Alle Details zu Volumes, Ports und Optionen stehen in der
[Docker-Anleitung](docker.de.md).

## Raspberry Pi

JustDNS läuft auf dem Raspberry Pi 3B+, 4 und 5 mit einem **64-bit-Betriebssystem**.
Die Installation ist identisch mit Docker Compose — Docker holt automatisch das
arm64-Image.

Empfohlene Modelle, Speicher-Tipps und Besonderheiten (kein NFS-Backup) stehen in
der [Raspberry-Pi-Anleitung](raspberry-pi.de.md).

## Unraid

JustDNS ist im **Unraid Community Apps** Katalog verfügbar:

1. Im Unraid-Dashboard → **Apps** → nach **JustDNS** suchen
2. **Install** klicken
3. Ports und Pfade prüfen (Standard: DNS 53, Dashboard 9443)
4. **Apply** — fertig

Das Template liegt in
[bonderaustriaAT/unraid-templates](https://github.com/bonderaustriaAT/unraid-templates).

## Proxmox LXC

Im LXC gibt es zwei Wege. Mit Docker im Container, wie hier beschrieben, oder ganz
ohne Docker als systemd-Dienst, siehe [LXC ohne Docker](lxc.de.md). Ohne Docker
braucht es kein `nesting`, weniger Arbeitsspeicher und keinen zweiten Dienst im
Container; mit Docker bleibt alles so, wie du es von anderen Containern kennst.

JustDNS mit Docker in einem privilegierten oder unprivilegierten LXC-Container auf
Proxmox VE:

1. Einen Debian- oder Ubuntu-LXC anlegen (Werte siehe [Hardware](#hardware))
2. Im LXC Docker installieren (offizielle Anleitung)
3. Weiter wie unter [Docker Compose](#docker-compose-empfohlen)

Bei einem unprivilegierten LXC muss `nesting=1` in den Container-Optionen aktiv sein,
damit Docker läuft.

Port 53 ist auf dem Proxmox-Host oft schon belegt (systemd-resolved). Im LXC ist
das kein Problem, da er eine eigene IP hat.

## Synology / QNAP

Auf einer NAS mit Docker-Unterstützung (Synology DSM 7.2+, QNAP Container Station):

1. Das Image `ghcr.io/bonderaustriaat/justdns:latest` herunterladen
2. Container erstellen mit den Ports 53/udp, 53/tcp und 9443/tcp
3. Zwei Volumes mounten: `/data` und `/keys`
4. Container starten und `https://<NAS-IP>:9443` öffnen

Die NAS-Oberflächen legen den Container im Bridge-Netz an. Im Protokoll steht dann
die Adresse des Docker-Gateways statt der des Geräts. Bietet deine NAS ein
Host-Netzwerk an, wähle es, dann stimmen die Client-IPs.

## Voraussetzungen

- **Betriebssystem**: Linux (amd64 oder arm64), 64-bit
- **Docker**: Engine 20.10+ mit Compose-Plugin (entfällt bei [LXC ohne Docker](lxc.de.md))
- **Netzwerk**: Port 53 (DNS) muss frei sein

### Hardware

Die Werte gelten für beide Wege, mit Docker wie als systemd-Dienst. Ohne Docker
braucht es etwas weniger, weil kein zweiter Dienst mitläuft.

| Profil | Was dabei läuft | Kerne | RAM | Platte |
|---|---|---|---|---|
| **Minimum** | Standardlisten, Protokoll 7 Tage, keine Zusatzmodule | 1 | 512 MB | 4 GB |
| **Empfehlung** | Mehrere Filterlisten, Protokoll 30 Tage, Phishing-Schutz ohne NRD, DoT/DoH, DHCP | 2 | 1 GB | 6 GB |
| **Vollausbau** | Zusätzlich NRD 30 Tage, Antwort-Adressen gegen IP-Listen, rekursiver Modus, Entscheidungs-Trace, Protokoll 90 Tage, HA-Cluster | 2 | 2 GB | 8 GB |

Willst du genauer rechnen, weil nur eine Funktion dazukommt:

| Funktion | Aufschlag | Worauf |
|---|---|---|
| NRD-Erkennung, 14 Tage | rund 86 MB | RAM |
| NRD-Erkennung, 30 Tage | rund 184 MB | RAM |
| Filterlisten | grob 25 bis 30 MB je Million Domains | RAM |
| Rekursiver Modus | eigener Cache statt Upstream | RAM |
| Entscheidungs-Trace | Ring im Arbeitsspeicher | RAM |
| Protokoll-Aufbewahrung | wächst mit Tagen und Zahl der Geräte | Platte |
| Update | hält kurzzeitig den vorigen Stand vor | Platte |

Ein Kern genügt zum Beantworten der Anfragen; der zweite sorgt dafür, dass ein
Listen-Abgleich die Auflösung nicht ausbremst.

## Nächste Schritte

Nach der Installation führt der [Einrichtungs-Assistent](setup.de.md) durch die
Grundkonfiguration. Danach empfehlen wir:

- [Geräte benennen](devices.de.md) — damit du im Protokoll siehst, welches Gerät was anfrägt
- [Listen verwalten](lists.de.md) — Blocklisten hinzufügen oder entfernen
- [Verschlüsseltes DNS](encrypted-dns.de.md) — DoT/DoH für Clients einrichten
