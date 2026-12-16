# JustDHCP

JustDHCP ist ein eingebauter DHCPv4-Server. Er vergibt IPv4-Adressen, Gateway und DNS-Server automatisch an Geraete im Netzwerk.

## Aktivieren

Das Modul wird unter **Einstellungen > Module > JustDHCP** aktiviert. Nach dem Einschalten erscheint die Seite **JustDHCP** in der Navigation.

## Adresspool

Der Pool definiert den Bereich der automatisch vergebenen Adressen:

- **Pool-Start / Pool-Ende** — z.B. `192.168.1.100` bis `192.168.1.250`
- **Subnetz-Maske** — z.B. `255.255.255.0`
- **Gateway** — der Standard-Gateway fuer Clients (meist der Router)
- **DNS-Server** — wird automatisch auf die eigene IP gesetzt; kann manuell ueberschrieben werden
- **Domain** — optionaler lokaler Domainname (z.B. `lan`)
- **Lease-Dauer** — wie lange eine Adresse reserviert bleibt (Standard: 24 Stunden)

## Statische Zuweisungen

Unter "Statische Zuweisungen" kann eine feste IP an eine MAC-Adresse gebunden werden. Das Geraet bekommt dann immer dieselbe Adresse, unabhaengig vom Pool.

## Lease-Tabelle

Zeigt alle aktiven Leases: MAC-Adresse, IP, Hostname, Ablaufzeit und ob die Zuweisung statisch ist. Dynamische Leases koennen manuell geloescht werden.

## Netzwerk-Interface

Wenn der Server mehrere Netzwerkkarten hat, muss das Interface angegeben werden (z.B. `eth0`). Bei einer einzelnen Netzwerkkarte kann das Feld leer bleiben.

## Docker

DHCP benoetigt `network_mode: host` (Standard seit v0.59.1-rc2). Im Bridge-Mode funktioniert DHCP nicht, weil Broadcast-Pakete den Container nicht erreichen.

## Cluster (HA)

Im Cluster-Betrieb laeuft der DHCP-Server ausschliesslich auf dem Hauptnode. Leases werden lokal gespeichert und bei Bedarf an Follower repliziert. Bei einem Failover uebernimmt der neue Hauptnode den Server mit den zuletzt gespeicherten Leases.

## Hinweise

- Nur ein DHCP-Server sollte im Netzwerk aktiv sein. Den vorhandenen Router-DHCP deaktivieren bevor JustDHCP eingeschaltet wird.
- Aenderungen an Pool oder Gateway werden erst bei der naechsten Lease-Erneuerung wirksam.
- Leases werden periodisch (alle 5 Minuten) und beim Herunterfahren auf Festplatte gespeichert.
