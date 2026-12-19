# JustDNS im LXC ohne Docker

JustDNS läuft in einem Debian-LXC auch ohne Docker, als gewöhnlicher
systemd-Dienst. Das spart die Docker-Schicht im Container, braucht kein
`nesting=1` und kommt mit weniger Arbeitsspeicher aus. Updates laufen weiter per
Klick aus der Oberfläche.

Wer Docker ohnehin einsetzt, nimmt besser den
[Docker-Weg im LXC](installation.de.md#proxmox-lxc). Diese Anleitung ist für alle,
die im Container keinen Docker-Dienst wollen.

## Was du brauchst

- Proxmox VE oder einen anderen LXC-Host
- Eine Debian-Vorlage, Debian 13 oder neuer
- 2 Kerne, 1 GB Arbeitsspeicher und 6 GB Platte, wie unter
  [Hardware](installation.de.md#hardware) empfohlen. Es geht auch mit 1 Kern,
  512 MB und 4 GB, dann ohne Zusatzmodule und mit kurzer Protokoll-Aufbewahrung.
- Eine eigene IP für den Container

Ein unprivilegierter Container reicht. `nesting` wird nicht gebraucht.

## Container anlegen

Auf dem Proxmox-Host:

```sh
pct create 120 local:vztmpl/debian-13-standard_13.6-1_amd64.tar.zst \
  --hostname justdns --cores 2 --memory 1024 --swap 512 \
  --rootfs local-lvm:6 --net0 name=eth0,bridge=vmbr0,ip=dhcp \
  --unprivileged 1 --onboot 1
pct start 120
```

Danach in den Container wechseln:

```sh
pct enter 120
```

## Installieren

Das Archiv und die Prüfsummen liegen am
[Release](https://github.com/bonderaustriaAT/JustDNS/releases). Trage die Version
ein, die du installieren willst, und bei einem ARM-Gerät `arm64` statt `amd64`:

```sh
VER=v1.1.0
apt-get update && apt-get install -y curl
curl -fLO "https://github.com/bonderaustriaAT/JustDNS/releases/download/$VER/justdns-$VER-linux-amd64.tar.gz"
curl -fLO "https://github.com/bonderaustriaAT/JustDNS/releases/download/$VER/SHA256SUMS"
sha256sum -c --ignore-missing SHA256SUMS
tar -xzf "justdns-$VER-linux-amd64.tar.gz"
cd "justdns-$VER-linux-amd64"
./install.sh
```

Die Zeile mit `sha256sum -c` ist kein Beiwerk: sie muss `OK` melden, bevor du
weitermachst. Das Installationsskript prüft die Dateien im Archiv noch einmal
gegen die mitgelieferte Liste, bevor es irgendetwas schreibt.

Das Skript holt dabei zwei Pakete nach, die das fertige Image ohnehin mitbringt:
`smbclient` für die Sicherung auf eine Freigabe und `curl` für das Ein-Klick-Update.
Soll es die Paketverwaltung nicht anfassen, setze `JUSTDNS_SKIP_DEPS=yes` davor;
dann nennt es am Ende, was fehlt.

Am Ende nennt das Skript die Adresse der Oberfläche. Öffne
`https://<IP des Containers>:9443` und folge der
[Ersteinrichtung](setup.de.md).

## Was wohin kommt

| Pfad | Inhalt |
|------|--------|
| `/usr/local/bin/justdns` | Das Programm |
| `/usr/local/lib/justdns/` | Updater und mitgelieferte Bibliotheken |
| `/usr/share/justdns/` | GeoIP-Datenbanken und die Versionsdatei |
| `/var/lib/justdns/` | Listen, Protokolle, Einstellungen |
| `/var/lib/justdns-keys/` | Der Schlüssel für verschlüsselte Daten |
| `/var/log/justdns/` | Syslog-Ausgaben |
| `/etc/justdns/env` | Pfade und Zusatzeinstellungen |

Der Dienst läuft unter dem eigenen Benutzer `justdns`, nicht als root. Port 53
bekommt er über `CAP_NET_BIND_SERVICE`, nicht über Root-Rechte.

Der Schlüssel liegt mit Absicht außerhalb des Datenverzeichnisses, damit ein
Backup der Daten ihn nicht versehentlich mitnimmt. Mehr dazu unter
[Verschlüsselte Daten](secrets-at-rest.de.md).

## Updates

Updates laufen wie gewohnt über die Oberfläche unter **Zustand**. Der mitgelieferte
Dienst `justdns-updater` holt das Archiv der neuen Version, prüft es gegen die
veröffentlichte Prüfsummenliste, tauscht das Programm und startet den Dienst neu.
Kommt er nicht sauber hoch, geht der Updater selbständig auf die vorige Version
zurück.

Ein Update von Hand geht genauso wie die Erstinstallation: Archiv laden, Prüfsumme
prüfen, `./install.sh`. Daten, Schlüssel und `/etc/justdns/env` bleiben dabei
unangetastet.

Wenn du den Updater nicht willst:

```sh
JUSTDNS_WITH_UPDATER=no ./install.sh
```

Dann meldet die Oberfläche nur noch, dass eine neue Version da ist.

Weitere Einzelheiten stehen unter [Updates](updates.de.md).

## DHCP

Der DHCP-Server braucht zwei Rechte mehr, als die Vorgabe vergibt. Sie sind nicht
voreingestellt, weil `CAP_NET_RAW` auch das Mitlesen und Fälschen von Paketen auf
allen Schnittstellen erlaubt. Wer DHCP nutzt, trägt sie nach:

```sh
systemctl edit justdns
```

Dort einfügen:

```ini
[Service]
AmbientCapabilities=CAP_NET_BIND_SERVICE CAP_NET_RAW CAP_NET_BROADCAST
CapabilityBoundingSet=CAP_NET_BIND_SERVICE CAP_NET_RAW CAP_NET_BROADCAST
```

Danach `systemctl restart justdns`.

## Port 53 ist belegt

Manche Vorlagen bringen `systemd-resolved` mit, das selbst auf Port 53 hört. Das
Installationsskript sagt dir Bescheid, ändert aber nichts von sich aus. So gibst du
den Port frei:

```sh
mkdir -p /etc/systemd/resolved.conf.d
printf '[Resolve]\nDNSStubListener=no\n' > /etc/systemd/resolved.conf.d/justdns.conf
systemctl restart systemd-resolved
systemctl restart justdns
```

## Backup

Das automatische Backup auf eine NAS läuft wie im Container, über SMB oder NFS,
siehe [Backup](backup.de.md). Beides ist nach der Installation sofort nutzbar: der
Installer bringt `smbclient` mit, und die Bibliothek für NFS liegt im Archiv.

Von Hand sicherst du drei Dinge:

```sh
systemctl stop justdns
tar -czf justdns-backup.tar.gz /var/lib/justdns /var/lib/justdns-keys /etc/justdns
systemctl start justdns
```

Ohne `/var/lib/justdns-keys` sind verschlüsselte Daten im Backup wertlos. Bewahre
das Archiv entsprechend auf.

## Deinstallieren

```sh
cd "/root/justdns-$VER-linux-amd64"
./uninstall.sh
```

Das entfernt beide Dienste und das Programm. Daten, Schlüssel und Einstellungen
bleiben liegen, damit eine spätere Installation daran anknüpfen kann. Wenn du
wirklich alles loswerden willst:

```sh
rm -rf /var/lib/justdns /var/lib/justdns-keys /var/log/justdns /etc/justdns
userdel justdns
```

## Wenn etwas nicht läuft

Zustand und Protokoll des Dienstes:

```sh
systemctl status justdns
journalctl -u justdns -n 50
```

Startet der Dienst immer wieder neu, zeigt das `NRestarts`:

```sh
systemctl show justdns -p NRestarts -p SubState
```

Beim Update führt der Updater zwei Protokolle:

```sh
cat /var/lib/justdns/update/updater.log
cat /var/lib/justdns-update/install.log
```

Das Diagnose-Paket unter **Zustand** enthält `updater.log`, und bei einem
gescheiterten Update stehen dort auch die letzten Zeilen der Installationsausgabe.
Das ist der schnellste Weg, einen Fehler zu melden.

## Unterschiede zum Container

- Der Dienst meldet unter **Zustand** `systemd` als Supervisor und `lxc` als
  Laufzeit. Die Warnung, dass ein Neustart den Dienst endgültig beendet, erscheint
  deshalb nicht.
- Arbeitsspeicher und Plattenplatz zeigt die Oberfläche für den Container an, nicht
  für den Proxmox-Host.
- Updates kommen aus den Dateien am Release, nicht aus der Registry. Ein Tag ohne
  Archiv wird gar nicht erst angeboten.
