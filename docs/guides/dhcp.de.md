# JustDHCP

*Eine englische Fassung dieser Anleitung liegt in [dhcp.md](dhcp.md).*

JustDHCP ist der eingebaute DHCPv4-Server von JustDNS. Er vergibt IPv4-Adressen, Gateway, DNS-Server und weitere Optionen automatisch an Geraete im Netzwerk. Seit der Multi-Pool-Erweiterung lassen sich mehrere Pools mit eigenen Ranges, Optionen und Lease-Dauern anlegen, etwa ein Pool fuer das Buero und einer fuer Gaeste.

## Einschalten

Schalte das Modul unter **Module > Uebersicht** auf der Karte **JustDHCP** ein. Danach erscheint die Seite **JustDHCP** in der Navigation. Ganz oben steht die Konfigurationsleiste mit **Netzwerk-Interface**, **Konflikt-Erkennung** und **DNS-Registrierung**, darunter folgen die Abschnitte **Adresspools**, **Statische Zuweisungen**, **Aktive Leases** und **Event-Log**.

Wichtig: Im Netzwerk darf nur ein DHCP-Server aktiv sein. Den Router-DHCP deaktivieren bevor JustDHCP eingeschaltet wird.

## Interface

In der Konfigurationsleiste der Seite **JustDHCP** waehlt man unter **Netzwerk-Interface** die Karte, auf der JustDHCP lauscht (z.B. `eth0`). Bei einer einzelnen Netzwerkkarte erkennt JustDHCP das Interface automatisch.

Das Auswahlfeld zeigt die Karten des Rechners. Die Auswahl wird beim Start uebernommen: JustDHCP antwortet dann nur auf dieser Karte. Ohne Auswahl antwortet es auf allen. Bei mehreren Netzen die Karte setzen, damit nicht ins Gastnetz oder Richtung Internet geantwortet wird. Die Aenderung wirkt nach einem Neustart des Moduls.

Gibt es die eingetragene Karte nicht oder fehlen die Rechte, laeuft DHCP weiter und antwortet auf allen Karten. Der Grund steht im Protokoll.

### Voraussetzung Host-Netzwerk

In Docker muss der Container mit `network_mode: host` laufen (Standard seit v0.59.1-rc2). Im Bridge-Mode erreichen Broadcast-Pakete den Container nicht, DHCP funktioniert dann nicht.

JustDNS prueft das selbst. Erkennt es den Bridge-Mode, laesst sich das Modul gar nicht erst einschalten, der Schalter bleibt gesperrt und die Seite nennt den Grund. Auch beim Start wird nicht gelauscht, wenn eine mitgebrachte Konfiguration das Modul eingeschaltet hat. Auf der Seite **Zustand** steht dann ein Hinweis.

Erlaubt sind: native Installation im LXC, Container mit `network_mode: host` sowie macvlan und ipvlan. Nur die Docker-Bridge ist gesperrt, weil DHCP dort nicht funktionieren kann.

### Im Cluster

Adressen vergibt nur der Hauptnode. Die anderen Nodes lauschen zwar, antworten aber nicht, sonst bekaeme ein Geraet widerspruechliche Antworten. Die Leases werden im Cluster abgeglichen, ein neuer Hauptnode vergibt also nicht doppelt. Auf einem Node, der gerade nicht vergibt, steht ein Hinweis auf der Seite JustDHCP.

## Pools

Ein Pool definiert einen Adressbereich und die Optionen, die Clients zusammen mit der IP bekommen. Du kannst mehrere Pools anlegen, etwa:

| Pool | Range | Verwendung |
|---|---|---|
| Buero | `192.168.10.100` bis `192.168.10.200` | Arbeitsgeraete |
| Gaeste | `192.168.20.100` bis `192.168.20.150` | Gastnetz |
| IoT | `192.168.30.50` bis `192.168.30.100` | Smart-Home-Geraete |

### Pool anlegen

