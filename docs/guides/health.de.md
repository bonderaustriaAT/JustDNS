# Zustand

*Eine englische Fassung dieses Leitfadens liegt daneben: [health.md](health.md).*

Die Seite **Zustand** (im Menü unter *Einstellungen*, nur für Admins) zeigt, wie es
jedem Knoten gerade geht: DNS, Container-RAM, Festplatte, Version und Updater. Ohne
Cluster steht dort nur dieser Knoten, mit [Hochverfügbarkeit](high-availability.de.md)
jeder Knoten des Clusters. Die Seite lädt alle 10 Sekunden neu.

Die Seite zeigt nur an. Aktualisiert wird unter **System & Diagnose** (siehe
[Updates](updates.de.md)), der Abgleich im Cluster steht unter **Hochverfügbarkeit**.

## Oben: das Urteil

Der Kopf zählt, wie viele Knoten gesund sind, und sagt, ob etwas zu tun ist. Gibt es
eine neue Version, steht sie dort mit einem Link zu **System & Diagnose**. Im Cluster
führt ein Link zu **Hochverfügbarkeit**.

## Je Knoten eine Karte

- **Container-RAM**: belegter Speicher des Containers, die Grenze (Limit von Docker
  oder des LXC) und die Spitze seit dem Start. Gemessen wird in der cgroup des
  Containers, wie bei `docker stats`, also ohne den Datei-Cache, den der Kernel jederzeit
  freigeben kann. Der RAM des Hosts zählt nicht mit. Läuft JustDNS direkt am Host,
  heißt das Feld **RAM des Dienstes**, die Grenze ist dann der RAM des Systems; direkt
  im LXC ist es der RAM des LXC. Hat ein Docker-Container kein eigenes Limit, sieht er
  die Grenze darüber (LXC oder Host) nicht: dann reicht der Balken bis knapp über die
  **Spitze** (Spitze bei 80 %), mit dem Hinweis **Kein Container-Limit sichtbar**. Siehe
  [RAM-Grenze im Container sichtbar machen](#ram-grenze-im-container-sichtbar-machen).
  **OOM** zählt, wie oft der Kernel den Container wegen der Grenze beendet hat.
- **Container-Festplatte**: freier Platz und Größe des Dateisystems, auf dem `/data`
  liegt, dazu wie viel JustDNS davon selbst belegt. Darunter steht, wo die Daten
  liegen: ein **Volume** mit Namen, ein **Ordner** des Hosts (Bind-Mount), die
  Festplatte des LXC oder die Systemplatte. Docker teilt einem Container meist keinen festen
  Plattenplatz zu, dann ist das der freie Platz des Volumes oder Ordners auf dem Host.
- **Version**, mit Hinweis, wenn eine neuere bereitsteht.
- **Läuft seit**: Zeit seit dem letzten Start.
- **Upstreams**: ob die Upstreams erreichbar sind.
- **CPU**: Anteil an den CPUs, die der Container nutzen darf, gemittelt über bis zu
  5 Minuten. Direkt nach dem Öffnen steht kurz „wird gemessen“.
- **Listen-Einträge**: geladene Regeln. Ein gelber Punkt heißt, der letzte
  Listen-Abgleich ist gescheitert.
- **Laufzeit**: Docker, Podman, LXC oder direkt am Host, bei Docker mit Netzmodus.
- **Updater-Container**: Läuft, Veraltet, Kein Lebenszeichen oder Nicht eingerichtet.
  Was zu tun ist, steht unter
  [Updater von Hand erneuern](updates.de.md#updater-von-hand-erneuern).
- Unten die DNS-Zugänge (UDP, TCP, DoT, DoH), Anfragen je Sekunde und aktive Geräte.

Die Farbe der Karte ist der schlechteste Wert: grün **Gesund**, gelb **Prüfen**, rot
**Störung**, grau **Unbekannt** (der Knoten meldet seinen Zustand noch nicht, etwa
weil er auf einer älteren Version läuft).

## Hinweise

Unter den Karten steht, was zu tun ist, je mit Link zur passenden Seite oder Doku:
ein Knoten ist nicht erreichbar, ein Teil ist ausgefallen, kein Upstream erreichbar,
OOM-Abbruch oder Container-RAM fast voll, Festplatte knapp, Listen-Abgleich gescheitert,
Updater veraltet, nicht eingerichtet oder ohne Lebenszeichen.

## Daten nicht in einem Volume

Liegt `/data` weder in einem Volume noch in einem Ordner des Hosts, sondern im
Container selbst, gehen Einstellungen, Listen und Protokolle beim nächsten Update
verloren. Die Karte wird dann rot. Abhilfe: zuerst unter **Einstellungen** ein Backup
ziehen, dann den Container mit einem Volume für `/data` neu anlegen (siehe
[Einrichtung](setup.de.md)) und das Backup einspielen.

## RAM-Grenze im Container sichtbar machen

Ein Docker-Container ohne Limit darf so viel RAM nutzen, wie das System darüber hat,
sieht diese Grenze aber nicht: `/proc/meminfo` zeigt im Container den RAM des Hosts,
auch wenn Docker in einem LXC läuft. Zustand misst den Balken dann an der Spitze. Zwei Wege:

- **Docker-Limit setzen** (empfohlen): in der Compose-Datei beim JustDNS-Dienst
  `mem_limit: 1g` (bei `docker run`: `--memory 1g`), mit Luft über der **Spitze** auf
  der Karte. Docker hält die Grenze ein, Zustand zeigt „von 1 GB“.
- **Docker im LXC (Proxmox)**: den RAM des LXC in den Container reichen, in der
  Compose-Datei unter `volumes:` `- /proc/meminfo:/proc/meminfo:ro`. Das geht nur, wenn
  der LXC LXCFS nutzt (bei Proxmox Standard). Zustand zeigt dann „von 4 GB verfügbar“
  mit dem RAM des LXC. Prüfen im LXC:
  `docker run --rm -v /proc/meminfo:/proc/meminfo:ro alpine head -1 /proc/meminfo`
  muss den RAM des LXC zeigen, nicht den des Hosts.

Danach den Container neu anlegen (`docker compose up -d`).

## Neustart

Die Zustand-Seite zeigt je Knoten einen Neustart-Knopf.
Nur Administratoren duerfen ihn nutzen.

- **Eigener Knoten**: der Dienst wird beendet und vom Supervisor (Docker, Podman,
  systemd, init) wieder gestartet. DNS pausiert kurz.
- **Anderer Knoten**: nur die Hauptnode darf einen Peer neu starten. Der Befehl wird
  ueber den verschluesselten HA-Kanal gesendet.
- **Bare Host**: laeuft der Dienst direkt auf dem Host ohne Container, warnt ein
  Hinweis, dass er nur zurueckkommt, wenn ein Supervisor ihn beobachtet.

Braucht eine Einstellung einen Neustart, erscheint nach dem Speichern ein Hinweis
oben in der Oberflaeche. Ein Klick auf "Jetzt neu starten" loest den Neustart aus,
"Spaeter" blendet den Hinweis bis zum naechsten Besuch aus.

Der Neustart ist ueber die Suche (Strg+K) als "Neustart" zu finden und oeffnet die
Zustand-Seite.

## Woher die Werte kommen

Jeder Knoten misst seine Werte selbst und schickt sie bei jedem Abgleich im Cluster
mit. Für einen anderen Knoten zeigt die Seite also den Stand seines letzten Abgleichs;
ist er nicht erreichbar, steht das oben auf seiner Karte.

- `GET /api/cluster/health`: **nur Admin**. Liefert je Knoten Id, Rolle, Adresse,
  Version, Startzeit, letzten Abgleich, Updater-Zustand (mit `beatMs`, dem letzten
  Lebenszeichen) und `health` mit `ram`, `cpuPct`, `disk`, `listeners`, `upstream`,
  `failing`, `qps`, `activeClients`, `cacheEntries`, `listEntries`, Listen-Abgleich und
  verfügbarer Version.

Quellen: `/proc/self/cgroup` und die Dateien der eigenen cgroup (`memory.current`,
`memory.max`, `memory.peak`, `memory.stat`, `memory.events`, `cpu.stat`, `cpu.max`;
bei cgroup v1 die entsprechenden Dateien), `statvfs` für `/data` und
`/proc/self/mountinfo` für die Herkunft des Mounts.
