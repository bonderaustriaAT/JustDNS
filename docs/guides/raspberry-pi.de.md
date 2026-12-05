<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# JustDNS auf dem Raspberry Pi

*Eine englische Fassung dieser Anleitung liegt in [raspberry-pi.md](raspberry-pi.md).*

JustDNS läuft auf dem Raspberry Pi mit einem **64-bit-Betriebssystem** (arm64). Das
Image ist dasselbe wie auf jedem anderen Server: Docker holt sich automatisch die
passende Variante, und das Update per Klick funktioniert genauso. Ein 32-bit-System
(armhf) wird **nicht** unterstützt.

> **Aktuell nur im Beta-Kanal.** Die arm64-Images gibt es seit **v0.54.0-rc1**, einer
> Vorabversion. Bis zur nächsten stabilen Version (v0.54.0) installierst du auf dem Pi
> deshalb die Beta. Wie das geht, steht in Schritt 7. Sobald v0.54.0 erschienen ist,
> reicht die normale Installation, und du kannst den Kanal wieder auf Stable stellen.

> **Keine Backups per NFS.** In der Pi-Version (arm64) ist NFS nicht enthalten. Das
> automatische Backup geht auf dem Pi **nur auf eine Samba-/SMB-Freigabe**, in der
> Oberfläche wird NFS deshalb gar nicht erst angeboten. Praktisch jede NAS (Synology,
> QNAP, TrueNAS, Unraid, FRITZ!Box mit USB-Speicher) kann SMB. Die Sicherung als Datei
> zum Herunterladen funktioniert ganz normal.

## Welcher Pi passt

| Modell | RAM | Einschätzung |
|---|---|---|
| Raspberry Pi 5, Pi 500, CM5 | 2 bis 16 GB | Empfohlen. Am meisten Reserve, NVMe-SSD möglich. |
| Raspberry Pi 4, Pi 400, CM4 | 2 bis 8 GB | Empfohlen. Für jeden Haushalt mehr als genug. |
| Raspberry Pi 4 | 1 GB | Läuft, aber knapp. Protokoll-Aufbewahrung kurz halten. |
| Raspberry Pi 3 B, 3 B+ | 1 GB | Läuft für kleine Haushalte. Langsamer Netzwerkanschluss, wenig Reserve. |
| Raspberry Pi 2 B v1.2, 3 A+ | 1 GB / 512 MB | Nicht empfohlen. Zu langsam oder zu wenig RAM. |
| Raspberry Pi Zero 2 W | 512 MB | Nicht unterstützt. Zu wenig RAM für Filterlisten und Protokoll-Datenbank. |
| Raspberry Pi 1, Zero, Zero W, Pi 2 B v1.1 | | Nicht möglich. Diese Modelle können kein 64-bit. |

Zum Vergleich: Mit 2 GB RAM hast du entspannt Platz, auch mit vielen Filterlisten.

## Was du brauchst

- Einen passenden Pi (siehe oben) mit dem offiziellen Netzteil.
- Eine SSD per USB 3 (Pi 4/5) oder NVMe (Pi 5). Eine microSD-Karte mit mindestens
  16 GB geht auch, nutzt sich aber durch das ständig geschriebene Protokoll schneller
  ab. Bei einer Karte lieber eine hochwertige („High Endurance“) nehmen.