Im Abschnitt **Adresspools** legst du mit **Pool hinzufuegen** einen Pool an:

- **Pool-Name**: ein sprechender Name wie `Buero` oder `Gaeste-WLAN`
- **Pool-Start / Pool-Ende**: der Adressbereich, z.B. `192.168.10.100` bis `192.168.10.200`
- **Subnetz-Maske**: z.B. `255.255.255.0` (`/24`)

Ohne weitere Einstellungen erbt der Pool die globalen Optionen. Alles Weitere laesst sich pro Pool anpassen.

### Pool-Optionen

Jeder Pool hat eigene Optionen, die Clients bei der Adressvergabe erhalten:

| Option | Beispiel | Beschreibung |
|---|---|---|
| **Gateway** | `192.168.10.1` | Standard-Gateway fuer Clients (meist der Router) |
| **DNS-Server** | `192.168.10.5` | Wird automatisch auf die JustDNS-IP gesetzt; ueberschreibbar |
| **Domain** | `buero.lan` | Lokaler Domainname fuer Clients |
| **NTP-Server** | `192.168.10.1` | Zeitserver fuer Clients |
| **Lease-Dauer** | `86400` | Wie lange eine Adresse reserviert bleibt, in Sekunden (Standard: 24 Stunden) |

Kuerze Lease-Dauern (z.B. 3600 fuer eine Stunde) eignen sich fuer Gaeste-Pools, in denen Geraete kommen und gehen. Laengere Dauern (86400 oder mehr) fuer feste Arbeitsplaetze.

### Aus einer aelteren Version

Eine Konfiguration aus der Zeit vor den Pools wird beim Laden automatisch umgestellt: aus dem einzelnen Adressbereich wird ein Pool namens **Standard**, der Maske, Gateway, DNS-Server, Domain und Lease-Dauer von frueher uebernimmt. Zu tun ist dafuer nichts.

### Exclude-Ranges

Innerhalb eines Pools lassen sich Bereiche ausschliessen. JustDHCP vergibt keine Adressen aus diesen Ranges, auch wenn sie im Pool-Bereich liegen. Typischer Einsatz: ein Switch oder Drucker hat eine feste IP mitten im Pool-Bereich.

Klappe den Pool im Abschnitt **Adresspools** auf und trage unter **Ausgeschlossene Bereiche** Start- und End-IP ein. Mehrere Ranges pro Pool sind moeglich:

```
Pool:     192.168.10.100 - 192.168.10.200
Exclude:  192.168.10.120 - 192.168.10.125   (Drucker, Switches)
Exclude:  192.168.10.180 - 192.168.10.185   (Management-Geraete)
```

## Statische Leases

Eine statische Zuweisung bindet eine MAC-Adresse an eine feste IP. Das Geraet bekommt bei jeder Anfrage dieselbe Adresse, unabhaengig vom Pool. Statische Leases eignen sich fuer Server, NAS, Drucker und andere Geraete, die immer unter derselben IP erreichbar sein sollen.

Der Abschnitt **Statische Zuweisungen** listet jede feste Bindung mit **MAC**, **IP**, **Hostname** und **Pool**.

### Zuweisung anlegen

Es gibt zwei Wege, eine statische Zuweisung zu erstellen:

1. **Aus einem laufenden Lease**: Im Abschnitt **Aktive Leases** die Schaltflaeche **Statisch machen** in der Zeile. MAC, IP und Pool werden uebernommen, der Hostname wenn vorhanden ebenfalls.
2. **Manuell**: Im Abschnitt **Statische Zuweisungen** die Schaltflaeche **Zuweisung anlegen**. MAC-Adresse, IP, optional Hostname und Pool eintragen und speichern. Das Geraet muss dafuer nicht im Netz sein.

### Zuweisung bearbeiten

Jede Zeile hat eine **Bearbeiten**-Schaltflaeche, die IP, Hostname und Pool direkt in der Tabelle aenderbar macht. Die MAC-Adresse ist fest und laesst sich nicht aendern. Geloescht wird ueber das Papierkorb-Symbol.

