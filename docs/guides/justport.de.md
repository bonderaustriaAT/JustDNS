# JustPort

*Eine englische Fassung dieser Anleitung liegt in [justport.md](justport.md).*

JustPort gibt Diensten im Heimnetz einen kurzen Namen. Statt `192.168.20.40:8096` tippst du
`kino.justdns`, statt `192.168.20.30:25566` reicht in Minecraft `mc.justdns`.

DNS selbst kennt keine Ports. JustPort löst das je nach Art des Dienstes auf zwei Wegen:

| Art | Was JustDNS antwortet | Was du tippst |
|---|---|---|
| **Webseite** | Der Name zeigt auf diese Node, die den Browser mit `302` zum Ziel schickt | `kino.justdns/` im Browser |
| **Minecraft** | Der Name zeigt auf die Ziel-IP, ein SRV-Record `_minecraft._tcp` liefert den Port | `mc.justdns` als Serveradresse, ohne Port |
| **Sonstiges** | Der Name zeigt auf die Ziel-IP | `pi.justdns:22`, der Port bleibt nötig |

## Einschalten

Schalte das Modul unter **Einstellungen → Module** auf der Karte **JustPort** ein. Danach
erscheint die Seite **JustPort** unter **Geräte**. Kurzadressen anlegen und ändern dürfen nur
Admins, alle anderen sehen sie nur.

## Kurzadresse anlegen

Auf der Seite **JustPort** öffnet **+ Neue Kurzadresse** das Formular rechts.

- **Name**: ein Wort aus Buchstaben, Ziffern und Bindestrich, zum Beispiel `kino`. Die
  Endung `.justdns` hängt JustDNS selbst an, wie bei [JustHome](justhome.de.md).
- **Ziel**:
  - Webseite: `Adresse:Port` oder eine ganze URL, etwa `192.168.20.40:8096` oder
    `https://192.168.20.5:5001/app/`. Ohne Angabe gilt `http://`. Ein Pfad in der URL bleibt
    erhalten, `?` und `#` sind im Ziel nicht erlaubt, ebenso ein `.justdns`-Name als Ziel.
  - Minecraft: `IP` oder `IP:Port`. Ohne Port gilt `25565`.
  - Sonstiges: `IP` oder `IP:Port`. Der Port dient nur der Anzeige und Prüfung.
- **Art**: Webseite, Minecraft oder Sonstiges. Darunter steht, wie du die Adresse benutzt.

Rechts zeigt **So kommt man hin** den Weg in drei Schritten, **Prüfung** zeigt:

- **Name aktiv**: ob JustDNS den Namen beantwortet und wohin er zeigt.
- **Ziel erreichbar**: ob diese Node das Ziel per TCP erreicht, mit Antwortzeit.
- **Cluster**: auf wie vielen Nodes die Kurzadressen gleich sind.

**Testen** öffnet eine Webseiten-Adresse in einem neuen Tab. Der Schalter **Aktiv** nimmt
einen Eintrag vorübergehend heraus, ohne ihn zu löschen.

## Webseiten: wie die Weiterleitung funktioniert

1. Der Browser fragt nach `kino.justdns`, JustDNS antwortet mit der eigenen IP.
2. Der Browser verbindet sich auf Port 80. Das ist derselbe Dienst wie bei der
   [Block-Seite](block-page.de.md) und JustHome, es startet kein zusätzlicher Webserver. Er
   läuft auch, wenn die Block-Seite aus ist, sobald es mindestens einen Webseiten-Namen gibt.
3. JustDNS antwortet mit `302` auf das Ziel, Pfad und Query bleiben erhalten:
   `kino.justdns/web/index.html?x=1` führt zu `http://192.168.20.40:8096/web/index.html?x=1`.

Gut zu wissen:

- Nach der Weiterleitung steht das Ziel mit IP und Port in der Adresszeile. JustPort ist ein
  Wegweiser, kein Reverse Proxy, der Datenverkehr läuft nie über JustDNS.
- JustDNS antwortet mit `302`, nicht mit `301`. Browser merken sich so kein altes Ziel, eine
  Änderung wirkt sofort.
- Chrome und Edge kennen die Endung `.justdns` nicht und suchen beim ersten Mal nach dem
  Wort. Tippe die Adresse einmal mit `/` am Ende (`kino.justdns/`) oder mit `http://` davor,
  danach schlägt der Browser sie selbst vor.
- Versucht ein Browser zuerst HTTPS, bricht JustDNS die Verbindung für JustPort-Namen vor dem
  Zertifikat ab. Der Browser fällt dann auf HTTP zurück. Ist im Browser „Immer sichere
  Verbindungen“ aktiv, erscheint vorher ein Hinweis, den du einmal bestätigst. Wer
  `https://kino.justdns` ausdrücklich eintippt, bekommt einen Verbindungsfehler.

## Minecraft

Minecraft Java fragt vor dem Verbinden nach `_minecraft._tcp.<name>`. JustDNS antwortet mit
einem SRV-Record, der den Port nennt, und legt die Ziel-IP gleich dazu. In Minecraft reicht
deshalb `mc.justdns` als Serveradresse. Minecraft Bedrock wertet SRV nicht aus, dort bleibt der
Port nötig: nimm dafür die Art **Sonstiges**.

## Namen, die schon vergeben sind

- Jeder Name lässt sich nur einmal vergeben, auch nicht zusätzlich als JustHome-Portal.
- Gibt es für die Adresse schon einen eigenen [DNS-Rewrite](rewrites.de.md), lehnt JustPort
  den Namen ab. Entsteht der Rewrite später, gewinnt er, und **Prüfung** zeigt eine Warnung.

## Cluster und Backup

Die Kurzadressen gelten auf allen Nodes eines [Clusters](high-availability.de.md), jeder
Eintrag wird einzeln abgeglichen. Webseiten-Namen zeigt jede Node auf ihre eigene IP. Die
Einträge liegen in `justport.json` im Datenverzeichnis (änderbar mit
`JUSTDNS_JUSTPORT_PATH`) und sind Teil des [Backups](backup.de.md).