- Ein Netzwerkkabel. WLAN geht, ein DNS-Server im Haus sollte aber per Kabel hängen.
- Einen PC mit dem [Raspberry Pi Imager](https://www.raspberrypi.com/software/).

## 1. Betriebssystem aufspielen (64-bit)

1. Raspberry Pi Imager öffnen.
2. **Gerät:** dein Pi-Modell wählen.
3. **Betriebssystem:** *Raspberry Pi OS (other)* und dann **Raspberry Pi OS Lite
   (64-bit)**. Lite reicht, eine Desktop-Oberfläche braucht JustDNS nicht. Wichtig
   ist „64-bit“ im Namen.
4. **Speicher:** die SSD oder die microSD-Karte.
5. Bei der Frage nach eigenen Einstellungen **Einstellungen bearbeiten** wählen:
   - Hostname, z. B. `justdns`
   - Benutzername und Passwort
   - Zeitzone und Tastatur
   - Reiter *Dienste*: **SSH aktivieren**
6. Schreiben, Speicher in den Pi stecken, Netzwerkkabel anschließen, Strom an.

Nach ein bis zwei Minuten ist der Pi im Netz. Melde dich von deinem PC aus an:

```bash
ssh deinname@justdns.local
```

Klappt `justdns.local` nicht, schau in deinem Router nach der IP-Adresse des Pi und
nimm die statt des Namens.

## 2. Prüfen, ob das System 64-bit ist

```bash
dpkg --print-architecture
```

Steht dort `arm64`, passt alles. Steht dort `armhf`, ist ein 32-bit-System drauf:
Spiel die Karte mit **Raspberry Pi OS Lite (64-bit)** neu auf. `uname -m` ist dafür
kein verlässlicher Test, weil auch ein 32-bit-System auf Pi 4 und 5 „aarch64“ melden
kann.

## 3. System aktualisieren

```bash
sudo apt update && sudo apt full-upgrade -y
sudo reboot
```

## 4. Feste IP-Adresse

Ein DNS-Server braucht eine Adresse, die sich nie ändert, sonst finden ihn deine
Geräte nach einem Neustart nicht mehr. Am einfachsten ist eine **feste Zuweisung im
Router** (bei der FRITZ!Box: *Heimnetz → Netzwerk → Gerät bearbeiten → Diesem
Netzwerkgerät immer die gleiche IPv4-Adresse zuweisen*). Danach den Pi einmal neu
starten.

Merke dir die Adresse, im Folgenden steht dafür `192.168.1.10`.

## 5. Docker installieren

Raspberry Pi OS (64-bit) basiert auf Debian, deshalb gilt die offizielle
[Docker-Anleitung für Debian](https://docs.docker.com/engine/install/debian/). Kurz
zusammengefasst:

```bash
sudo apt install -y ca-certificates curl
sudo install -m 0755 -d /etc/apt/keyrings
sudo curl -fsSL https://download.docker.com/linux/debian/gpg -o /etc/apt/keyrings/docker.asc
sudo chmod a+r /etc/apt/keyrings/docker.asc
echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/debian $(. /etc/os-release && echo "$VERSION_CODENAME") stable" | sudo tee /etc/apt/sources.list.d/docker.list > /dev/null
sudo apt update
sudo apt install -y docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
```

Damit du Docker ohne `sudo` nutzen kannst, dich zur Gruppe `docker` hinzufügen und
einmal ab- und wieder anmelden:

```bash
sudo usermod -aG docker "$USER"
exit
```

Nach dem erneuten `ssh` prüfen:

```bash
docker compose version
```

Docker startet ab jetzt bei jedem Booten von selbst.

## 6. Port 53 prüfen

JustDNS braucht Port 53. Auf Raspberry Pi OS ist er normalerweise frei. Prüfen:

```bash
sudo ss -tulpn | grep ':53 '
```

Keine Ausgabe heißt: frei. Taucht `systemd-resolved` auf (typisch für Ubuntu statt
Raspberry Pi OS), schalte dessen lokalen Listener ab. Die zweite Zeile sorgt dafür, dass der Pi selbst weiter Namen auflösen kann:

```bash
sudo sed -i 's/^#\?DNSStubListener=.*/DNSStubListener=no/' /etc/systemd/resolved.conf
sudo ln -sf /run/systemd/resolve/resolv.conf /etc/resolv.conf
sudo systemctl restart systemd-resolved
```

Läuft schon ein anderer DNS-Filter (Pi-hole, AdGuard Home) auf dem Pi, beende ihn
vorher, sonst blockieren sich beide den Port.

## 7. JustDNS starten

```bash
mkdir ~/justdns && cd ~/justdns
curl -fsSL https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/docker-compose.yml -o docker-compose.yml
curl -fsSL https://raw.githubusercontent.com/bonderaustriaAT/JustDNS/main/deploy/.env.example -o .env
```

Solange die Pi-Unterstützung nur im Beta-Kanal ist, stellst du in `.env` die
Beta-Version ein. Die stabilen Images (`latest`) gibt es noch nicht für arm64:

```bash
sed -i 's/^JUSTDNS_TAG=.*/JUSTDNS_TAG=beta/' .env
sed -i 's/^JUSTDNS_UPDATER_TAG=.*/JUSTDNS_UPDATER_TAG=v0.54.0-rc1/' .env
```

`JUSTDNS_TAG=beta` holt immer die neueste Vorabversion von JustDNS,
`JUSTDNS_UPDATER_TAG` das passende Updater-Sidecar. Ist v0.54.0 stabil erschienen,
setz `JUSTDNS_UPDATER_TAG=latest` und starte einmal `docker compose up -d`, sonst
bleibt das Sidecar auf v0.54.0-rc1 stehen. Dann starten:

```bash
docker compose up -d
```

Der erste Start lädt die Images (einige hundert MB), das dauert auf einem Pi ein paar
Minuten. Danach:

```bash
docker compose ps
```

Beide Container (`justdns`, `justdns-updater`) sollten `running` zeigen, `justdns`
nach etwa einer halben Minute zusätzlich `healthy`. Bei Problemen hilft
`docker compose logs justdns`.

## 8. Einrichten

Öffne im Browser **http://192.168.1.10:8080** (deine Pi-Adresse). Der
Einrichtungs-Assistent führt dich durch Admin-Konto, Resolver und Aufbewahrung, siehe
[Ersteinrichtung](setup.de.md). Auf einem Pi mit 1 GB RAM stell die
Protokoll-Aufbewahrung auf wenige Tage.

Damit auch die nächsten Updates aus dem Beta-Kanal kommen: Auf der Seite *System &
Diagnose* in der Update-Karte den **Update-Kanal** auf **Beta** stellen. Ist v0.54.0
erschienen, kannst du ihn dort wieder auf **Stable** stellen, siehe
[JustDNS aktualisieren](updates.de.md#update-kanal).

## 9. Geräte auf JustDNS umstellen

Am wirksamsten ist der Router: Trag dort als DNS-Server für dein Heimnetz die
Pi-Adresse ein (FRITZ!Box: *Heimnetz → Netzwerk → Netzwerkeinstellungen →
IPv4-Einstellungen → Lokaler DNS-Server*). Dann nutzt jedes Gerät JustDNS, sobald
es seine Adresse neu bezieht (spätestens nach einem Neuverbinden).

Zum Testen vorher reicht ein einzelnes Gerät, bei dem du den DNS-Server von Hand auf
die Pi-Adresse stellst. Von einem Linux- oder Mac-Rechner aus:

```bash
dig @192.168.1.10 example.com
```

Unter Windows:

```powershell
nslookup example.com 192.168.1.10
```

Kommt eine Antwort, läuft alles. Im Dashboard unter *Protokoll* siehst du die Anfrage.

## Updates

Wie überall: Auf der Seite *System & Diagnose* auf **Jetzt updaten** klicken. Der
Updater holt automatisch die arm64-Variante der neuen Version. In einem Cluster aus
Pi und x86-Server funktioniert auch „Ganzen Cluster aktualisieren“, jeder Node zieht
die Variante für seine Architektur.

## Tipps für den Dauerbetrieb

- **SSD statt SD-Karte:** Das Protokoll schreibt laufend kleine Mengen. Eine SSD hält
  das ohne Weiteres aus, eine SD-Karte nutzt sich über die Jahre ab.
- **Sicherung:** Unter *Einstellungen → Sichern & Wiederherstellen* ein automatisches
  Backup auf ein NAS einrichten, siehe [Backup](backup.de.md). Auf dem Pi geht das
  **nur per Samba/SMB**, NFS ist in der arm64-Version nicht enthalten. Sichere außerdem das
  Volume `justdns-keys` getrennt.
- **Speicher:** Die Protokoll-Datenbank darf ein Viertel des RAM nutzen (128 bis 1024 MB,
  auf einem Pi mit 1 GB also 256 MB). Das braucht sie nur während großer Reports, im
  Leerlauf gibt sie den Speicher alle 5 Minuten wieder frei. Willst du es selbst festlegen, trag in `.env` z. B.
  `JUSTDNS_DUCKDB_MEMORY_MB=192` ein und gib die Variable in der `docker-compose.yml`
  unter `environment` mit.
- **Zwei Pis:** Für Ausfallsicherheit kannst du zwei Pis (oder einen Pi und einen
  Server) zu einem Cluster verbinden, siehe [Hochverfügbarkeit](high-availability.de.md).

## Fehlerbehebung

| Meldung | Ursache und Lösung |
|---|---|
| `no matching manifest for linux/arm/v7` oder `exec format error` | 32-bit-System. Mit Raspberry Pi OS Lite **(64-bit)** neu aufspielen. |
| `no matching manifest for linux/arm64` | Ein Image ohne arm64-Variante, meist `latest` vor v0.54.0. `.env` wie in Schritt 7 auf die Beta stellen. |
| Backup-Fehler `NFS ist in dieser Version nicht enthalten` | Das Backup-Ziel steht noch auf NFS, etwa weil die Einstellung aus einem Cluster mit einem x86-Server kommt. Unter *Einstellungen → Sichern & Wiederherstellen* auf **Samba** umstellen. |
| `address already in use` bei Port 53 | Ein anderer Dienst hält Port 53, siehe Schritt 6. |
| Container startet immer wieder neu, im Log steht `Out of memory` | Zu wenig RAM. Aufbewahrung kürzen, Listen reduzieren oder `JUSTDNS_DUCKDB_MEMORY_MB` kleiner setzen. |
| Dashboard nicht erreichbar | `docker compose ps` prüfen, Pi-Adresse und Port 8080 richtig? |
