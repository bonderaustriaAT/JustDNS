# Block- & Freigabelisten

*Eine englische Fassung dieser Anleitung liegt in [lists.md](lists.md).*

Hier entscheidest du, was JustDNS standardmäßig fürs ganze Netzwerk blockt und was
immer erlaubt werden soll. Öffne die Seite **Block- & Freigabelisten**.

Alles hier setzt die **globale Vorgabe** — die Basis, die jedes Gerät bekommt. Für
Ausnahmen bei einem Gerät oder einer Gruppe siehe [Richtlinien](policies.de.md).

## Die drei Dinge auf dieser Seite

In der Seitenleiste klappt **Block- & Freigabelisten** in zwei Unterseiten auf: **Eigene Listen
per URL** enthält *Immer erlauben*, *Immer blocken* und deine Feeds per URL;
**Fertige Listen** enthält den Katalog.

### 1. Immer erlauben

Domains auf dieser Liste werden **nie** geblockt — auch dann nicht, wenn eine aktive
Blockliste sie blocken würde. So behebst du einen *Fehlalarm* (false positive): eine
Seite, die du willst, die eine Liste aber fälschlich erwischt.

- Füge eine Domain hinzu (z. B. `meine-bank.example`), optional mit einer Notiz, warum.
- Ein Eintrag gilt automatisch für alle Subdomains: `example.com` erlaubt auch
  `www.example.com`. Um nur einen Host zu erlauben, trag genau diesen Host ein
  (`login.example.com`).
- Ein Name braucht mindestens einen Punkt; ein bloßer Name wie `nas` wird abgelehnt.
  Ein Name mit Umlauten (`bücher.example`) wird in seiner ASCII-Form gespeichert
  (Punycode, `xn--bcher-kva.example`), in der auch die Anfragen ankommen, und greift
  deshalb.

**Eine Freigabe hat immer Vorrang vor einem Block.** Sie ist die stärkste Regel im System.
Eine eigene Freigabe (global, Gruppe, Gerät, Zeitplan) gilt gegen jede Blockquelle:
Blocklisten und Abos, eigene Regeln, geblockte Dienste, Zeitpläne und Internet-Pausen,
den Phishing- und NRD-Block, CNAME-Uncloaking (eine freigegebene Domain bleibt frei,
auch wenn ihr CNAME-Ziel auf einer Liste steht) und den Response-IP-Filter
(Threat-IPs). Sie gilt genau in ihrem Geltungsbereich und auch für alle Subdomains,
gib deshalb keine ganzen Hoster wie `github.io` frei. Einträge aus abonnierten
Freigabelisten heben nur Blocklisten und Dienste auf, nie Phishing, NRD,
CNAME-Uncloaking oder Threat-IPs.

Die Hostnamen deiner konfigurierten Upstream-Server (DoT/DoH) werden automatisch
freigestellt, damit eine Blockliste (z.B. eine DoH-Blockliste) nicht versehentlich
die eigenen Upstream-Server blockiert. Diese automatische Freigabe passt sich bei
jeder Upstream-Aenderung von selbst an.

Eine Freigabe darf so eingetragen werden, wie sie gerade vorliegt: als Domain, als
Adblock-Ausnahme (`@@||example.com^`, auch mit `$important`), als `||example.com^` oder
als URL (`https://www.example.com/seite` gibt `www.example.com` frei). Das gilt auch für
Freigaben an Geräten, Gruppen und Zeitplänen und für Freigabe-Abos im AdGuard-Format.
Regeln mit einschränkenden Optionen (`$client=`, `$dnstype=`) werden nicht übernommen,
und `||example.com^$important` ohne `@@` ist ein Block, keine Freigabe.

Freigaben, die nur für ein Gerät oder eine Gruppe gelten, stehen in derselben Karte
unter **Nur für einzelne Geräte oder Gruppen**, mit dem Namen des Geräts bzw. der
Gruppe. Über das ✕ entfernst du sie direkt dort. Solche Freigaben entstehen etwa in
der Seitenanalyse mit **Nur {Gerät}** oder im Protokoll.

### 2. Immer blocken

Deine eigene manuelle Blockliste — Domains, die weg sollen, egal welches Abo. Es gilt
dieselbe Subdomain-Regel (`tracker.example` blockt auch `ads.tracker.example`).

#### Schalter je Eintrag

