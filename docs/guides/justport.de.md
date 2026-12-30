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
- **Art**: Webseite, Minecraft oder Sonstiges.

Das Formular fragt danach in bis zu drei Schritten:

1. **Wohin soll es gehen?** Das Ziel. Daneben steht, ob diese Node das Ziel per TCP erreicht,
   mit Antwortzeit.
2. **Wie willst du es öffnen?** Nur bei Webseiten: **Nur im Heimnetz** (Weiterleitung auf das
   Ziel, optional mit **HTTPS mit lokalem Zertifikat**) oder **Eigene Domain mit HTTPS**
   (Reverse-Proxy, siehe unten).
3. **Proxy-Einstellungen**: mit eigener Domain oder mit HTTPS mit lokalem Zertifikat, siehe
   [Proxy-Einstellungen](#proxy-einstellungen).

Darunter zeigt die Prüfung:

- **Name aktiv**: ob JustDNS den Namen beantwortet und wohin er zeigt.
- **Cluster**: auf wie vielen Nodes die Kurzadressen gleich sind.
- **Lokales Zertifikat**: nur mit HTTPS mit lokalem Zertifikat, bis wann das Zertifikat gilt.

**Testen** öffnet eine Webseiten-Adresse in einem neuen Tab. Der Schalter **Aktiv** nimmt
einen Eintrag vorübergehend heraus, ohne ihn zu löschen.

## Webseiten: wie die Weiterleitung funktioniert

1. Der Browser fragt nach `kino.justdns`, JustDNS antwortet mit der eigenen IP.
2. Der Browser verbindet sich auf Port 80. Das ist derselbe Dienst wie beim
   Modul-Webserver und JustHome, es startet kein zusätzlicher Webserver. Er läuft,
   sobald es mindestens einen Webseiten-Namen gibt.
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
  ohne Warnung siehe [HTTPS im Heimnetz mit der JustDNS-CA](#https-im-heimnetz-mit-der-justdns-ca)
  und [HTTPS mit eigener Domain](#https-mit-eigener-domain).

## HTTPS mit eigener Domain

Standard ist immer die Kurzadresse `.justdns` ohne Zertifikat. Für `.justdns` stellt keine
öffentliche CA ein Zertifikat aus. Wer eine Webseite per HTTPS ohne Zertifikatswarnung
erreichen will, nimmt entweder die [JustDNS-CA](#https-im-heimnetz-mit-der-justdns-ca) oder
hängt an den Eintrag eine eigene Domain samt Zertifikat:

1. Bei **Wie willst du es öffnen?** **Eigene Domain mit HTTPS** wählen, dann ein
   **Zertifikat**: ein vorhandenes aus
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
  Anfrage geht nie zu einem Upstream-Server, ein eigener [DNS-Rewrite](rewrites.de.md) ist nicht
  nötig, JustDNS legt den Namen intern an.
- Der Browser verbindet sich auf Port 443, denselben Port wie JustHome. JustDNS wählt
  das Zertifikat anhand des Namens im TLS-Aufbau (SNI), die übrigen Namen behalten ihr eigenes
  Zertifikat.
- JustDNS arbeitet für die Domain als Reverse-Proxy: Es holt die Seite vom Ziel und gibt sie
  weiter, statt den Browser umzuleiten. Die Adresszeile bleibt `https://kino.example.com`, IP
  und Port des Ziels sieht der Browser nicht. WebSockets laufen mit durch.
- Das Ziel darf selbst HTTP oder HTTPS sprechen. Ein Zertifikat des Ziels wird standardmäßig
  nicht geprüft, selbst signierte Zertifikate im Heimnetz gehen also. Das Ziel bekommt `Host`
  mit deiner Domain sowie `X-Forwarded-For`, `X-Real-IP`, `X-Forwarded-Proto: https` und
  `X-Forwarded-Host`.
  Weiterleitungen des Ziels auf seine eigene Adresse schreibt JustDNS auf deine Domain um.
- Enthält das Ziel einen Pfad (etwa `/web/index.html`), führt ein Seitenaufruf von `/` dorthin,
  alle anderen Anfragen gehen unverändert ans Ziel.
- `http://kino.example.com` und die Kurzadresse `kino.justdns` leiten auf
  `https://kino.example.com` um, solange das Zertifikat ausgeliefert wird. Fehlt es oder ist es
  noch nicht ausgestellt, gilt wieder die `302`-Weiterleitung zum Ziel. Einträge ohne eigene
  Domain bleiben bei der `302`-Weiterleitung.
- Wichtig für den Zugriff: Ohne Zugriffsliste erreicht über den Proxy jedes Gerät das Ziel, das
  Port 443 dieser Node erreicht, auch aus einem Gast-VLAN oder, bei Portweiterleitung, aus dem
  Internet. Das Ziel selbst muss dafür nicht erreichbar sein. Begrenze den Zugriff unter
  **Wer darf rein** oder schalte eine **Anmeldung** davor.
- Die Weiterleitung auf HTTPS nennt keinen Port. Der HTTPS-Port des Modul-Webservers muss daher 443
  sein, auch bei Docker-Portzuordnungen.
- Steht vor JustDNS ein anderer Reverse-Proxy, der TLS beendet, muss er `X-Forwarded-Proto:
  https` mitschicken, sonst leitet die Domain immer wieder auf HTTPS um.
- Ein erneuertes Zertifikat wird ohne Neustart ausgeliefert.
- In der Liste zeigt ein Schloss den Zustand: gültig, läuft binnen 30 Tagen ab, abgelaufen,
  wird angefordert, fehlgeschlagen, fehlt oder deckt die Domain nicht ab.
- Ein Zertifikat oder JustACME-Eintrag, an dem ein JustPort-Eintrag hängt, lässt sich nicht
  löschen. Unter **Zertifikate** steht dann **JustPort** bei „verwendet von“.
- **Nur im Heimnetz** wählen oder das Zertifikat auf **Kein Zertifikat** stellen entfernt auch
  die Domain. Die Proxy-Einstellungen bleiben gespeichert.

Nur für die Art **Webseite**. Die Domain darf nicht schon als eigener Rewrite, als
JustHome-Portal oder bei einem anderen JustPort-Eintrag vergeben sein. Eine Domain unter
`.justdns` wird abgelehnt, ebenso ein Zertifikat, das die Domain nicht abdeckt (eine noch
laufende JustACME-Anforderung ausgenommen). Kommt im Cluster dieselbe Domain gleichzeitig an
zwei Einträgen an, behält sie der erste, der andere verliert HTTPS mit einem Eintrag im
Journal.

## HTTPS im Heimnetz mit der JustDNS-CA

Ohne eigene Domain geht HTTPS direkt auf der Kurzadresse: `https://kino.justdns`. Das
Zertifikat stellt JustDNS selbst aus, mit einer eigenen CA, die du einmal auf deinen Geräten
installierst. Danach öffnen Browser alle Kurzadressen ohne Warnung, auch nach jeder
Erneuerung.

1. Bei **Wie willst du es öffnen?** **Nur im Heimnetz** wählen und **HTTPS mit lokalem
   Zertifikat** einschalten.
2. Speichern. Gibt es noch keine CA, legt die Hauptnode sie an: sofort, wenn du dort speicherst,
   sonst spätestens nach einer Stunde. Ohne festgelegte Hauptnode übernimmt das im Cluster die
   Node, die auch das Cluster-Backup schreibt, und erst nach dem ersten Abgleich.
3. Unter **Einstellungen > Zertifikate** die CA laden, wahlweise als **CA als .crt** oder
   **CA als .pem**, und auf jedem Gerät installieren. **So installierst du die CA** zeigt die
   Schritte für Windows, macOS, iPhone und iPad, Android und Firefox. Es gibt genau eine
   JustDNS-CA je Instanz, und sie steht nur an dieser einen Stelle; die Seite **JustPort**
   verweist dorthin.

Was dann passiert:

- JustDNS arbeitet für die Kurzadresse als Reverse-Proxy, genau wie mit eigener Domain: alle
  [Proxy-Einstellungen](#proxy-einstellungen) gelten, also Header, Host, Zugriffsliste,
  Anmeldung, Zeitlimits, Upload-Grenze und WebSocket. Das Ziel bekommt `X-Forwarded-For`,
  `X-Real-IP`, `X-Forwarded-Proto: https` und `X-Forwarded-Host`.
- `http://kino.justdns` leitet auf `https://kino.justdns` um, solange das Zertifikat
  ausgeliefert wird. Ohne CA gilt wieder die `302`-Weiterleitung zum Ziel.
- Dienste, die HTTPS voraussetzen, laufen so im Heimnetz, etwa Vaultwarden: der Web-Tresor
  braucht eine sichere Verbindung. Setze dort `DOMAIN` auf `https://kino.justdns`. Hast du eine
  Upload-Grenze gesetzt, wähle sie groß genug für Anhänge. Die Benachrichtigungen laufen per
  WebSocket über denselben Port, lass WebSocket an.
- Mit Zugriffsliste oder Anmeldung leitet die Kurzadresse nie direkt zum Ziel: solange kein
  Zertifikat ausgeliefert wird, antwortet sie mit `503`. Der Schutz wirkt nur, wenn das Ziel
  selbst nicht direkt erreichbar ist, binde es also an die Adresse der JustDNS-Node oder sperre
  andere Geräte per Firewall aus.

Die CA:

- Eine CA je Cluster. Ein Schlüssel P-256, 10 Jahre gültig. Sie ist nicht auf bestimmte Namen
  beschränkt: Sie kann jeden Namen und IP-Adressen signieren, deshalb werden auch die erzeugten
  Zertifikate des [Zertifikatsspeichers](certificates.de.md) daraus ausgestellt, und eine
  installierte CA deckt alles ab. Ihr Schlüssel bleibt auf den Nodes des Clusters (per HA
  synchronisiert) und ist nicht Teil der JustDNS-Backups.
- Installiere sie deshalb nur auf deinen eigenen Geräten und schütze das Volume `/data` und
  Kopien davon: Wer den Schlüssel bekommt, könnte Zertifikate für beliebige Seiten erzeugen,
  denen deine Geräte vertrauen.
- Aktualisierst du von einer Version mit einer auf `.justdns` beschränkten CA, ersetzt die
  Hauptnode sie einmalig durch eine neue JustDNS-CA (Eintrag im Journal) und stellt alle
  erzeugten Zertifikate neu aus. Jedes Gerät muss die neue CA einmal installieren, bis dahin
  zeigen Kurzadressen sowie DoT, DoH und den Modul-Webserver mit erzeugten Zertifikaten eine
  Warnung. Hochgeladene und JustACME-Zertifikate bleiben unberührt.
- Ist die gespeicherte CA nicht lesbar, ersetzt JustDNS sie nicht von selbst, weil die Geräte ihr
  vertrauen. Die Seite zeigt das, **Neue CA erstellen** legt die alten Dateien beiseite.
- Im Namen stehen Datum und Uhrzeit der Erstellung (UTC), etwa `JustDNS Local CA 2026-12-07 14:05`. So lassen sich alte
  und neue CA auf einem Gerät auseinanderhalten.
- Ab einem Jahr vor dem Ablauf warnt die Seite. **Neue CA erstellen** ersetzt sie sofort: die
  `.justdns`-Zertifikate und alle erzeugten Zertifikate werden neu ausgestellt und jedes
  Gerät muss die neue CA erneut installieren.

Die Zertifikate der Kurzadressen:

- Je Kurzadresse ein eigenes, ausgestellt beim Speichern, auf den übrigen Nodes beim ersten Aufruf
  oder spätestens nach einer Stunde.
- Die Laufzeit folgt dem öffentlichen Maximum, das Browser für TLS-Zertifikate zulassen
  (CA/B Forum SC-081): 200 Tage, ab 15.03.2027 100 Tage, ab 15.03.2029 47 Tage.
- Neu ausgestellt wird automatisch, sobald nur noch ein Drittel der Laufzeit übrig ist oder
  das Maximum sinkt. Die Geräte merken davon nichts, sie vertrauen der CA.
- Schaltest du HTTPS mit lokalem Zertifikat ab oder löschst den Eintrag, verschwindet sein
  Zertifikat.

Nur für die Art **Webseite** und nicht zusammen mit einer eigenen Domain.

## Proxy-Einstellungen

Mit eigener Domain oder HTTPS mit lokalem Zertifikat zeigt Schritt 3 fünf eingeklappte
Zeilen, jede mit einer kurzen Zusammenfassung. Alles ist optional, ohne Änderung verhält sich der Proxy wie bisher.

**Wer darf rein**

- **Alle** (Standard) oder **Nur bestimmte**. Bei **Nur bestimmte** trägst du IP-Adressen
  und Bereiche ein (`192.168.20.0/24`, `fd00::/64`) und wählst Gerätegruppen aus
  [Geräte](devices.de.md). **Private Netze eintragen** fügt `10.0.0.0/8`, `172.16.0.0/12`,
  `192.168.0.0/16` und `fc00::/7` hinzu.
- Ein Gerät zählt zu einer Gruppe, wenn es unter Geräte mit seiner IP eingetragen ist.
- Alle anderen bekommen `403`. Das gilt für jede Anfrage an die Domain, auch für die
  Anmeldeseite.
- Maßgeblich ist die Adresse, von der die Verbindung kommt. `X-Forwarded-For` zählt hier nie,
  auch nicht hinter einem eigenen Reverse-Proxy (dann sieht die Liste dessen Adresse).

**Anmeldung**

- **Aus** (Standard), **JustDNS-Login** oder **Basic-Auth**.
- **JustDNS-Login**: Wer nicht angemeldet ist, landet auf
  `https://<deine Domain>/.justport/login` und meldet sich mit seinem JustDNS-Konto an, mit
  Zwei-Faktor-Anmeldung wie im Dashboard. Unter **Erlaubte Konten** stehen alle Konten dieser
  Instanz zum Anklicken. Gewählte Konten dürfen sich anmelden, ist nichts gewählt, darf es jedes Konto. Die Anmeldung gilt 12 Stunden für diese Domain, abmelden über
  `/.justport/logout`. Das Ziel bekommt das Anmelde-Cookie nicht zu sehen und kann es nicht
  überschreiben. Neues Passwort, zurückgesetzte Zwei-Faktor-Anmeldung oder ein gelöschtes Konto beenden
  die Anmeldung sofort.
- Die Anmeldeseite läuft auf derselben Domain wie das Ziel. Ein Ziel mit Sicherheitslücke oder
  hochgeladenen Fremddateien könnte dort mitlesen. Für solche Ziele besser Basic-Auth nehmen
  oder unter **Erlaubte Konten** nur Konten ohne Admin-Rechte eintragen.
- **Basic-Auth**: ein eigener Benutzer mit Passwort nur für diesen Eintrag. Der Browser fragt
  selbst danach. Das Passwort wird nur als Argon2id-Hash gespeichert und nie angezeigt, leer
  lassen behält das gespeicherte. Das Ziel bekommt den `Authorization`-Header nicht.
- Fehlversuche bremst JustDNS wie beim Dashboard-Login, jeder Fehlversuch steht im Audit-Log
  (`port.login`).
- Pfade unter `/.justport/` gehören JustDNS und gehen nie ans Ziel.

**Header ans Ziel**

- **Host-Header**: **Deine Domain** (Standard) oder **Adresse des Ziels**, falls das Gerät nur
  auf seinen eigenen Namen antwortet.
- Eigene Header setzen oder entfernen, bis zu 20. `Host`, `Connection`, `Content-Length`,
  `Transfer-Encoding`, `Upgrade` und ähnliche Header lassen sich nicht ändern.

**Antwort-Header**

- Vorlagen: `Strict-Transport-Security` (`max-age=31536000`), `X-Frame-Options`
  (`SAMEORIGIN`), `Referrer-Policy` (`strict-origin-when-cross-origin`),
  `X-Content-Type-Options` (`nosniff`) und `Content-Security-Policy`
  (`upgrade-insecure-requests; frame-ancestors 'self'`). Sie ersetzen gleichnamige Header des
  Ziels.
- Dazu eigene Header setzen oder entfernen, bis zu 20. Eigene Header überschreiben die
  Vorlagen.

**Verbindung**

- **HTTP/2** (Standard an bei HTTPS-Zielen). JustPort handelt per ALPN aus, ob das Ziel
  HTTP/2 spricht, und faellt sonst auf HTTP/1.1 zurueck. WebSocket-Anfragen laufen immer
  ueber HTTP/1.1.
- **WebSocket** (Standard an). Aus lehnt Upgrade-Anfragen mit `403` ab.
- **Zertifikat des Ziels prüfen** (Standard aus). An prüft das Zertifikat eines HTTPS-Ziels
  gegen die öffentlichen Stammzertifikate. Der Schalter steht auch direkt unter dem Ziel,
  sobald es mit `https://` beginnt.
- **Antwortfrist** (5 bis 3600 s, Standard 120), **Leerlauf** einer offenen Verbindung oder
  eines WebSockets (15 bis 86400 s, Standard 300) und **Max. Upload** in MB (0 = ohne Grenze,
  zu große Uploads bekommen `413`).

## Pfad-basiertes Routing

Ein Proxy-Eintrag kann Anfragen je nach Pfad an verschiedene Ziele leiten. Unter
**Proxy-Einstellungen → Pfad-Routing** legst du Regeln an:

- **Exakter Pfad**: `/health` trifft nur genau `/health`.
- **Prefix**: `/api` trifft `/api`, `/api/users`, `/api/v2/status` usw.

Exakte Treffer haben Vorrang, danach gewinnt der laengste Prefix. Anfragen ohne passende
Regel gehen an das Standard-Ziel des Eintrags.

Jede Regel hat ein eigenes Ziel (`Adresse:Port`) und optional einen eigenen Host-Header.

## Load Balancing

Statt eines einzelnen Ziels traegt ein Eintrag mehrere Backends. Unter
**Proxy-Einstellungen → Load Balancing** waehlst du die Strategie:

| Strategie | Verhalten |
|---|---|
| **Round-Robin** | Jedes Backend kommt der Reihe nach dran |
| **Weighted** | Backends mit hoeherem Gewicht bekommen mehr Anfragen |
| **Least-Connections** | Das Backend mit den wenigsten offenen Verbindungen gewinnt |
| **IP-Hash** | Dieselbe Client-IP landet immer beim selben Backend |

Faellt ein Backend weg, verteilt JustPort auf die uebrigen. Die Gewichtung gilt nur bei
Weighted, bei den anderen Strategien zaehlt sie nicht.

## Rate Limiting

Unter **Proxy-Einstellungen → Rate Limiting** begrenzt du Anfragen je Eintrag:

- **Pro IP**: maximale Anfragen pro Minute von einer Client-IP. Ueberschreitet eine IP das
  Limit, bekommt sie `429 Too Many Requests` bis das Fenster ablaeuft.
- **Global** (optional): maximale Anfragen pro Minute insgesamt fuer diesen Eintrag,
  unabhaengig von der IP.

Standard ist kein Limit. Die Zaehler laufen im Arbeitsspeicher, ein Neustart setzt sie
zurueck.

## Redirects

Unter **Proxy-Einstellungen → Redirects** stehen zwei Mechanismen:

**HTTP auf HTTPS**: Ist der Schalter an, bekommen alle HTTP-Anfragen an die Domain eine
`301`-Weiterleitung auf `https://`. Standard bei eigener Domain oder lokalem Zertifikat.

**Domain-Redirects**: Trage alte Domains ein, die auf die Zieldomain dieses Eintrags
weiterleiten sollen. Jede alte Domain bekommt automatisch einen DNS-Eintrag auf diese Node
und antwortet mit `301` auf die neue Domain (Pfad und Query bleiben erhalten). Nützlich
beim Umzug von einer alten Adresse auf eine neue.

## Response-Cache

Unter **Proxy-Einstellungen → Cache** speichert JustPort Antworten im Arbeitsspeicher.

- **Cache aktiv**: Schalter je Eintrag. Nur GET-Anfragen mit `2xx`-Antwort werden gecacht.
- Respektiert `Cache-Control` des Ziels (`max-age`, `s-maxage`). Antworten mit
  `no-store`, `no-cache` oder `private` werden nie gecacht.
- **Max TTL** (optional): uebersteuert die `Cache-Control`-Dauer. `0` = Wert des Ziels.
- **Max Body** (optional): maximale Groesse einer gecachten Antwort in KiB. Standard
  512 KiB, groessere Antworten gehen direkt durch.
- Ein Cache-Treffer traegt den Header `x-justport-cache: hit`.
- Maximal 2000 Eintraege im Cache, abgelaufene werden zuerst entfernt.

## Zugriffs-Protokoll

Unter **JustPort → Protokoll** (Link auf der JustPort-Seite) siehst du die letzten
Proxy-Anfragen in einer eigenen Ansicht, getrennt vom DNS-Protokoll:

- Tabelle mit Zeit, Client-IP, Host, Methode, Pfad, Status und Latenz.
- Farbige Status-Codes: gruen (2xx), blau (3xx), gelb (4xx), rot (5xx).
- Filter nach Host, automatische Aktualisierung alle 5 Sekunden.
- Die letzten 10.000 Eintraege im Arbeitsspeicher, ein Neustart leert das Log.

## Minecraft

Minecraft Java fragt vor dem Verbinden nach `_minecraft._tcp.<name>`. JustDNS antwortet mit
einem SRV-Record, der den Port nennt, und legt die Ziel-IP gleich dazu. In Minecraft reicht
deshalb `mc.justdns` als Serveradresse. Minecraft Bedrock wertet SRV nicht aus, dort bleibt der
Port nötig: nimm dafür die Art **Sonstiges**.

## Namen, die schon vergeben sind

- Jeder Name lässt sich nur einmal vergeben, auch nicht zusätzlich als JustHome-Portal.
- Gibt es für die Adresse schon einen eigenen [DNS-Rewrite](rewrites.de.md), lehnt JustPort
  den Namen ab. Entsteht der Rewrite später, hat er Vorrang, und **Prüfung** zeigt eine Warnung.

## Cluster und Backup

Die Kurzadressen gelten auf allen Nodes eines [Clusters](high-availability.de.md), jeder
Eintrag wird einzeln synchronisiert. Webseiten-Namen zeigt jede Node auf ihre eigene IP. Die
Einträge liegen in `justport.json` im Datenverzeichnis (änderbar mit
`JUSTDNS_JUSTPORT_PATH`) und sind Teil des [Backups](backup.de.md). Eigene Domain und
Zertifikat stehen als optionale Felder `publicName` und `certId` bzw. `acmeOrderId` im
Eintrag, ältere Dateien laden unverändert. Im Cluster wandern sie in einer eigenen Sammlung,
ältere Nodes reichen sie unverändert weiter. Die Proxy-Einstellungen stehen im optionalen Feld
`proxy`, das Basic-Auth-Passwort nur als Hash, und wandern ebenfalls in einer eigenen
Sammlung. Hat ein Eintrag eine Zugriffsliste oder Anmeldung, reist auch seine HTTPS-Angabe
getrennt: ältere Nodes liefern diese Domain dann gar nicht aus statt ohne Prüfung.
Aktualisiere im Cluster trotzdem alle Nodes, damit die Domain überall erreichbar ist. Das
Zertifikat selbst gleicht der Cluster wie alle Zertifikate ab, JustACME bestellt nur auf der
Hauptnode.

HTTPS mit lokalem Zertifikat steht als optionales Feld `localTls` im Eintrag und wandert im
Cluster in einer eigenen Sammlung. Ältere Nodes reichen es weiter und leiten die Kurzadresse
wie bisher per `302` zum Ziel. Die JustDNS-CA gilt für den ganzen Cluster: die Hauptnode legt
sie an, der Cluster gleicht sie samt Schlüssel verschlüsselt ab, so reicht eine CA auf den
Geräten für alle Nodes. Die Zertifikate der Kurzadressen stellt jede Node selbst aus. CA und
Zertifikate liegen im Ordner `local-ca` im Datenverzeichnis (änderbar mit
`JUSTDNS_LOCAL_CA_DIR`). Wie die übrigen Zertifikate sind sie nicht Teil des Backups: nach
einer Neuinstallation ohne Cluster entsteht eine neue CA, die du erneut installierst. Ist die
Hauptnode noch auf einer älteren Version, kennt sie den Schalter nicht: aktualisiere zuerst die
Hauptnode.