### Hostname fixieren

Standardmaessig uebernimmt JustDHCP bei jeder Lease-Erneuerung den Hostnamen, den das Geraet meldet (DHCP-Option 12). Viele Geraete senden dabei kryptische oder leere Namen, die einen manuell eingetragenen Hostnamen ueberschreiben.

Mit dem **Pin-Symbol** neben dem Hostnamen in der Tabelle laesst sich der Name fixieren. Ein fixierter Hostname wird bei DHCP-Renewals nicht mehr vom Geraet ueberschrieben. Der Pin wird automatisch gesetzt, wenn der Hostname in der Tabelle manuell bearbeitet wird.

Zum Aufheben erneut auf das Pin-Symbol klicken. Danach uebernimmt JustDHCP wieder den vom Geraet gemeldeten Namen.

Statische Leases haben Vorrang vor dynamischen. Fragt ein Geraet mit einer bekannten MAC-Adresse an, bekommt es die zugewiesene IP, auch wenn der Pool eine andere vergeben wuerde.

## Lease-Verwaltung

Der Abschnitt **Aktive Leases** zeigt alle laufenden Zuweisungen:

| Spalte | Inhalt |
|---|---|
| **IP** | Die vergebene Adresse |
| **MAC** | Die MAC-Adresse des Clients |
| **Vendor** | Hersteller-Erkennung anhand des MAC-Prefix (z.B. Apple, Samsung, Shelly, AVM) |
| **Hostname** | Vom Client gemeldeter Name |
| **Pool** | Welchem Pool der Lease zugeordnet ist |
| **Vergeben** | Wann der Lease vergeben wurde |
| **Laeuft ab** | Verbleibende Zeit bis zum Ablauf |

Jede Spalte ist **sortierbar**: ein Klick auf den Spaltenkopf sortiert aufsteigend, ein weiterer absteigend.

Gefiltert wird ueber die Suche nach MAC, IP oder Hostname und ueber die Pool-Auswahl. Statische Zuweisungen stehen im eigenen Abschnitt darueber, nicht in dieser Liste. Dynamische Leases koennen manuell geloescht werden, die Adresse ist danach sofort wieder frei.

### Export

Die Schaltflaeche **Export (CSV)** im Abschnittskopf laedt alle aktiven Leases als CSV-Datei herunter, geeignet fuer Inventur, Netzwerkdokumentation oder Import in andere Werkzeuge.

### Live-Aktualisierung

Der Schalter **Live** im Abschnittskopf aktiviert eine automatische Aktualisierung alle fuenf Sekunden. Damit sieht man neue Leases und Aenderungen ohne manuelles Neuladen.

Leases werden im Fuenf-Sekunden-Takt gespeichert, sobald sich etwas geaendert hat, das Event-Log alle fuenf Minuten. Beim Herunterfahren wird beides geschrieben.

## Event-Log

Der Abschnitt **Event-Log** protokolliert alle DHCP-Vorgaenge:

| Ereignis | Bedeutung |
|---|---|
| **Suche** (Discover) | Client sucht einen DHCP-Server |
| **Angebot** (Offer) | JustDHCP bietet eine Adresse an |
| **Anfrage** (Request) | Client fordert die angebotene Adresse an |
| **Bestaetigt** (Ack) | JustDHCP bestaetigt die Vergabe |
| **Abgelehnt** (Nak) | JustDHCP lehnt die gewuenschte Adresse ab |
| **Freigegeben** (Release) | Client gibt die Adresse freiwillig zurueck |
| **Zurueckgewiesen** (Decline) | Client lehnt die Adresse ab (z.B. Konflikt erkannt) |
| **Abgelaufen** (Expire) | Lease ist abgelaufen |
| **Fest vergeben** (Static) | Adresse kam aus einer statischen Zuweisung |
| **Konflikt** (Conflict) | Adresskonflikt erkannt (siehe unten) |