Jeder eigene Eintrag in **Immer erlauben** und **Immer blocken** hat einen eigenen
Schalter. Schaltest du ihn aus, bleibt der Eintrag mit seiner Notiz stehen, wirkt
aber nicht mehr: Er zählt nicht mehr zu den aktiven Domains und taucht in keiner
Freigabe- oder Blockmenge mehr auf, als wäre er nicht vorhanden. Schaltest du ihn
wieder an, gilt er sofort wieder. So testest du, ob ein Eintrag wirklich die Ursache
eines Problems ist, ohne ihn zu verlieren. Fügst du dieselbe Domain erneut hinzu,
wird ein abgeschalteter Eintrag wieder angeschaltet.

#### Die beiden Zahlen an einer Karte

Oben rechts an jeder Karte steht, wie viele eigene Eintraege gespeichert sind: genau
die Zeilen, die darunter stehen. Unter der Liste steht eine zweite Zahl, **wirksam
freigegeben** bzw. **wirksam gesperrt**. Die zaehlt die Namen, die am Ende wirklich
zusammenkommen: deine eigenen Eintraege plus die aktiven Listen (bei den Freigaben
dazu die Upstream-Server), jeder Name nur einmal. Die beiden Zahlen duerfen deshalb
auseinanderliegen, das ist kein Fehler und kein Verlust.

#### Eintraege ohne Wirkung

Steht an einem Eintrag **ohne Wirkung**, liest JustDNS diese Schreibweise heute nicht
mehr als Domain, der Eintrag wirkt also nicht. So etwas kann aus einer alten
Sicherung oder aus einem Abgleich zwischen Nodes stammen. Der Eintrag bleibt stehen,
damit nichts stillschweigend verschwindet. Entferne ihn und trage den Namen neu ein.
Beim Laden und beim Wiederherstellen werden ausserdem Eintraege, die auf denselben
Namen hinauslaufen (etwa `Example.COM` und `*.example.com`), zu einer Zeile
zusammengelegt; Notizen beider bleiben erhalten, und ein aktiver Eintrag bleibt aktiv.

### 3. Eigene Listen (Custom Lists)

Du kannst eigene benannte Listen anlegen, um Domains thematisch zu bündeln, z. B.
„Gaming ohne Tracker" oder „Smart-TV". Jede Liste ist entweder eine Freigabe- oder
eine Blockliste, hat einen Namen, eine Beschreibung, Farbe und optional ein Emoji.

**Migration.** Beim ersten Start nach dem Update wandern deine bisherigen Einträge aus
*Immer erlauben* und *Immer blocken* automatisch in zwei vorgefertigte Listen
(„Meine Freigaben" / „Meine Sperren"). Die Einträge gehen nicht verloren.
Beim ersten Öffnen der Seite erscheint ein Hinweis dazu.

**Anlegen.** Klick **+ Neue Liste**, vergib einen Namen, wähle den Typ (Freigabe oder
Block), optional Farbe/Emoji, und bestätige. Du kannst bis zu 50 Listen mit je
10.000 Einträgen anlegen.

**Vorrang.** Einträge in einer eigenen Freigabeliste gelten wie *Immer erlauben*, also
auch gegen Phishing, NRD, CNAME-Uncloaking und Threat-IPs. Per URL abonnierte
Freigabelisten heben nur Blocklisten und Dienste auf.

