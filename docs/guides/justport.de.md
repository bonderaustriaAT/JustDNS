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

Schalte das Modul unter **Module → Übersicht** auf der Karte **JustPort** ein. Danach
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
  `https://kino.justdns` ausdrücklich eintippt, bekommt einen Verbindungsfehler. Für HTTPS
  ohne Warnung siehe den nächsten Abschnitt.

## HTTPS mit eigener Domain

Standard ist immer die Kurzadresse `.justdns` ohne Zertifikat. Für `.justdns` stellt keine
öffentliche CA ein Zertifikat aus. Wer eine Webseite per HTTPS ohne Zertifikatswarnung
erreichen will, hängt an den Eintrag eine eigene Domain samt Zertifikat:

1. Im Bereich **HTTPS** ein **Zertifikat** wählen: ein vorhandenes aus
   [Zertifikate](certificates.de.md), ein [JustACME](justacme.de.md)-Zertifikat oder
   **Neues Zertifikat anfordern (JustACME)**. Anfordern geht, sobald JustACME an ist und ein
   DNS-Anbieter mit API-Token hinterlegt ist (nur Admins). Ein JustACME-Zertifikat, das die
   Domain schon abdeckt, wird wiederverwendet statt doppelt bestellt.
2. Danach erscheint **Deine Domain**. Trage genau den Namen ein, den das Zertifikat abdeckt,
   etwa `kino.example.com`. Bei einem Wildcard-Zertifikat `*.example.com` schlägt JustPort
   `<name>.example.com` vor.
3. Speichern.

Was dann passiert:

- JustDNS beantwortet die Domain selbst mit der IP dieser Node, wie die Kurzadresse. Die
  Anfrage geht nie zu einem Upstream, ein eigener [DNS-Rewrite](rewrites.de.md) ist nicht
  nötig, JustDNS legt den Namen intern an.
- Der Browser verbindet sich auf Port 443, denselben Port wie die Block-Seite. JustDNS wählt
  das Zertifikat anhand des Namens im TLS-Aufbau (SNI), die Block-Seite behält ihr eigenes
  Zertifikat.
- JustDNS arbeitet für die Domain als Reverse-Proxy: Es holt die Seite vom Ziel und gibt sie
  weiter, statt den Browser umzuleiten. Die Adresszeile bleibt `https://kino.example.com`, IP
  und Port des Ziels sieht der Browser nicht. WebSockets laufen mit durch.
- Das Ziel darf selbst HTTP oder HTTPS sprechen. Ein Zertifikat des Ziels wird nicht geprüft,
  selbst signierte Zertifikate im Heimnetz gehen also. Das Ziel bekommt `Host` mit deiner
  Domain sowie `X-Forwarded-For`, `X-Forwarded-Proto: https` und `X-Forwarded-Host`.
  Weiterleitungen des Ziels auf seine eigene Adresse schreibt JustDNS auf deine Domain um.
- Enthält das Ziel einen Pfad (etwa `/web/index.html`), führt ein Seitenaufruf von `/` dorthin,
  alle anderen Anfragen gehen unverändert ans Ziel.
- `http://kino.example.com` und die Kurzadresse `kino.justdns` leiten auf
  `https://kino.example.com` um, solange das Zertifikat ausgeliefert wird. Fehlt es oder ist es
  noch nicht ausgestellt, gilt wieder die `302`-Weiterleitung zum Ziel. Einträge ohne eigene
  Domain bleiben bei der `302`-Weiterleitung.
- Wichtig für den Zugriff: Über den Proxy erreicht jedes Gerät das Ziel, das Port 443 dieser Node
  erreicht, auch aus einem Gast-VLAN oder, bei Portweiterleitung, aus dem Internet. Das Ziel
  selbst muss dafür nicht erreichbar sein. Schütze das Ziel also mit eigener Anmeldung oder
  begrenze den Zugriff auf Port 443.
- Die Weiterleitung auf HTTPS nennt keinen Port. Der HTTPS-Port der Block-Seite muss daher 443
  sein, auch bei Docker-Portzuordnungen.
- Steht vor JustDNS ein anderer Reverse-Proxy, der TLS beendet, muss er `X-Forwarded-Proto:
  https` mitschicken, sonst leitet die Domain immer wieder auf HTTPS um.
- Ein erneuertes Zertifikat wird ohne Neustart ausgeliefert.
- In der Liste zeigt ein Schloss den Zustand: gültig, läuft binnen 30 Tagen ab, abgelaufen,
  wird angefordert, fehlgeschlagen, fehlt oder deckt die Domain nicht ab.
- Ein Zertifikat oder JustACME-Eintrag, an dem ein JustPort-Eintrag hängt, lässt sich nicht
  löschen. Unter **Zertifikate** steht dann **JustPort** bei „verwendet von“.
- Zertifikat auf **Kein Zertifikat** stellen entfernt auch die Domain.

Nur für die Art **Webseite**. Die Domain darf nicht schon als eigener Rewrite, als
JustHome-Portal oder bei einem anderen JustPort-Eintrag vergeben sein. Eine Domain unter
`.justdns` wird abgelehnt, ebenso ein Zertifikat, das die Domain nicht abdeckt (eine noch
laufende JustACME-Anforderung ausgenommen). Kommt im Cluster dieselbe Domain gleichzeitig an
zwei Einträgen an, behält sie der erste, der andere verliert HTTPS mit einem Eintrag im
Journal.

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
`JUSTDNS_JUSTPORT_PATH`) und sind Teil des [Backups](backup.de.md). Eigene Domain und
Zertifikat stehen als optionale Felder `publicName` und `certId` bzw. `acmeOrderId` im
Eintrag, ältere Dateien laden unverändert. Im Cluster wandern sie in einer eigenen Sammlung,
ältere Nodes reichen sie unverändert weiter. Das Zertifikat selbst gleicht der Cluster wie
alle Zertifikate ab, JustACME bestellt nur auf der Hauptnode.