Jeder Eintrag zeigt Zeitstempel, beteiligte MAC/IP, Pool und Details. Gefiltert wird nach Pool, Ereignistyp und Zeitraum (Von/Bis). Das Log haelt die letzten 10.000 Eintraege, aeltere fallen heraus.

## Conflict Detection

Die Konflikt-Erkennung ist ab Werk aus und wird in der Konfigurationsleiste eingeschaltet.

Ist sie an, prueft JustDHCP vor jeder Adressvergabe per ICMP-Ping, ob die Adresse bereits belegt ist. Antwortet ein Geraet, wird die Adresse uebersprungen und eine Stunde gesperrt, der Konflikt landet im Event-Log. Der Client bekommt die naechste freie Adresse. Nach fuenf Konflikten hintereinander vergibt JustDHCP die naechste Adresse ohne weitere Pruefung und schreibt das ins Protokoll.

Nicht geprueft werden Adressen, die das Geraet schon hat: auf einen Ping dorthin antwortet es selbst. Verlaengerungen und feste Vergaben laufen also ohne Wartezeit.

Darf der Container kein ICMP senden, laesst sich nicht pruefen. JustDHCP vergibt dann wie ohne Konflikt-Erkennung, nennt das auf der Seite JustDHCP und schreibt es einmal ins Protokoll.

Conflict Detection schuetzt vor doppelten IPs, wenn ein Geraet eine statische IP hat, die im Pool-Bereich liegt, oder wenn ein anderer DHCP-Server versehentlich noch aktiv war.

Der Schalter gilt fuer den ganzen Server, nicht je Pool. In Netzen mit sehr vielen Clients beschleunigt das Abschalten die Vergabe, weil der Ping-Timeout entfaellt.

## DNS-Registrierung

Der Schalter **DNS-Registrierung** steht in der Konfigurationsleiste und ist ab Werk aus. Ist er an, legt JustDHCP fuer jeden vergebenen Lease einen A-Record an. Damit ist ein Geraet sofort unter seinem Hostnamen erreichbar, ohne dass jemand den Eintrag von Hand pflegt.

- Eingetragen wird ein **A-Record** in der Zone `dhcp`, also `hostname.dhcp`.
- Die Zone ist fest, sie laesst sich nicht umstellen. Fehlt sie, legt JustDHCP sie beim ersten Eintrag an.
- Die TTL betraegt **60 Sekunden**, damit ein Adresswechsel schnell im Netz ankommt.
- Einen **PTR-Record** (Reverse-Lookup von IP auf Hostname) gibt es nicht.
- Bei **Ablauf** und **Freigabe** eines Lease wird der Eintrag wieder entfernt, ebenso beim Loeschen eines Lease auf der Seite JustDHCP.

Als Name dient der vom Client gemeldete Hostname, nur das erste Label und in Kleinbuchstaben: aus `Laptop.fritz.box` wird `laptop.dhcp`. Meldet ein Client keinen Hostnamen, oder enthaelt der Name Zeichen ausser `a-z`, `0-9` und Bindestrich, wird kein Eintrag angelegt.

## PXE/TFTP-Boot

Fuer Netzwerk-Boot (PXE) koennen pro Pool zwei zusaetzliche Optionen gesetzt werden:

- **Next-Server** (DHCP-Option 66): die IP des TFTP-Servers, z.B. `192.168.10.5`
- **Boot-Filename** (DHCP-Option 67): der Pfad zur Boot-Datei, z.B. `pxelinux.0` oder `grub/grubx64.efi`

Damit laesst sich z.B. ein Installations-Server aufbauen, der neue Rechner automatisch ueber das Netz bootet. Setze die PXE-Optionen nur in dem Pool, aus dem die zu bootenden Geraete ihre Adresse beziehen.

## Vendor/Client Class Matching