**Einträge hinzufügen.** In der Detailansicht einer Liste gibst du Domains ein wie
bei *Immer erlauben*/*Immer blocken*. Im Protokoll kannst du über **Zu Liste
hinzufügen** eine Domain direkt einer bestimmten Liste zuordnen.

**Exportieren und teilen.** Klick **Exportieren** an einer Liste, um sie als
`.justlist`-Datei (JSON) herunterzuladen. Die Datei enthält Name, Beschreibung,
Autor und alle Einträge. Teile sie per Mail, in einem Forum oder auf GitHub.

**Importieren.** Klick **Importieren** und wähle eine `.justlist`-Datei. JustDNS legt
eine neue Liste mit den Einträgen an.

**Abonnieren.** Statt einer Datei kannst du auch eine URL zu einer `.justlist`-Datei
angeben. JustDNS lädt die Liste und aktualisiert sie regelmäßig. Lokale Änderungen
(deaktivierte Einträge) bleiben bei einer Aktualisierung erhalten.

**Scope.** Custom Block-Listen tauchen automatisch in den Richtlinien auf: du kannst
sie dort pro Gerät oder Gruppe ein-/ausschalten, genau wie Abos.

### 4. Abos & der Katalog

Ein **Abo** ist eine externe Blockliste (ein „Feed“), die JustDNS herunterlädt und
aktuell hält — zum Beispiel die kuratierten
[Hagezi](https://gitlab.com/hagezi/mirror)-Listen. Der **Katalog** bietet eine
Reihe fertiger Feeds (Hagezi, OISD, StevenBlack, Frogeye, URLhaus, Phishing Army und
unsere eigenen Listen); schalte einen an und JustDNS holt ihn sofort. Keiner ist
standardmäßig an. Eine Filterleiste grenzt den Katalog nach Kategorie ein: *Werbung*,
*Sicherheit*, *Threat-IPs*, *Telemetrie*, *Umgehung* und *Freigabe*. Die Listen für neu
registrierte Domains (NRD) stehen nicht in diesem Katalog; sie werden auf der Seite
[Phishing-Schutz](phishing.de.md) eingeschaltet.

Jeder Katalog-Eintrag zeigt ein **Fehlalarm-Risiko** (1 = vernachlässigbar … 5 = hoch),
damit du vor dem Einschalten einschätzen kannst, wie aggressiv er ist. Einige Einträge
tragen zusätzlich ein **„Empfohlen"**-Badge, die sinnvollen Standardwahlen, wenn du
nicht jeden Eintrag einzeln abwägen willst: aktuell *Hagezi Normal* fürs Blocken von
Werbung/Trackern, *Hagezi Threat Intelligence* für den Sicherheitsschutz, *JustDNS
DACH* für deutschsprachige Reichweitenmessung und *JustDNS Threat-IPs* (siehe
[Response-IP-Listen](#response-ip-listen-nach-antwort-adresse-blocken)).

Unter **Eigene Listen per URL** fügst du auch einen eigenen Feed hinzu: einen Namen
(Pflichtfeld, reine Leerzeichen zählen nicht), die URL (`http://` oder `https://`)
und den Typ (**Blockliste**, **Freigabeliste** oder **IP-Blockliste**), dann
**Abonnieren**. JustDNS lädt ihn sofort.
Ein Feed darf eine schlichte Liste mit einer Domain pro Zeile sein, eine hosts-Datei
(`0.0.0.0 ads.example.com tracker.example.com`, jeder Name in der Zeile zählt) oder
Host-Regeln im Adblock-Stil (`||ads.example.com^`). Zeilen, die mit `#` oder `!`
beginnen, und ein angehängter ` # Kommentar` werden ignoriert.

Um Name, URL oder Art eines Feeds nachtraeglich zu aendern, klick das
**Stift-Symbol** neben dem Feed. Ein Dialog oeffnet sich mit den aktuellen
Werten; aendern und **Speichern**. Traegt ein Feed noch die URL als Namen,
bleibt das Namensfeld leer, damit du gleich siehst, wo der Name hingehoert.
Bei URL-Aenderung wird der alte Cache geloescht und die neue URL sofort
abgerufen.

Klick **Alle Listen aktualisieren**, um jetzt jeden Feed neu zu laden; sonst
aktualisieren sie sich alle 12 Stunden. Ein Feed, dessen Download fehlgeschlagen ist,
wird eigens nach 5, dann 15, dann alle 60 Minuten erneut versucht, bis er wieder
klappt.

**Erst testen, dann übernehmen.** Jede Blockliste im Katalog und jedes per URL
abonnierte Block-Feed trägt einen **Testen**-Knopf, der die Liste gegen dein eigenes
[Protokoll](query-log.de.md) der letzten 24 Stunden oder 7 Tage misst, ohne etwas
einzuschalten. Er zeigt, wie viele Anfragen die Liste zusätzlich blocken würde,
aufgeschlüsselt nach Gerät und nach Domain, und markiert Namen, die du ausdrücklich
erlaubst und die sie trotzdem erwischen würde, damit du Wirkung und Kollateralschaden
vor dem Übernehmen siehst. Freigabe-Feeds und IP-Blocklisten haben keinen
Testen-Knopf.

Bei einer Liste, die du schon abonniert hast, nutzt der Test die gespeicherte Kopie
und antwortet sofort, auch wenn gerade eine Aktualisierung läuft. Eine Katalog-Liste,
die noch nie eingeschaltet war, muss dafür erst geladen werden; das dauert einen
Moment, und bei einer nicht erreichbaren Adresse endet der Test mit einer Meldung.

## Response-IP-Listen (nach Antwort-Adresse blocken)

Die Listen oben greifen alle auf den **Namen**, der nachgefragt wird. Eine
**Response-IP-Liste** greift stattdessen auf die **Adresse, auf die eine Antwort
auflöst**. Liefert ein Upstream-Server eine Antwort, prüft JustDNS jede IPv4-Adresse darin
gegen die Liste; bei einem Treffer wird die **ganze Antwort verworfen** und das Gerät
bekommt dieselbe Block-Antwort wie bei einem geblockten Namen (Null-IP, sonst
NXDOMAIN). Das erwischt einen bösartigen Host auch dann, wenn seine
Domain auf keiner Blockliste steht, und eine wechselnde Domain, die immer auf dieselbe
Schad-Adresse zeigt.

- Füge sie als Abo vom Typ **IP-Blockliste** hinzu und trag die Feed-URL ein, genau wie
  bei einem Domain-Feed. Listen enthalten einzelne IPv4-Adressen und CIDR-Bereiche
  (z. B. `203.0.113.0/24`), eine pro Zeile, mit `#`-Kommentaren.
- Der Katalog bringt **JustDNS Threat-IPs** mit, unsere eigene Liste von C2-, Dropper-
  und Malware-Adressen aus dem Honeypot-Netz (Empfohlen-Badge, nicht automatisch an).
- Ein Treffer zählt im [Protokoll](query-log.de.md) als **Geblockt** mit dem Grund
  `threat-ip`, damit du einen Antwort-IP-Block von einem Namens-Block unterscheidest.

Response-IP-Listen sind **global** (sie gelten für jedes Gerät) und decken aktuell
**IPv4**-Antworten ab. Eine `AAAA`-Antwort wird ebenfalls verworfen, wenn die schon
zwischengespeicherte `A`-Antwort desselben Namens die Liste trifft, damit der Block
nicht über IPv6 umgangen wird. Eine Domain auf deiner Immer-erlauben-Liste überschreibt einen
Response-IP-Block **nicht**: die Adresse ist die Bedrohung.

Damit eine einzelne gelistete Adresse in einem großen, geteilten CDN keinen großen
Dienst lahmlegt, nimmt JustDNS die veröffentlichten IPv4-Bereiche der großen
Netze (Google/YouTube, Cloudflare, Fastly) immer vom Response-IP-Block aus. Diese
eingebaute Freigabeliste ist dauerhaft aktiv, braucht keine Einrichtung und wird in der
Listen-UI nicht angezeigt; sie greift nur, solange eine Response-IP-Liste aktiv ist.
Eine direkte Schad-IP liegt nicht in diesem Raum und bleibt geblockt, und ein
bösartiger **Name** hinter so einem CDN wird weiterhin vom normalen Namens-Block
erfasst.

## Nur hinterlegte Listen blocken

JustDNS bringt keine eingebaute Blockliste mit. Geblockt wird nur, was auf einer
hier hinterlegten Liste steht: deine eigene Blockliste und aktive Abos. Ohne Liste
wird alles aufgelöst. Nach der Einrichtung also unter **Fertige Listen** eine
Blockliste einschalten oder eine eigene per URL hinzufügen.

## Gut zu wissen

- Block- und Freigabe-Einträge, deine Abos und welche Katalog-Feeds an sind, stecken
  alle in deinem [Backup](backup.de.md).
- Änderungen gelten live für neue Anfragen.

---

## Für die technisch Neugierigen

**Matching.** Einträge sind Host-Regeln, per Domain-Suffix abgeglichen: ein Eintrag
für `example.com` trifft `example.com` und jedes `*.example.com`, aber nicht
`nichtexample.com`. Vollständige `*.example.com`-Wildcard-Syntax wird akzeptiert und
wie `example.com` behandelt; Teil-Wildcards wie `ads.*.com` nicht.

**Auflösungs-Reihenfolge.** Zur Rebuild-Zeit verschmelzen deine manuellen
Freigabe-Einträge und jeder aktive *Freigabe*-Feed zu einer Freigabe-Menge; deine
manuellen Block-Einträge und jeder aktive *Block*-Feed werden zu Blockquellen. Die
[Richtlinien-Engine](policies.de.md) prüft dann zuerst die Freigaben (eine Freigabe bricht
ab), dann die Blockquellen in fester Reihenfolge. Die erste treffende Blockquelle ist
das, was das [Protokoll](query-log.de.md) als Grund nennt. Ein Response-IP-Block
läuft **nach** dem Eintreffen der Antwort (aus Cache oder vom Upstream-Server), sodass ein Name,
der die Block-Prüfung passiert, über seine aufgelöste Adresse trotzdem verworfen
werden kann.

**Speicher.** Alle Block-Feeds teilen sich eine kompakte Tabelle: eine Domain, die
auf mehreren Feeds steht, liegt nur einmal im Speicher, mit einem Vermerk, welche
Feeds sie führen. Ein Block nennt weiterhin den genauen Feed, und ein Scope (Gruppe,
Gerät, Zeitplan) kann einzelne Feeds weiterhin an- oder abschalten. Jede Anfrage
prüft alle Feeds in einem Durchgang. Ändert sich die Auswahl der aktiven Feeds oder
wird ein Feed aktualisiert, baut JustDNS die Tabelle im Hintergrund neu, die alte
antwortet bis dahin weiter.

**Feeds auf der Platte.** Abos werden unter dem `/data`-Volume zwischengespeichert,
sodass der Blocker beim Start sofort und ohne Netzwerk-Runde gefüllt ist; ein
geplanter Refresh (und der Knopf **Alle Listen aktualisieren**) holt sie neu. Deine
Listen-Konfiguration übersteht Neustarts und Image-Updates.

**Refresh und Schutzregeln.** Der erste Hintergrund-Refresh läuft 30 Sekunden nach
dem Start, danach alle 12 Stunden; fehlgeschlagene Feeds bekommen einen eigenen
Wiederholversuch nach 5, 15 und dann alle 60 Minuten bis zum nächsten vollen Durchlauf.
Ein Download landet zuerst in einer temporären Datei neben dem Cache und ersetzt ihn
nur, wenn er diese Prüfungen besteht:

- **Leerer Feed:** ein Download ohne brauchbare Regel (etwa eine Fehlerseite) wird
  abgelehnt, die letzte gute Kopie bleibt in Gebrauch.
- **Starker Schwund:** ein Feed, der mehr als 1.000 Regeln hatte und jetzt weniger als
  ein Zehntel davon liefert, wird ebenso abgelehnt.
- **Zeitlimit:** ein einzelner Download darf höchstens 120 Sekunden dauern. Eine
  Größengrenze gibt es nicht, auch sehr große Listen werden vollständig gelesen.
- **Unveränderter Feed:** ein identischer Download lässt den Cache unberührt und löst
  keinen Rebuild aus.

Ein abgelehnter oder fehlgeschlagener Download markiert die Zeile des Feeds mit
**Aktualisierung fehlgeschlagen**, während die letzte gute Kopie weiterarbeitet. Der Grund
steht direkt daneben in der Zeile: bei einer Fehlerantwort der HTTP-Status mit der URL,
sonst getrennt benannt als Zeitüberschreitung, DNS-Fehler (Host nicht gefunden),
TLS-Fehler oder Verbindungsfehler. Hat der Download keine einzige Regel ergeben, nennt
die Meldung die Anzahl der gelesenen Zeilen.

**Abruf-Schutz (SSRF).** Feed-URLs ruft die Node selbst ab, daher verweigert JustDNS
Ziele im Link-Local-Bereich (inklusive der Cloud-Metadaten-Adresse `169.254.169.254`
und IPv6 `fe80::/10`), bekannte Cloud-Metadaten-Endpunkte, die unspezifizierte und
die Broadcast-Adresse. Ein Hostname wird aufgelöst und jede Adresse geprüft, erneut
bei den tatsächlich angewählten Adressen. Loopback und private LAN-Adressen bleiben
erlaubt, damit ein selbst gehosteter Mirror funktioniert. Weiterleitungen folgt JustDNS bis
zu fünf Mal, und jedes Ziel durchläuft dieselbe Prüfung. Beim Abruf schickt JustDNS einen
eigenen User-Agent mit, damit CDNs die Anfrage nicht mit **403** abweisen.

**Parsing.** Domain-Feeds akzeptieren bloße Domains, hosts-Zeilen (die Adresse fällt
weg, jeder folgende Name bleibt, `localhost`, `localhost.localdomain` und
`broadcasthost` werden übersprungen) und `||domain^`-Regeln. Dazu kommen die erweiterten
Adblock-Regeln, abonnierte Listen werden automatisch darauf geparst, siehe
[Erweiterte Adblock-Syntax](extended-syntax.de.md). Zeilen mit Pfad, Port oder
Teil-Wildcard werden übersprungen, damit eine kaputte Zeile nie zu einer zu breiten
Regel wird. IP-Blocklisten akzeptieren einzelne IPv4-Adressen und
IPv4-CIDR-Bereiche (`/0` bis `/32`); Zeilen, die mit `#`, `;` oder `!` beginnen, sind
Kommentare.

---

> **Downgrade-Hinweis:** Eigene Listen (Custom Lists) sind ab der Version verfuegbar,
> die dieses Feature eingefuehrt hat. Ein Downgrade auf eine aeltere Version entfernt
> die eigenen Listen aus der Oberflaeche. Die Daten bleiben in `lists.json` erhalten
> und sind nach einem erneuten Update wieder sichtbar.
