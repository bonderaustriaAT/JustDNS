<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Häufige Fragen & Fehlersuche

*The English version of this guide is at [faq.md](/en/guides/faq/).*

## Allgemein

### JustDNS filtert nicht / keine geblockten Anfragen

1. **Blockliste aktiviert?** Ohne aktive Liste wird nichts gesperrt. Prüfe
   unter **Listen**, ob mindestens eine Liste aktiv ist und Einträge hat.
2. **DNS umgestellt?** Das Gerät muss JustDNS als DNS-Server nutzen. Prüfe mit
   `nslookup example.com JUSTDNS-IP`. Siehe
   [DNS am Gerät einstellen](dns-einrichten.de.md).
3. **DNS-Cache:** Browser und Betriebssystem cachen DNS-Antworten. Cache leeren
   (`ipconfig /flushdns`, `sudo dscacheutil -flushall`) und Seite neu laden.
4. **Browser-eigener DoH:** Firefox, Chrome und Edge können DNS an JustDNS
   vorbei über DoH auflösen. In den Browser-Einstellungen unter DNS/Sicherheit
   den systemeigenen DNS erzwingen oder den Browser auf JustDNS' eigenen
   DoH-Endpunkt zeigen.

### Eine bestimmte Seite geht nicht mehr

Die Domain steht vermutlich auf einer Blockliste.

1. Öffne das **Anfrage-Protokoll** und suche nach dem Domainnamen.
2. Ist die Anfrage rot (geblockt), steht dahinter die Liste, die sie sperrt.
3. Klicke auf die Anfrage und wähle **Freigeben**, um die Domain auf die
   Freigabeliste zu setzen.

### Dashboard nicht erreichbar

- **Port prüfen:** Neue Installationen nutzen HTTPS auf Port `9443`. Versuche
  `https://JUSTDNS-IP:9443` und `http://JUSTDNS-IP:8080`.
- **Container läuft?** `docker ps` zeigt den Status. Steht dort `unhealthy`,
  prüfe `docker logs justdns`.
- **Firewall:** Port 9443 (oder 8080) muss vom Client erreichbar sein.

### Wie aktualisiere ich JustDNS?

Über das Dashboard: **System & Diagnose** > Karte **Update** > **Jetzt
aktualisieren**. Siehe [JustDNS aktualisieren](updates.de.md).

### Wie setze ich mein Passwort zurück?

Siehe [Passwort zurücksetzen](password-reset.de.md). Kurzfassung: Container
mit der Umgebungsvariable `JUSTDNS_ADMIN_PASSWORD_RESET=neuesPasswort` starten.

## DNS

### Port 53 ist belegt (systemd-resolved)

Auf vielen Linux-Distributionen belegt `systemd-resolved` Port 53. Entweder:

- `systemd-resolved` stoppen: `sudo systemctl stop systemd-resolved`
- Oder JustDNS auf einen anderen Port legen und im Router diesen Port als
  DNS eintragen.

Siehe [Docker-Installation](docker.de.md#port-53-ist-schon-belegt).

### DNS-Auflösung ist langsam

1. **Upstream prüfen:** Unter **Einstellungen** > **Upstream-Server** den
   Verbindungstest ausführen. Langsame Upstream-Server bremsen alles.
2. **Cache-Größe:** Unter **Einstellungen** die Cache-Kapazität prüfen.
   Standard ist 10.000 Einträge, für große Netze erhöhen.
3. **DoT/DoH:** Verschlüsselte Upstreams sind etwas langsamer als
   unverschlüsselte, aber sicherer. Der Cache gleicht das nach kurzer Zeit aus.

## Container & Betrieb

### Container startet nicht

- **Volumes vorhanden?** Beide Volumes (`/data` und `/keys`) müssen eingehängt
  sein.
- **Logs prüfen:** `docker logs justdns` zeigt die Startmeldungen.
- **Port-Konflikt:** Wenn Port 53 oder 9443 belegt ist, startet der Container,
  kann aber nicht binden. Siehe
  [Docker-Installation](docker.de.md#port-53-ist-schon-belegt).

### Update schlägt fehl

JustDNS erstellt vor jedem Update ein Backup. Bei einem Fehler wird automatisch
auf die vorherige Version zurückgerollt. Prüfe unter **System & Diagnose** das
Diagnose-Protokoll auf Fehlermeldungen. Siehe
[JustDNS aktualisieren](updates.de.md).

### Speicherverbrauch zu hoch

- **Protokoll-Aufbewahrung kürzen:** Unter **Einstellungen** die Tage
  reduzieren, die das Anfrage-Protokoll aufbewahrt wird.
- **Datenbank-Budget:** `JUSTDNS_DUCKDB_MEMORY_MB` begrenzt den RAM der
  Protokoll-Datenbank. Siehe [Docker-Umgebungsvariablen](docker.de.md).
- Siehe auch [Zustand](health.de.md) für die aktuelle Speicheranzeige.

## Cluster (HA)

### Nodes synchronisieren nicht

1. **Erreichbarkeit:** Beide Nodes müssen sich gegenseitig über das Netzwerk
   erreichen können.
2. **Gleiche Version:** Alle Nodes müssen dieselbe JustDNS-Version laufen
   haben.
3. **Diagnose-Protokoll:** Unter **System & Diagnose** nach Sync-Fehlern
   suchen.

Siehe [Hochverfügbarkeit](high-availability.de.md).