Pools und Optionen lassen sich nach Geraetetyp zuweisen. DHCP-Clients senden in ihren Anfragen Vendor Class (Option 60) und Client Class Identifiers, die den Geraetetyp beschreiben.

Beispiele:

| Vendor Class | Geraetetyp |
|---|---|
| `MSFT 5.0` | Windows-Client |
| `android-dhcp` | Android-Geraet |
| `udhcp` | Embedded Linux |
| `PXEClient:Arch:00000` | PXE-Boot-Client (BIOS) |

Klappe den Pool im Abschnitt **Adresspools** auf und trage unter **Vendor Class** den Text ein. Je Pool ist genau ein Eintrag moeglich. Verglichen wird als Teilzeichenkette: steht dort `PXEClient`, passt jeder Client, dessen Vendor Class diesen Text enthaelt. Platzhalter wie `*` gibt es nicht. Passt die Anfrage eines Clients, bekommt er eine Adresse aus diesem Pool.

Typischer Einsatz: PXE-Clients automatisch in einen Boot-Pool mit TFTP-Optionen leiten, waehrend alle anderen den normalen Pool bekommen.

## DHCP-Relay

JustDHCP unterstuetzt Relay-Agents fuer VLAN-uebergreifende Adressvergabe. In einem Netzwerk mit mehreren VLANs braucht nicht jedes VLAN einen eigenen DHCP-Server. Stattdessen leitet ein Relay-Agent (meist der Router) die DHCP-Anfragen weiter.

So funktioniert es:

1. Der Router in VLAN 20 leitet DHCP-Anfragen an JustDHCP weiter und setzt dabei die **giaddr** (Gateway IP Address) auf seine IP in VLAN 20, z.B. `192.168.20.1`.
2. JustDHCP erkennt an der giaddr, aus welchem Subnetz die Anfrage kommt, und waehlt den passenden Pool.
3. Die Antwort geht ueber den Relay-Agent zurueck an den Client.

Setzt ein Relay-Agent die giaddr nicht, wertet JustDHCP **Option 82** (Relay Agent Information) aus und nimmt die Adresse aus Suboption 5 (Link Selection).

Damit das funktioniert, muss fuer jedes Subnetz ein Pool existieren, dessen Range im richtigen Subnetz liegt:

```
Pool "Buero":    192.168.10.100 - 192.168.10.200   (VLAN 10)
Pool "Gaeste":   192.168.20.100 - 192.168.20.150   (VLAN 20)
```

Welcher Pool genommen wird, entscheidet sich in dieser Reihenfolge: erst ein Pool, in dessen Subnetz die giaddr liegt, dann ein Pool mit passender Vendor Class, sonst der erste aktive Pool mit einer freien Adresse. Das Subnetz des Interface spielt dabei keine Rolle. Lokale Clients ohne Relay und ohne Vendor Class landen also im ersten aktiven Pool, der noch Adressen hat.

## HA/Cluster

Im Cluster-Betrieb laeuft der DHCP-Server ausschliesslich auf dem Hauptnode. Leases werden lokal gespeichert und an Follower repliziert. Bei einem Failover uebernimmt der neue Hauptnode den Server mit den zuletzt synchronisierten Leases.

Was synchronisiert wird:

- Pools, Optionen und Exclude-Ranges
- Statische Zuweisungen
- Aktive Leases

Pools und statische Zuweisungen aendern sich selten und werden sofort synchronisiert. Aktive Leases werden periodisch uebertragen. Nach einem Failover kann es daher kurzzeitig vorkommen, dass ein Lease auf dem neuen Hauptnode noch nicht bekannt ist. Der Client erneuert in dem Fall seinen Lease.

Zuerst alle Nodes aktualisieren, dann JustDHCP einschalten. Aeltere Nodes ohne Multi-Pool-Unterstuetzung koennen den Dienst nicht uebernehmen.

## Docker

DHCP braucht Zugriff auf das physische Netzwerk. In Docker bedeutet das:

