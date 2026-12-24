<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Schnellstart

*The English version of this guide is at [quickstart.md](/en/guides/quickstart/).*

In fünf Minuten von null zum laufenden DNS-Filter.

## 1. Container starten

```sh
docker run -d --name justdns \
  -p 53:53/udp -p 53:53/tcp -p 8080:8080/tcp -p 9443:9443/tcp \
  -v justdns-data:/data -v justdns-keys:/keys \
  ghcr.io/bonderaustriaat/justdns:latest
```

## 2. Dashboard öffnen

Öffne <https://localhost:9443> im Browser. Die Warnung zum selbst ausgestellten
Zertifikat einmal bestätigen. Es erscheint der Einrichtungs-Assistent.

## 3. Konto anlegen

Vergib einen Benutzernamen und ein Passwort. Das ist dein Administrator-Konto.

## 4. Blockliste aktivieren

Im Assistenten wählst du mindestens eine Blockliste. Ohne aktive Liste wird
nichts gefiltert. Die vorgeschlagenen Listen decken Werbung, Tracking und
Malware ab.

## 5. DNS umstellen

Trage die IP-Adresse des Rechners, auf dem JustDNS läuft, als DNS-Server ein:

- **Im Router** (empfohlen): alle Geräte im Netz sind sofort geschützt. Siehe
  [DNS am Gerät einstellen](dns-einrichten.de.md#im-router).
- **Auf einem Gerät**: nur dieses Gerät nutzt JustDNS. Siehe
  [DNS am Gerät einstellen](dns-einrichten.de.md).

## 6. Prüfen

Öffne die **Übersicht** im Dashboard. Nach ein paar Sekunden sollten Anfragen
auftauchen, einige davon geblockt (rot). Wenn nichts erscheint: das Gerät nutzt
noch den alten DNS — prüfe die DNS-Einstellung oder leere den DNS-Cache
(`ipconfig /flushdns` unter Windows, `sudo dscacheutil -flushall` unter macOS).

## Weiter geht's

- [Docker-Installation im Detail](docker.de.md) — Compose, Volumes, Umgebungsvariablen
- [Ersteinrichtung](setup.de.md) — was der Assistent einstellt
- [Übersicht](overview.de.md) — das Dashboard verstehen
- [Listen](lists.de.md) — Blocklisten verwalten
- [Geräte](devices.de.md) — einzelne Geräte konfigurieren
