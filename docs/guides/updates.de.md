# JustDNS aktualisieren

*Eine englische Fassung dieser Anleitung liegt unter [updates.md](updates.md).*

JustDNS prüft selbstständig auf neue Versionen und zeigt eine neue Ausgabe auf der
Seite **System & Diagnose** mit Änderungsprotokoll und einem **Jetzt aktualisieren**-Knopf
an. Ein Klick legt ein Backup an, lädt die neue Version und startet den
Container neu, ohne SSH, ohne `docker`-Befehle. Kommt die neue Version nicht gesund
hoch, rollt der Updater von selbst auf die vorherige zurück.

Diese Anleitung beschreibt den Weg mit Docker. Läuft JustDNS ohne Docker als
systemd-Dienst, bleibt die Bedienung gleich; was technisch anders läuft, steht
unter [Installation ohne Docker](#installation-ohne-docker-systemd).

## Erkennen, dass ein Update bereitsteht

Jede Node prüft alle dreißig Minuten leise die Docker-Registry (ghcr.io) nach dem
neuesten Release-Tag (kein Konto, kein Token nötig, es werden nur öffentliche Tags
gelesen; die GitHub API wird nur noch für das Änderungsprotokoll gefragt), und das
Öffnen der Seite System & Diagnose löst ebenfalls eine frische Prüfung aus. Gibt es eine neuere
Version:

- Oben im Dashboard erscheint für Admins ein **grünes Banner** mit Link zum Update.
- Die Seite **System & Diagnose** zeigt eine **Update**-Karte mit der neuen Version,
  den Neuerungen (direkt aus dem Änderungsprotokoll) und dem **Jetzt aktualisieren**-Knopf.

Mit **Erneut prüfen** auf der Karte kannst du jederzeit sofort nachsehen. Ohne deinen
Klick wird nie etwas geladen oder installiert. Für eine abgeschottete Installation
lässt sich die Prüfung im Hintergrund über die Einstellung `updateChecks` abschalten
(über die Einstellungs-API auf `false` setzen); im Dashboard gibt es dafür keinen
Schalter.

### Sprache des Änderungsprotokolls

Das Änderungsprotokoll auf der Update-Seite erscheint in der im UI eingestellten
Sprache (Deutsch oder Englisch).

### GitHub-Limit für Anfragen

Die Versionsprüfung selbst läuft über die Docker-Registry (ghcr.io) und unterliegt
keinem Limit. GitHub wird nur noch für das Änderungsprotokoll und den Workflow-Status
gefragt (maximal ein Aufruf pro Prüfung, statt vorher vier). Ist das GitHub-Limit
trotzdem erreicht, wird das Update weiterhin erkannt und angeboten, nur ohne
Änderungsprotokoll; die Karte zeigt dann **GitHub-Limit für Anfragen erreicht** mit dem
Zeitpunkt, ab dem das Protokoll wieder verfügbar ist.

Passiert das öfter, gib JustDNS ein GitHub-Token: `JUSTDNS_GITHUB_TOKEN` am
JustDNS-Container setzen (ein fine-grained Token ohne Rechte reicht, es liest nur
öffentliche Daten). Mit Token liegt das Limit bei 5000 Anfragen pro Stunde, und
unveränderte Antworten (HTTP 304) zählen gar nicht.

### Update-Kanal

Auf der Karte wählst du auch den **Update-Kanal** dieses Knotens: **Stable** (nur
geprüfte Releases, Standard für jeden Knoten) oder **Beta** (Vorabversionen wie
`v1.2.0-rc1`, zum Testen). Die Wahl gilt je Knoten und liegt auf dem Datenträger
(`/data/update/channel`); `JUSTDNS_UPDATE_CHANNEL` setzt den Standard, solange nichts
gespeichert ist. Ein Beta-Update braucht ein Updater-Sidecar, das neu genug für
Vorabversionen ist; die Karte weist darauf hin, wenn das Sidecar zu alt ist.

## Ein-Klick-Update durchführen

Drücke **Jetzt aktualisieren**. Es öffnet sich ein Dialog, der:

1. Nach einem **Verschlüsselungspasswort** fragt, zweimal eingegeben, um einen
   Tippfehler zu fangen. Das Backup wird damit verschlüsselt und ist nie im
   Klartext lesbar. Behalte das Passwort: es gibt keine Wiederherstellung, und
   ohne es lässt sich das Backup nicht zurückspielen.
2. Einen **Backup-Pfad vorschlägt** auf dem Datenträger (z. B.
   `/data/backups/justdns-backup-…`). Er muss ein neuer Dateiname direkt unter
   `/data/backups` sein, damit das Backup das Neuerstellen des Containers übersteht
   (genau darum geht es); eine vorhandene Datei wird nie überschrieben. Dieses Backup
   schreibt der Server **von selbst, bevor irgendetwas passiert**, das Update hängt also
   an keinem Download.
3. Optional **Wiederherstellungsdatei herunterladen** anbietet, damit du
   zusätzlich eine Kopie auf dem eigenen Rechner behältst. Der Schritt ist
   freiwillig — überspringe ihn ruhig auf dem Handy, wo eine heruntergeladene
   Datei eh niemandem nützt.

Drücke **Update starten**. JustDNS schreibt das verschlüsselte Backup, dann lädt der
Updater das neue Image und erstellt den Container neu. Die Karte zeigt den Fortschritt
(*laden → neu starten → auf Neustart warten*); das Dashboard verbindet sich kurz
neu, während die neue Version hochkommt, meldet dann Erfolg und lädt sich in der neuen
Version neu.

**Kommt die neue Version nicht gesund hoch**, setzt der Updater die vorherige Version
wieder ein und erstellt den Container damit neu. Die Karte meldet das Update dann als
fehlgeschlagen, mit einer Nachricht, auf welche Version zurückgerollt wurde. Verloren
geht nichts: Datenträger und Sicherheits-Backup bleiben, wie sie waren.

In einem [Hochverfügbarkeits](high-availability.de.md)-Cluster mit Hauptnode werden
Updates von der Hauptnode aus verwaltet: Die Karte eines Followers weist darauf hin, und
die Hauptnode kann einzelne Knoten oder den ganzen Cluster in sicherer Reihenfolge
aktualisieren.

### Große Versionssprünge (geprüfte Stufen)

Wer lange nicht aktualisiert hat, springt nicht in einem Satz auf die neueste
Version. JustDNS führt alte Installationen in Stufen nach oben, und diese Stufen
werden geprüft.

Die Stufen stehen als Liste im Quellcode
(`crates/justdns-web/src/upgrade-baselines.txt`). Von jeder Stufe aus wird der
Weg zur nächsten in der CI geprüft, soweit die alten Images noch in der Registry
liegen: alte Version startet, legt Konten, Listen, Geräte und Einstellungen an,
neue Version muss alles unverändert vorfinden. Vom letzten Eintrag aus wird
zusätzlich der Sprung auf jedes neue Release geprüft, auf beiden Architekturen.

Steht dein Stand unter einer Stufe, die selbst noch vor dem neuesten Release
liegt, zeigt die Karte **Nächste Stufe: vX.Y.Z** und aktualisiert dorthin statt
auf die neueste Version. Danach erscheint das nächste Update, bis du oben
angekommen bist. Beim Ein-Klick-Update gilt dabei für jede Stufe dasselbe wie
sonst: verschlüsseltes Backup vorher, automatischer Rückfall auf die alte
Version, wenn die neue nicht gesund hochkommt.

Beim Rückfall gibt es eine Grenze, die du kennen solltest: seit v0.37.0 sind
Konfiguration, Konten und Backups verschlüsselt. Eine Version davor kann diese
Daten nicht lesen und startet darauf nicht. Kommst du von einem Stand unter
v0.37.0, ist der Weg zurück deshalb nicht der Container, sondern das Backup, das
vor dem Update geschrieben wurde. Über dieser Grenze läuft der Rückfall normal,
und die Prüfung fährt ihn bei jedem Release mit.

Für die Wege im Einzelnen:

- **Ein-Klick-Update:** Ziel ist die Stufe, der Dialog nennt sie.
- **Von Hand** (Installation ohne Updater): Der angezeigte Befehl trägt die Stufe
  als `JUSTDNS_TAG` ein, nicht die neueste Version. Backup und Rückfall gibt es
  auf diesem Weg nicht, lade dir vorher die Wiederherstellungsdatei herunter.
- **Cluster:** Das Ziel gibt der älteste Knoten vor; Knoten, die schon darüber
  liegen, bleiben unberührt. Liegen die Knoten weit auseinander, braucht es
  mehrere Läufe, und zwischen ihnen steht der Cluster auf mehreren Versionen.

Eine Stufe wird nur ergänzt, nie entfernt: sonst verlören alte Installationen
ihren geprüften Weg nach oben. Fehlt das Image einer Stufe in der Registry, kommt
der Ein-Klick-Weg dort nicht weiter; dann hilft der Weg von Hand mit einem Tag,
das es gibt, und ein Hinweis an uns, damit die Stufe wieder erreichbar wird.

Zwei Dinge, die du nebenbei merkst: eine Version erscheint in der Update-Prüfung
erst, wenn ihr Release-Lauf vollständig grün war, der Upgrade-Test eingeschlossen.
Fällt er durch, bleibt die Version aus, auch wenn das Image schon existiert. Und
die Sprünge werden wöchentlich nachgefahren, damit ein Weg nicht still verfällt,
während niemand hinsieht.

### Nach dem Update

Nichts zu tun. Nach einem erfolgreichen Update liegen auf dem Host genau zwei Images,
die eben installierte Version und die davor. Ein manuelles Zurückrollen ist also stets
einen Schritt entfernt, ältere Images verschwinden automatisch. Der Updater räumt sie
direkt nach dem Update und bei jedem eigenen Start auf, es gibt keinen Knopf zu drücken.

### Von Hand zurückrollen

Jede Version stempelt den Datenträger mit ihrem Datenformat (`/data/.justdns-format`).
Eine Version verweigert den Start auf Daten, die in einem neueren Format geschrieben
wurden, als sie versteht, und meldet das in ihrem Log, statt sie zu beschädigen: erneut
aktualisieren oder das Backup von vor dem Update zurückspielen. Weiter als bis zur
Vorgängerversion zurückzugehen geht nicht immer: Versionen unter v0.48.1 können die
HA-Zustandsdatei (`ha.json`) nicht lesen, Versionen unter v0.47 keine IP-Feeds. In einem
Cluster aktualisierst du die Follower vor der Hauptnode.

**Cluster auf 0.57.12-rc1, -rc2 oder -rc3.** Diese drei Beta-Versionen können
untereinander nicht reden: Ihr Peer-Token band den Pfad samt Abfrageteil, der
Endpunkt kennt aber nur seinen festen Pfad, also antworten die Nodes einander mit
401. Folge: Das Cluster-Update bricht in der Vorabprüfung ab, und das Protokoll
zeigt auf jeder Node nur die eigenen Anfragen. Die Vorabprüfung läuft vor allem
anderen, darum wird keine Node angefasst und der Cluster bleibt wie er ist.
Behoben ab 0.57.12-rc4.

So kommst du aus einem Cluster auf rc1 bis rc3 heraus, alles von der **Hauptnode**
aus, unter *Einstellungen > Hochverfügbarkeit*: Jede Node in der Liste hat dort
**Aktualisieren**, das nur diese eine Node aktualisiert und ohne die Vorabprüfung
auskommt. Erst die Follower, einen nach dem anderen und jeden fertig abwarten, dann
die Hauptnode selbst. Auf einem Follower geht es nicht, dessen eigene Update-Karte
verweist nur auf die Hauptnode; und *Jetzt aktualisieren* auf der Hauptnode ist das
Cluster-Update, das ja gerade abbricht. Sobald eine Node ab rc4 läuft, funktioniert
das Cluster-Update wieder, auch gemischt mit älteren Nodes.

## Installationen ohne Updater (manueller Ausweg)

Ein-Klick-Updates brauchen die offizielle Installation (siehe unten), die einen
kleinen **Updater**-Container mitbringt. Auf einer Installation ohne ihn zeigt der
**Jetzt aktualisieren**-Dialog stattdessen den genauen Befehl für deinen Docker-Host —
und lässt dich die Wiederherstellungsdatei trotzdem zuerst herunterladen. Das
Update ist dann ein Copy-&-Paste.

## Die offizielle Installation (damit Ein-Klick-Updates gehen)

Das Ein-Klick-Update treibt ein **Updater-Sidecar**: ein winziger Container, der den
Docker-Socket hat und den JustDNS-Container für dich neu erstellt. Der DNS-Prozess
selbst bekommt den Socket nie. Installation mit dem beiliegenden Compose-File:

```sh
# aus dem Verzeichnis deploy/ eines Checkouts oder den Dateien unter /opt/justdns
cp .env.example .env     # JUSTDNS_IMAGE / JUSTDNS_TAG bei Bedarf anpassen
docker compose up -d
```

Das startet zwei Container: `justdns` (Resolver und Dashboard) und
`justdns-updater` (das Sidecar, ohne Ports und ohne eingehendes Netz). Ab da sind
Updates ein Klick im Dashboard.

### Jede andere Installation: Updater dazustellen

Der Updater hängt nicht an dieser Compose-Datei. Er läuft mit einem Compose-Stack unter
beliebigem Projektnamen, mit `docker run`, Portainer, Unraid und Synology. Er braucht den
Docker-Socket und dasselbe Datenvolume wie JustDNS:

```sh
docker run -d --name justdns-updater --restart unless-stopped \
  -v /var/run/docker.sock:/var/run/docker.sock \
  -v justdns-data:/data \
  -e JUSTDNS_IMAGE=ghcr.io/bonderaustriaat/justdns \
  -e JUSTDNS_CONTAINER=justdns \
  ghcr.io/bonderaustriaat/justdns-updater:latest
```

Im Beta-Kanal nimmst du `justdns-updater:beta`. Danach hält sich der Updater selbst
aktuell. Ersetze `justdns-data` durch das Volume (oder den Host-Ordner), das in deinem
JustDNS-Container unter `/data` hängt, und `justdns` in `JUSTDNS_CONTAINER` durch den Namen
des Containers (den Namen, nicht die ID: die ID ändert sich bei jedem Update). Ohne `JUSTDNS_CONTAINER` sucht der Updater zuerst den Dienst `justdns` im
eigenen Compose-Projekt, dann einen Container namens `justdns`, dann den einzigen Container
mit dem JustDNS-Image. Hat JustDNS gar kein Datenvolume (anonyme Volumes), starte den
Updater mit `--volumes-from justdns` statt `-v …:/data`.

Das Standard-Image kommt aus der **GitHub Container Registry** (`ghcr.io`), bei jedem
Release von GitHub Actions gebaut — läuft also überall ohne Login. Zum Selbst-Hosten
des Images `JUSTDNS_IMAGE` (und `JUSTDNS_UPDATER_IMAGE`) in der `.env` auf dein eigenes
Registry zeigen lassen.

---

## Updater von Hand erneuern

Ein Updater von vor v0.56.0 kann sich noch nicht selbst aktualisieren, und eine
Installation ohne Updater aktualisiert nur von Hand. Die Seite **Zustand** zeigt das je
Knoten im Kasten **Updater-Container**:

- **Läuft**: meldet sich regelmäßig und erneuert sich selbst. Nichts zu tun.
- **Veraltet**: meldet sich, kann sich aber nicht selbst erneuern. Einmal von Hand
  erneuern, danach hält er sich selbst aktuell.
- **Nicht eingerichtet**: es gab nie ein Lebenszeichen. Updates gehen nur von Hand,
  bis ein Updater dazukommt.
- **Kein Lebenszeichen**: siehe [Updater meldet sich nicht](#updater-meldet-sich-nicht).

Bei **Veraltet** und **Nicht eingerichtet** zeigen die Seiten **Zustand** (unter
**Hinweise**) und **System & Diagnose** (Karte **Update**) den Hinweis „Updater einmal
erneuern“ mit dem passenden Befehl zum Kopieren. Den Befehl per SSH auf dem Host dieses
Knotens ausführen; braucht docker dort sudo (z. B. Synology), zuerst `sudo -i`. Der
Hinweis verschwindet von selbst, sobald der neue Updater läuft (etwa eine Minute).
JustDNS selbst läuft dabei weiter.

- Der Befehl für **Veraltet** zieht das aktuelle Updater-Image und startet nur den
  Updater neu, mit den Compose-Angaben, die am laufenden Updater-Container hängen. Ein
  fest eingetragener Updater-Tag in `.env` wird dabei auf `latest` gestellt.
- Der Befehl für **Nicht eingerichtet** liest Name, Image und Datenvolume aus dem
  laufenden JustDNS-Container und startet daneben `justdns-updater`.

Im Cluster zeigt **Zustand** auf der Hauptnode jede Node mit ihrem Updater-Status. Unter Unraid wird kein Updater vorgeschlagen, Unraid
verwaltet seine Container selbst. In einem LXC oder direkt am Host gibt es keinen
Updater-Container, dort fehlt der Kasten.

### Updater meldet sich nicht

Der Updater schreibt alle paar Sekunden ein Lebenszeichen nach
`/data/update/updater.json`. Ist das letzte älter als 2 Minuten, zeigt **Zustand**
„Kein Lebenszeichen“ mit dem Zeitpunkt des letzten Signals. Der Updater war also
eingerichtet, läuft aber nicht mehr oder kommt nicht an `/data`.

Die Seite zeigt dafür bewusst keinen Startbefehl, denn Name und Einrichtung des
Containers können abweichen. Auf dem Host des Knotens prüfen:

```sh
docker ps -a --filter name=updater
```

- Steht der Container auf `Exited`, ihn mit seinem Namen aus der Liste starten
  (`docker start <name>`) und mit `docker logs --tail 50 <name>` nachsehen, warum er
  gestoppt ist.
- Fehlt er ganz, ihn wie unter
  [Jede andere Installation: Updater dazustellen](#jede-andere-installation-updater-dazustellen)
  neu anlegen.
- Läuft er, aber das Lebenszeichen bleibt alt, hängt er nicht am selben Datenvolume wie
  JustDNS. Dann den Updater mit demselben Volume für `/data` neu anlegen.

## Installation ohne Docker (systemd)

Im LXC ohne Docker gilt alles oben Beschriebene sinngemäß, nur die Technik dahinter
ist eine andere. Die Einrichtung steht unter
[LXC ohne Docker](lxc.de.md), hier sind die Unterschiede beim Update:

- Die neue Version kommt aus den Dateien am Release, nicht aus der Registry. Ein Tag
  ohne passendes Archiv wird deshalb gar nicht erst angeboten.
- Vor dem Entpacken wird das Archiv gegen die neben ihm veröffentlichte
  Prüfsummenliste geprüft. Stimmt sie nicht, bricht der Updater ab und lässt alles
  unangetastet.
- Statt eines neuen Containers tauscht der Updater das Programm und startet den
  Dienst über systemd neu. Die vorige Fassung bleibt als `justdns.prev` liegen.
- Kommt der Dienst nicht sauber hoch, geht der Updater auf diese Fassung zurück und
  meldet in der Oberfläche `rolled_back`. Erkannt wird das nicht nur an "läuft",
  sondern daran, dass der Dienst über mehrere Sekunden nicht neu startet.
- Der Weg vom letzten Vorab-Release auf das Stable darunter gilt nicht als
  Rückschritt und ist erlaubt. Echte Rückschritte lehnt der Updater ab.

Von Hand zurückrollen geht so:

```sh
systemctl stop justdns
mv /usr/local/bin/justdns.prev /usr/local/bin/justdns
mv /usr/share/justdns/version.prev /usr/share/justdns/version
systemctl start justdns
```

Was der Updater tut, steht in `/var/lib/justdns/update/updater.log` und damit auch
im Diagnose-Paket. Die vollständige Ausgabe der Installation liegt daneben in
`/var/lib/justdns-update/install.log`; scheitert ein Update, übernimmt der Updater
deren letzte Zeilen in sein eigenes Protokoll.

Eine Installation, die mit `JUSTDNS_WITH_UPDATER=no` eingerichtet wurde, hat keinen
Updater. Die Oberfläche meldet dann nur noch neue Versionen; aktualisiert wird wie
bei der Erstinstallation, also Archiv laden, Prüfsumme prüfen, `./install.sh`.

## Für die technisch Neugierigen

**Der Prozess fasst Docker nie an.** Dem nach außen erreichbaren DNS-/API-Prozess
den Docker-Socket zu geben wäre ein unnötiges Risiko — und ein Container kann sich
ohnehin nicht selbst neu erstellen oder sein eigenes Image löschen. Deshalb *liest*
der Web-Prozess nur GitHub und *schreibt* eine kleine Anforderungsdatei auf das
gemeinsame Datenvolume (`/data/update/request.json`). Das isolierte Updater-Sidecar
beobachtet diese Datei, führt Prüfung, Pull und Containertausch aus, räumt danach alte
Images auf und schreibt den Fortschritt nach `/data/update/status.json` (Phasen
`checking`, `pulling`, `recreating`, `done`, `failed` und `rolled_back`). Eine Heartbeat-Datei
(`/data/update/updater.json`) sagt der Oberfläche, dass das Sidecar lebt und welche
Funktionen es kann, so kann sie Ein-Klick statt des geführten Befehls anbieten.

**Der Container wird geklont, nicht aus einer Datei neu gebaut.** Das Sidecar liest den
laufenden JustDNS-Container über die Docker API und legt den neuen mit denselben
Einstellungen an: Umgebung, Volumes und Bind-Mounts (mit ihren echten Host-Pfaden),
Ports, Neustart-Regel, Netze und Labels (auch die von Compose, Portainer und Unraid).
Nur das Image wechselt. Werte, die vom alten Image selbst kamen (seine Standard-Umgebung,
Befehl, Healthcheck und Labels), bleiben weg, damit das neue Image seine eigenen
mitbringt. Die Versions-Variablen (`APP_VERSION`, `JUSTDNS_UPDATER_VERSION`) werden nie
übernommen, auch wenn eine NAS-Oberfläche sie fest im Container gespeichert hat; JustDNS
liest seine Version ohnehin aus einer Datei im Image. Anonyme Volumes (ein `docker run` ohne `-v`) werden über ihren Namen
übernommen, es bleiben also keine Daten zurück. Weil nichts an einer Compose-Datei hängt,
laufen ein anderer Projektname, relative Pfade in deiner Compose-Datei und eine
Installation ganz ohne Compose-Datei gleich durch. Bei Compose trägt das Sidecar das neue
`JUSTDNS_TAG` trotzdem in `.env` ein, damit ein späteres `docker compose up` auf der neuen
Version bleibt. Auf eine ältere Version geht das Sidecar von sich aus nie zurück
(`JUSTDNS_UPDATE_ALLOW_DOWNGRADE=1` am Updater erlaubt es).

**Fehlende Ports kommen dazu.** Der Modul-Webserver braucht 80 und 443, das Dashboard
über HTTPS braucht 9443. Wer vor deren Einführung installiert hat, hat sie in seiner
Compose-Datei nicht, und ein Image-Update ändert diese Datei nie. Das Sidecar ergänzt die
fehlenden Ports deshalb beim Anlegen des neuen Containers und schreibt sie zusätzlich in
eine `docker-compose.override.yml` mit eigener Markerzeile, damit ein späteres
`docker compose up` sie behält. Deine eigene `docker-compose.yml` wird dabei nie
geschrieben, nur gelesen. Die Override-Datei schreibt das Sidecar neu, behält dabei aber
jeden Eintrag, der schon drinsteht: ein Port, den du dort selbst eingetragen hast, bleibt
stehen. Enthält sie darüber hinaus etwas anderes, etwa `environment` oder einen zweiten
Dienst, lässt das Sidecar sie komplett in Ruhe; dasselbe gilt für ein Override, das nicht
von uns stammt. Heißt deine Datei `compose.yaml`, `compose.yml` oder
`docker-compose.yaml`, wird auch sie gefunden.

**Das Schlüssel-Volume kommt dazu.** Dasselbe gilt für `/keys`, das Volume mit dem
Schlüssel für die verschlüsselten Dateien. Fehlt es in der Compose-Datei, hängt Docker
dort ein anonymes Volume ein, und ein `docker compose down && up -d` tauscht es gegen ein
leeres: der Knoten startet dann nicht mehr. Das Sidecar schreibt den Mount deshalb in
dieselbe Override-Datei. Bei einem anonymen Volume kopiert es den Inhalt vorher in das
benannte Volume `justdns-keys`, ohne etwas zu überschreiben und mit Vergleich gegen das
Original; ein Bind oder ein benanntes Volume wird nur festgeschrieben. Das alte Volume
bleibt unberührt liegen. Einzelheiten und der Weg von Hand stehen in
[Verschlüsselung im Ruhezustand](secrets-at-rest.de.md).

**Ein belegter Port kostet nur sich selbst.** Startet der neue Container nicht, weil einer
der Ports auf dem Host schon vergeben ist, versucht es das Sidecar ohne genau diesen Port
noch einmal; die übrigen bleiben veröffentlicht. Ein fremder Dienst auf 80 oder 443 kostet
also nicht länger den Dashboard-Port 9443. Der abgelehnte Port steht danach in
`/data/update/ports-declined` und wird nicht mehr angeboten; wer ihn freigeräumt hat,
löscht ihn dort heraus und legt den Dienst neu an.

**Nachtrag ohne neue Version.** Fehlt ein Port und ist er auf dem Host frei, legt das
Sidecar den Container im Leerlauf gleich damit neu an, ohne auf das nächste Update zu
warten. Es ist derselbe Weg wie beim Update: gleiches Image, gleiche Version, nur die
Ports kommen dazu. Der neue Container muss starten und gesund werden, sonst kommt der
alte zurück. Für die Dauer des Tauschs antwortet die Node ein paar Sekunden nicht.
Parallel dazu steht der Port in der Override-Datei, damit ihn auch ein späteres
`docker compose up -d` behält.

Jeder Port wird dabei nur einmal versucht. Scheitert es, bleibt es beim Eintrag in der
Override-Datei, und der nächste Anlauf kommt erst mit dem nächsten Update. Wer das gar
nicht will, setzt am Sidecar `JUSTDNS_UPDATER_PORTFIX_AUTO=0`; dann wird nur die
Override-Datei geschrieben und der laufende Container nicht angefasst.

Bei `network_mode: host` sowie bei macvlan und ipvlan bleibt alles unverändert: dort hat
der Container seine eigene Adresse, Ports gibt es nicht zu veröffentlichen. Wer die Module
nicht nutzt, löscht die Override-Datei und legt den Dienst neu an.

**Die Adresse bleibt bei macvlan und ipvlan gleich.** Docker gibt einem neu erstellten
Container in diesen Netzen eine neue Adresse, wenn er keine feste `ipv4_address` hat, und
seit Docker 28 auch eine neue zufällige MAC-Adresse. Nachbarn (und die Hauptnode eines
Clusters) sprechen dann einen veralteten Eintrag an. Das Sidecar schreibt deshalb die
aktuelle IP-Adresse (IPv4 und IPv6) fest in die Netzeinstellungen des neuen Containers
und behält seine MAC-Adresse. Ab dem ersten Update steht diese Adresse fest in den
Einstellungen des Containers. Ein Netz ohne eingestelltes Subnetz kann keine feste
Adresse annehmen; davor warnt die Prüfung vor dem Update.

**Die neue Version muss beweisen, dass sie gesund ist.** Der alte Container wird
gestoppt und umbenannt (`<name>-update-old`), nicht gelöscht, und der neue startet unter
dem ursprünglichen Namen. Das Sidecar fragt ihn dann bis zu 180 Sekunden lang ab
(`JUSTDNS_UPDATE_HEALTH_TIMEOUT`). Der Docker-Healthcheck des Images prüft
`/api/health`, das mit 503 antwortet, solange eine kritische Hintergrundaufgabe hängt,
eine Version, die startet, aber nicht funktioniert, gilt also als ungesund. Ein
Container, der ungesund wird, sich beendet oder nicht rechtzeitig gesund wird, wird
entfernt, der alte kommt unter seinem Namen und mit derselben Adresse zurück, und das
Sidecar meldet `rolled_back`. Erst wenn der neue Container gesund ist, wird der alte
gelöscht. Ein Container ohne Healthcheck gilt als gesund, sobald er 15 Sekunden läuft.
Auch der Image-Pull selbst ist begrenzt (`JUSTDNS_UPDATE_PULL_TIMEOUT`, standardmäßig
600 Sekunden).

**DNS muss antworten, nicht nur die Webseite.** JustDNS fragt alle 10 Sekunden den
eigenen DNS-Listener per UDP und TCP, mit einem Testnamen, den nur es selbst beantwortet
(kein Upstream-Server, keine Liste beteiligt). Antwortet der Listener nicht mehr (drei Fehlversuche
in Folge, direkt nach dem Start schon zwei), meldet `/api/health` die Komponente `dns` als
fehlerhaft und der Container wird ungesund. Ein Update, dessen DNS nicht funktioniert, wird
also zurückgerollt wie jede andere ungesunde Version. Eine gewollte Pause (Ausfallprobe)
zählt nicht als Fehlversuch.

**Auch die Upstream-Server werden verglichen.** `/api/health` sagt zusätzlich, ob die
Upstream-Server antworten (`"upstream":"ok"`, `"fail"` oder `"unknown"`). Das ist nur ein
Hinweis und macht den Container nie ungesund. Hat die vorherige Version ihre Upstream-Server
erreicht, beobachtet das Sidecar die neue nach dem Gesundwerden noch bis zu 90 Sekunden
(`JUSTDNS_UPDATE_UPSTREAM_TIMEOUT`). Nur wenn die neue dreimal `fail` und nie `ok` meldet,
wird sie zurückgerollt, mit dem Grund "DNS upstreams answer on the previous version but not
on the new one". Keine Antwort in der Zeit behält das Update. Ein Container, der in dieser
Zeit stoppt oder ungesund wird, wird ebenfalls zurückgerollt. Fällt während eines Updates
das Internet selbst aus, kommt die vorherige Version zurück, obwohl sie nicht schuld ist;
der nächste Versuch klappt, sobald die Leitung wieder steht. Der Vergleich läuft nur, wenn
beide Versionen das Feld melden, also ab dem Update nach diesem.

**Zuerst läuft eine Prüfung.** Bevor etwas gezogen oder gestoppt wird, prüft das Sidecar,
ob die Docker API antwortet, ob es den JustDNS-Container findet, ob es die Einstellungen
des neuen Containers bauen kann, ob der Container nicht mit `--rm` gestartet wurde und ob
auf dem Datenvolume mindestens 300 MB frei sind. Schlägt etwas fehl, hält das Update mit
dem Grund an (Phase `failed`), und die laufende Version bleibt unberührt. Im Cluster lässt
die Hauptnode diese Prüfung auf jeder Node laufen, bevor die erste aktualisiert wird,
siehe [Hochverfügbarkeit](high-availability.de.md#den-ganzen-cluster-von-einer-node-aus-verwalten).

**Ein unterbrochenes Update wird fertig oder rollt sich selbst zurück.** Das Sidecar
notiert jeden Schritt des Tauschs im eigenen Container (`/var/lib/justdns-updater`). Startet das Sidecar
oder der Host mittendrin neu, macht das Sidecar beim nächsten Start dort weiter: Ein neuer
Container, der läuft und gesund ist, bleibt, sonst kommt der alte zurück.

**Der Updater hält sich selbst aktuell.** Den Updater aktualisierst du nie von Hand:

- *Updater zuerst.* Vor einem Update auf eine neue Version zieht das Sidecar das
  Updater-Image dieser Version und startet es. Der neue Updater entfernt den alten,
  übernimmt seinen Namen und führt das Update mit seiner eigenen, neuesten Logik aus.
- *Nachziehen im Leerlauf.* Etwa alle zehn Minuten vergleicht das Sidecar seine Version
  mit dem laufenden JustDNS-Container. Ist JustDNS neuer (von Hand, mit Portainer oder
  Watchtower aktualisiert), zieht der Updater auf dieselbe Version nach.

Dafür wird nichts in `.env` festgeschrieben: setzt ein späteres `docker compose up` den
Updater auf `:latest` zurück, zieht er von selbst wieder nach. Jedes Updater-Image
kennt seine Version, daher geht er nie auf eine ältere zurück und nie unter den
laufenden JustDNS-Stand. Lässt sich das Updater-Image nicht ziehen (höchstens zwei Minuten)
oder übernimmt der neue nicht binnen 90 Sekunden, bleibt der bisherige Updater und
macht das Update selbst. `JUSTDNS_UPDATER_SELFUPDATE=0` schaltet das alles ab,
`JUSTDNS_UPDATER_SYNC_SECS` stellt die Prüfung im Leerlauf ein (standardmäßig 600
Sekunden).

**Wenn der Updater einmal von Hand erneuert werden muss:** siehe
[Updater von Hand erneuern](#updater-von-hand-erneuern).

**Alte Images werden automatisch aufgeräumt.** Nach einem erfolgreichen Update und bei
jedem Start behält das Sidecar vom JustDNS-Image genau das laufende und seinen direkten
Vorgänger, beim Updater-Image ebenso. Alles andere geht weg, auch Images ohne Tag (etwa
ein altes `:latest` nach erneutem Pull). So sammeln sich auf dem Host keine veralteten
Images an, und ein Zurückrollen in einem Schritt ist trotzdem jederzeit möglich. Ein Image,
das noch ein Container nutzt, bleibt liegen. Der Admin muss nichts entscheiden oder anklicken.

**Nur eine Version überquert die Grenze.** Die Anforderung trägt lediglich eine
Release-Version (als `vX.Y.Z` geprüft, für den Beta-Kanal auch `vX.Y.Z-rcN`). Das Sidecar
bildet den Image-Namen aus seiner eigenen festen Umgebungsvariable `JUSTDNS_IMAGE`,
sodass selbst ein kompromittierter Web-Prozess es nicht dazu bringen kann, ein beliebiges
Image zu ziehen oder zu löschen. Der Updater läuft dabei durch, so kann er melden, dass
das Update fertig ist oder zurückgerollt wurde.

**Quelle und Änderungsprotokoll.** Die neueste Ausgabe ist der höchste Versions-Tag aus
der Docker-Registry (ghcr.io), der zum Kanal dieses Knotens gehört (Stable ignoriert
`-rcN`-Vorabversionen, Beta schließt sie ein; Nicht-Versions-Tags werden immer
ignoriert). Das Änderungsprotokoll wird aus der `CHANGELOG.md` des passenden Tags
gelesen (ein GitHub-API-Aufruf, nur bei einem neuen Release). Beides ist öffentlich,
daher funktioniert es ohne Token out of the box. Für einen Fork lässt sich das
Repository per `JUSTDNS_UPDATE_REPO` übersteuern.

**Erst wenn der Build fertig ist.** Ein neuer Tag wird erst angeboten, wenn sein
Image-Build auf GitHub (Workflow `image.yml`: Image, Updater, Upgrade-Test, Docker Hub)
komplett und erfolgreich durchgelaufen ist. Läuft der Build noch oder ist er
fehlgeschlagen, bleibt die vorige Version das Angebot. Ist die GitHub-API nicht
erreichbar, zählt allein, ob der Tag in der Registry liegt. Solange das GitHub-Limit
erreicht ist, werden nur Tags angeboten, deren Build schon als erfolgreich bekannt ist.

**Alles ist admin-only und auditiert.** Die `/api/update*`-Endpunkte erfordern die
Admin-Rolle; das Starten eines Updates wird im [Audit-Log](users-roles-mfa.de.md#das-audit-log-administratoren)
festgehalten. Das Aufräumen alter Images ist die eigene Hauswirtschaft des Sidecars
und braucht keinen Endpunkt.