```yaml
services:
  justdns:
    image: ghcr.io/bonderaustriaAT/justdns:latest
    network_mode: host
    # ...
```

`network_mode: host` ist Standard seit v0.59.1-rc2. Im Bridge-Mode funktioniert DHCP nicht, weil Broadcast-Pakete (255.255.255.255) den Container nicht erreichen.

Bei `network_mode: host` sieht JustDHCP alle Interfaces des Hosts. Waehle in der Konfigurationsleiste das richtige Interface, falls der Host mehrere hat.

## Troubleshooting

### Client bekommt keinen Lease

1. **Anderer DHCP-Server aktiv?** Pruefe, ob der Router oder ein anderes Geraet DHCP vergibt. Zwei DHCP-Server im selben Netz fuehren zu Konflikten.
2. **Richtiges Interface?** In der Konfigurationsleiste pruefen, ob JustDHCP auf dem Interface lauscht, an dem die Clients haengen.
3. **Docker Bridge-Mode?** DHCP braucht `network_mode: host`.
4. **Pool voll?** Wenn alle Adressen im Pool vergeben sind, bekommen neue Clients keinen Lease. Pool vergroessern oder Lease-Dauer verkuerzen.
5. **Firewall?** Ports 67 (Server) und 68 (Client) muessen auf UDP offen sein.

### Client bekommt die falsche IP oder den falschen Pool

1. **Statische Zuweisung?** Statische Leases haben Vorrang. Pruefe im Abschnitt **Statische Zuweisungen**, ob fuer die MAC eine Zuweisung existiert.
2. **Vendor Class?** Wenn ein Pool an eine Vendor Class gebunden ist, landen nur passende Clients dort.
3. **DHCP-Relay?** Bei Relay pruefe die giaddr. Der Pool muss zum Subnetz der giaddr passen.
4. **Exclude-Range?** Die gewuenschte IP koennte in einem Ausschlussbereich liegen.

### Adresskonflikt

Conflict Detection im Event-Log pruefen. Typische Ursachen:

- Ein Geraet hat eine statische IP im Pool-Bereich, ist aber nicht als statische Zuweisung eingetragen.
- Ein zweiter DHCP-Server war zwischenzeitlich aktiv.
- Ein Geraet wurde in ein anderes Subnetz verschoben, haelt aber seinen alten Lease.

### DNS-Eintraege fehlen

1. **Schalter an?** Die DNS-Registrierung auf der Seite JustDHCP pruefen.
2. **Hostname vorhanden?** Clients ohne gemeldeten Hostnamen bekommen keinen Eintrag.
3. **Zone `dhcp` vorhanden?** Unter JustZone nachsehen, ob die Zone da und aktiv ist.

## Benachrichtigungen

JustDHCP nutzt das vorhandene Benachrichtigungssystem (E-Mail, Webhook, etc.) fuer drei Ereignisse:

| Ereignis | Ausloeser |
|---|---|
| **Pool fast voll** | Mehr als 90 % der Adressen in einem Pool vergeben |
| **IP-Konflikt** | Conflict Detection erkennt eine doppelte Adresse |
| **Neues Geraet** | Ein bisher unbekanntes Geraet bezieht erstmals eine Adresse |

Die Benachrichtigungen werden automatisch verschickt, sobald unter **Einstellungen > Benachrichtigungen** mindestens ein Kanal eingerichtet und aktiv ist. Pro Ereignis wird nur einmal benachrichtigt, bis sich der Zustand aendert (z.B. Pool faellt unter 90 %).

## Hinweise

- Aenderungen an Pools, Optionen oder Gateway werden erst bei der naechsten Lease-Erneuerung wirksam. Wer sofortige Wirkung braucht, loescht den betroffenen Lease manuell.
- Leases liegen in `dhcp-leases.json` im Datenverzeichnis und sind Teil des [Backups](backup.de.md).
- Pool-Konfiguration liegt in `dhcp-pools.json`, statische Zuweisungen in `dhcp-static.json`.
