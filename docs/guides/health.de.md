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
  heißt das Feld **RAM des Dienstes**. Ohne eigenes Limit für den Container steht dort
  der RAM, den der Container sieht (im LXC der RAM des LXC, sonst der des Hosts), mit
  dem Zusatz **kein Container-Limit**. JustDNS darf dann bis dorthin wachsen. **OOM**
  zählt, wie oft der Kernel den Container wegen der Grenze beendet hat.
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
