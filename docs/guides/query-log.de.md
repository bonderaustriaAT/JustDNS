# Das Protokoll

*Eine englische Fassung dieser Anleitung liegt in [query-log.md](query-log.md).*

Das **DNS-Protokoll** (die Seite **Protokoll** im Menü) ist die detaillierte Aufzeichnung jeder DNS-Anfrage: was gefragt
wurde, von welchem Gerät, wann, wie es beantwortet wurde und worauf es auflöste. So
beantwortest du „Warum lädt diese Seite nicht?“ oder „Mit wem redet dieser Smart-TV
eigentlich?“.

## Eine Zeile lesen

Jeder Eintrag zeigt:

- **Zeit** der Anfrage.
- **Gerät / Client** — der Gerätename, wenn du es [benannt hast](devices.de.md), sonst
  die IP-Adresse.
- **Name**, der abgefragt wurde, in Kleinbuchstaben und ASCII-Form. Ein
  internationalisierter Name (mit Umlauten oder anderen Nicht-ASCII-Zeichen) erscheint
  in seiner Punycode-Form (`xn--...`), so wie er über DNS läuft.
- **Wie es beantwortet wurde** — am Zeilenanfang als **farbiger Punkt** markiert, eines
  von:
  - **Cache** — aus dem lokalen Cache geliefert.
  - **Upstream** — bei deinen Upstream-Servern nachgefragt.
  - **Lokal** — von JustDNS selbst beantwortet.
  - **Rewrite** — von einem deiner [Rewrites](rewrites.de.md) beantwortet.
  - **Geblockt** — von einem Filter gestoppt. Ein farbiges **Grund-Tag** sagt auf einen
    Blick warum, und das Aufklappen der Zeile zeigt den vollständigen
    [Entscheidungs-Trace](decision-trace.de.md).
- **Transport** — kam die Anfrage verschlüsselt herein, trägt die Zeile ein Tag **DoT**
  oder **DoH**. Eine unverschlüsselte Anfrage über Port 53 bleibt ohne Tag; das
  Aufklappen der Zeile nennt den Transport, sofern er aufgezeichnet wurde.
- **Phishing** — hat die [Phishing-Erkennung](phishing.de.md) angeschlagen, trägt die
  Zeile direkt neben dem Namen eine Markierung: **gelb** für eine Warnung, **rot** für
  einen Block.
- **Adressen**, auf die es auflöste (leer bei einem Block oder einem
  Nicht-Adress-Record).
- **Server** — in einem [Hochverfügbarkeits](high-availability.de.md)-Verbund zeigt ein
  kleines Abzeichen, welcher Knoten die Anfrage beantwortet hat, und zwar per
  **Hostname** (dem Host-Teil der Knoten-Adresse) statt einer kryptischen ID. Die Zeilen
  des eigenen Knotens sind gedämpft und als dieser Knoten markiert. Auf einer
  einzelnen Node gibt es nur einen Server, daher bleibt das Abzeichen verborgen.

## Suche

Tippe ins Suchfeld, um das Protokoll nach **Domain oder IP** zu filtern. Es trifft jeden
Teil des **Namens** und der **Client-Adresse**, ohne Rücksicht auf Groß- und
Kleinschreibung. Eine Suche zählt als Filter: Sie liest die gesamte gespeicherte
Historie (siehe unten), sodass auch ein Name von vor einer Weile noch auftaucht. Um auf
ein Gerät nach seinem sprechenden Namen einzugrenzen, nimm stattdessen den Filter
**Gerät / Gruppe**. Nur solange ein Filter **Land / Netz** gesetzt ist, bleibt die Suche
im Live-Feed, und dort trifft sie auch den sprechenden Gerätenamen.

## Filtern und die gesamte Historie

Über der Liste liegt eine **Filterleiste**. Die häufigsten Filter liegen offen:

- **Quelle** — Umschalter für Geblockt, Cache, Upstream, Lokal und Rewrite. Tippe einen
  oder mehrere an; mehrere zeigen alle davon.
- **Transport** — Umschalter für **DNS** (unverschlüsselt über Port 53), **DoT** und **DoH**.
  Mehrfachauswahl: mehrere angetippte Wege zeigen alle davon. Einträge aus der Zeit vor
  dieser Version tragen keinen Transport und erscheinen deshalb bei keiner Auswahl.
- **Phishing** — zeigt nur Einträge, bei denen die
  [Phishing-Erkennung](phishing.de.md) angeschlagen hat: **Nur Treffer**, **Nur
  gewarnt** oder **Nur geblockt**. So findest du gezielt verdächtige Namen wie eine
  frisch registrierte Nachahmer-Domain — auch quer durch die ganze Historie.
- **Blockliste**: zeigt nur Treffer einer bestimmten Liste. Zur Auswahl stehen deine
  abonnierten Listen, die Presets und die **Eigene Blockliste**. Das Feld erscheint nur,
  wenn es mindestens eine Blockliste gibt.
- **Domains ausblenden**: Domains als Tags eintragen, mit Enter je Eintrag. Jeder Treffer
  auf die Domain und ihre Subdomains verschwindet aus der Liste (Suffix-Treffer, `google.com`
  erfasst also auch `www.google.com`). Praktisch, um Dauerläufer aus dem Bild zu nehmen.

Hinter **Mehr Filter** liegen die selteneren:

- **Record-Typ** — A, AAAA, HTTPS und so weiter.
- **Antwortcode** — NOERROR, NXDOMAIN, SERVFAIL, …
- **Upstream-Server** — welcher Upstream-Server geantwortet hat (es erscheinen nur die, die zuletzt
  geantwortet haben).
- **Gerät / Gruppe** — ein einzelnes [benanntes Gerät](devices.de.md) oder eine ganze
  [Gruppe](policies.de.md). Es werden nur benannte Geräte angeboten; eine Gruppe trifft
  alle Geräte darin. Ein als Adressbereich (CIDR) definiertes Gerät trifft dabei jede
  beobachtete Adresse in seinem Bereich — nach derselben „spezifischstes Gerät hat Vorrang“-
  Zuordnung wie in der Gerätespalte.
- **Land / Netz (ASN)** — grenzt nach dem Ziel der Antwort ein. Das wirkt nur auf den
  **Live-Feed**: Die gespeicherte Historie hat keinen Geo-Index, daher ruht dieser
  Filter, sobald ein anderer Filter auf die Historie umschaltet.
- **Von / Bis** — ein Zeitraum.

Sobald du einen Filter setzt oder etwas suchst (außer Land / Netz), wechselt die Seite vom Live-Verlauf auf die **gesamte
gespeicherte Historie**: Sie liest direkt aus dem dauerhaften Protokoll auf der Platte,
du bist also nicht mehr auf die jüngsten, im Arbeitsspeicher gehaltenen Einträge
beschränkt. Weil diese Ansicht über mehrere Tage reicht, zeigt die **Zeit**-Spalte hier
zusätzlich das **Datum**. **Live** bleibt auch mit Filter möglich: Der Schalter fragt die
gefilterte Ansicht alle paar Sekunden neu ab, neue Treffer erscheinen oben in der Liste,
bereits nachgeladene ältere Seiten bleiben stehen. Nur mit einem gesetzten **Bis**-Zeitpunkt
ist Live aus, denn ein abgeschlossener Zeitraum wächst nicht mehr. Mit **Ältere laden** unten
blätterst du weiter zurück, mit **Filter zurücksetzen** löschst du die Filter (ein eingegebener
Suchbegriff bleibt im Suchfeld, bis du ihn löschst) und kehrst zum Live-Verlauf zurück.

Das Suchfeld wirkt zusammen mit den Filtern — so zeigst du etwa jede **geblockte**
Anfrage nach *„doubleclick“* über einen bestimmten Nachmittag.

## Detail-Panel ein- und ausklappen

Rechts neben der Liste liegt das **Detail-Panel**. Der **Toggle-Button** in der Toolbar
klappt es ein: die Tabelle nutzt dann die volle Breite. Ein Klick auf eine Zeile
oeffnet das Panel automatisch wieder.

## Eine Zeile öffnen

Klicke eine Zeile an, um sie aufzuklappen. Das Detail zeigt den Datensatz (Domain,
Client, Typ, Transport, Antwortcode, Quelle, Antworten, aufgelöste Adressen, Dauer und die volle
Zeit) und den [Entscheidungs-Trace](decision-trace.de.md). Bei einem geblockten Eintrag
nennt es zusätzlich die **Liste** und die **Regel**, die den Namen heute trifft. Admins
und Editoren bekommen direkt dort eine Ein-Klick-Korrektur: **Auf Freigabeliste setzen**
für einen geblockten Namen, **Zur Blockliste hinzufügen** für einen, der durchkam. Sie
wirkt auf genau den Namen dieser Zeile. Steht der Name bereits auf der Gegenliste,
wird er dort automatisch entfernt, damit sich die beiden Listen nicht widersprechen.
Auf einem Follower im Cluster fehlt der Knopf, weil Änderungen auf der Hauptnode
gemacht werden.

## Herunterladen

Mit **Herunterladen** neben **Filter** speicherst du das Protokoll als Datei. Im Dialog
wählst du den **Zeitraum** (letzte 1, 2 oder 4 Stunden, oder unter **Eigene** eine freie
Anzahl Minuten ab jetzt, etwa die letzten 5 Minuten) und das **Format**:

- **TXT**: lesbar, eine Zeile je Anfrage, mit Kopf (Zeitraum, Filter) und am Ende der Anzahl.
- **CSV**: für Excel oder LibreOffice. Trennzeichen Semikolon (passt zu deutschem Excel)
  oder Komma (Standard je Sprache: Deutsch Semikolon, Englisch Komma), UTF-8 mit BOM, Felder
  mit Trennzeichen oder Anführungszeichen werden sauber gequotet. Werte, die mit `=`, `+`, `-`
  oder `@` beginnen, bekommen ein `'` davor, damit Excel sie nicht als Formel ausführt.
- **JSON Lines** (`.jsonl`): ein JSON-Objekt je Zeile, für Skripte, `jq` oder ein SIEM.
  Entscheidung, Grund und Typ stehen hier als feste Kürzel (`blocked`, `upstream`,
  `blocklist`), dazu die Zahlenwerte von Typ und Antwortcode. Neben dem Listennamen steht
  hier zusätzlich die interne ID der Liste.

Jede Zeile enthält Zeit (ISO 8601 mit Zeitzone des Servers), Gerät (Name und IP), Domain,
Typ, Transport, Entscheidung, Grund und den **Namen** der Liste (wenn vorhanden, nicht ihre
interne ID), Antwortcode, Antwort-IPs, Upstream, Node und Dauer. Die Reihenfolge ist wie in der Tabelle: neueste zuerst. Im
[Cluster](high-availability.de.md) enthält die Datei die Zeilen aller Nodes, die das Protokoll
dieser Node kennt, mit der Node-Spalte.

Standard ist das ungefilterte, komplette Protokoll des Zeitraums. Hast du gesucht oder
gefiltert, kannst du **Aktive Filter übernehmen** einschalten; dann gelten Suche,
Entscheidung, Transport, Gerät oder Gruppe, Typ, Antwortcode, Upstream, Phishing, Blockliste und
ausgeblendete Domains auch für die Datei. Der Zeitraum aus dem Dialog gilt trotzdem, das Von/Bis aus dem Filterfeld nicht.

**Komprimieren (gzip)** liefert eine `.gz`-Datei, deutlich kleiner und sinnvoll ab 2 Stunden.
Je Datei gelten höchstens 24 Stunden und 1.000.000 Zeilen; wird die Grenze erreicht, fehlen
die ältesten Anfragen, und die TXT-Datei sagt das am Ende. Der Dateiname nennt den
Zeitraum, etwa `justdns-log_20261207-1047_20261207-1147.csv`.

Herunterladen darf jede angemeldete Rolle, die das Protokoll sieht. Jeder Download landet
mit Zeitraum, Format und Filtern im Audit-Log (Aktion `queries.export`, per API-Token mit
dessen Namen). Es läuft immer nur ein Download zur Zeit, ein zweiter bekommt so lange eine
Absage. Je Benutzer sind höchstens 20 Downloads in 10 Minuten möglich. Ein Download endet nach
spätestens 30 Minuten, und liest der Browser 60 Sekunden lang nichts ab (etwa weil er
pausiert ist), bricht der Server ab und gibt den Platz frei.

Technisch: `GET /api/queries/export` mit `minutes` (1 bis 1440, Standard 60), `format` (`txt`,
`csv`, `jsonl`, Standard `txt`), optional `gzip=true`, `lang` (`de`, `en`), `delimiter` (`semicolon`, `comma`) und
denselben Filtern wie die Historie (`q`, `source`, `device`, `group`, `origin`, `recordType`,
`responseCode`, `resolver`, `phishing`, `transport`). Der Server liest die Datenbank seitenweise und
streamt die Datei, er hält nie den ganzen Zeitraum im Speicher. Mit einem API-Token
funktioniert der Aufruf auch per Skript.

## Löschen

Über **Löschen** neben dem Filter räumst du das Protokoll selbst auf, ohne auf die
Aufbewahrung zu warten. Zur Wahl stehen **Alles** oder alles **älter als** 7, 30 oder 90
Tage. Der Lauf gilt für den **ganzen Cluster**: die Hauptnode löscht bei sich und gibt
denselben Schnitt an jede andere Node weiter. War eine Node gerade nicht erreichbar,
sagt der Dialog das und der Schnitt wird beim nächsten Abgleich nachgeholt.

Der Knopf steht nur Administratoren und nur auf der Hauptnode zur Verfügung, wie die
übrigen Clusterfunktionen. Gelöschte Anfragen sind endgültig weg, und mit ihnen das,
was [Berichte](reports.de.md) und [Statistik](stats.de.md) aus diesem Zeitraum
errechnen. Löschst du **alles**, gehen auch die Gesamtzahlen auf der Übersicht auf null.

Technisch: `POST /api/queries/purge` mit `keepDays` (0 löscht alles). Die Antwort nennt
je Node, ob der Schnitt angekommen ist. Das Löschen läuft durch dieselbe Warteschlange
wie die Aufbewahrung, in Zeitscheiben, und hält den Writer nie auf. Jeder Lauf steht im
[Änderungsprotokoll](users-roles-mfa.de.md).

## An- oder ausschalten

Das Protokoll hängt davon ab, dass **Anfrageprotokoll** unter
[Einstellungen](settings.de.md) aktiv ist. Das ist ein echter Schalter an der
Aufzeichnung selbst: Schaltest du ihn aus, schreibt diese Node keine neuen Zeilen mehr
— Live-Ansicht, Explorer und die Dashboard-Statistik bekommen dann keine neuen Einträge
(das bereits Gespeicherte bleibt, bis die Aufbewahrung es entfernt). Wieder an, und die
Aufzeichnung läuft ab der nächsten Anfrage weiter — ohne Neustart. Dort stellst du auch
die **Aufbewahrung** ein: wie viele Tage Verlauf behalten werden (1 bis 365, Standard 7).
Ältere Einträge werden automatisch entfernt, geprüft einmal pro Stunde.

## Live-Ansicht vs. ganzer Cluster

Die **Live**-Ansicht zeigt nur die Anfragen, die **diese Node** beantwortet hat — ein
schneller Strom des eigenen Verkehrs aus dem Speicher. Sobald du **filterst**, liest die
Seite stattdessen die volle gespeicherte Historie, und im
[Cluster](high-availability.de.md) spannt die über **jede** Node: jede Node holt die
Einträge ihrer Partner, und ein **Server-Abzeichen** zeigt, welche Node die jeweilige
Zeile beantwortet hat. Nutzt ein Gerät also eine andere Node für DNS, siehst du es hier
nicht in der Live-Ansicht — filtere (oder öffne das Protokoll auf jener Node), dann
tauchen seine Anfragen auf, mit ihrem Node-Abzeichen.

---

## Für die technisch Neugierigen

Einträge werden in einen DuckDB-Store auf dem `/data`-Volume geschrieben
(`queries.duckdb`, oder der in `JUSTDNS_DB_PATH` gesetzte Pfad). Die Aufbewahrung wird
durch einen stündlichen Durchlauf durchgesetzt, der Einträge älter als das eingestellte
Fenster entfernt, in kleinen Zeitscheiben, damit er den Writer nie aufhält. Ist die
Protokolldatei beschädigt und lässt sich beim Start nicht öffnen, wird sie als
`queries.duckdb.corrupt-<ms>` beiseitegelegt (eine Unix-Zeit in Millisekunden, die
`.wal` daneben) und ein frisches Protokoll gestartet, sodass die Node weiter DNS
beantwortet; gelöscht wird nichts. Ein „Geblockt“-Eintrag hält die Kategorie und die konkrete Liste oder
Regel fest, die traf (dieselbe Reihenfolge, die die
[Richtlinien-Engine](policies.de.md) anwendet: zuerst Freigaben, dann deine eigene
Blockliste, Ad-hoc-Blocks von Gruppe und Gerät, deine Feeds, dann geblockte Dienste,
der erste Treffer hat Vorrang). Weil Blocken und Rewriting vor dem Cache
passieren, werden diese Quellen getrennt von Cache- und Upstream-Antworten
protokolliert, sodass das Protokoll genau widerspiegelt, welche Stufe jede Antwort
erzeugt hat. Das gezeigte Gerät wird aus der Quell-IP des Clients bei der Anzeige über
deine Geräteliste aufgelöst, sodass das Umbenennen eines Geräts auch vergangene Zeilen
aktualisiert.

**Zwei Lesepfade — warum.** Der Live-Verlauf liefert aus einem kleinen In-Memory-Ring
der jüngsten Ereignisse; das macht ihn sofort verfügbar und erlaubt das Polling alle
paar Sekunden, ohne die Platte anzufassen. Die gefilterte Ansicht führt stattdessen
eine echte Abfrage gegen den DuckDB-Store aus, der die gesamte aufbewahrte Historie
hält, nicht nur den Ring. Das sind zwei wirklich verschiedene Quellen — deshalb schaltet
ein gesetzter Filter auf den Store um: Der Ring kann „jede geblockte AAAA-Anfrage am
letzten Dienstag“ nicht beantworten. Der Store hängt den allerneuesten Ereignissen
um bis zu ein paar Sekunden hinterher (der Writer sammelt Zeilen und schreibt sie in
kurzem Intervall gebündelt weg); Live auf der gefilterten Ansicht holt deshalb in
derselben Taktung nach, statt den Ring zu tailen. Auch eine reine Textsuche nutzt
den Store und trifft Name oder Client-Adresse; nur die Live-Ansicht mit Geo-Filter trifft
zusätzlich Gerätenamen.
Die gefilterten Lesezugriffe nutzen eine zweite, nur lesende Datenbankverbindung, die
von der des Writers abgezweigt ist, sodass ein langer Scan den Strom neuer Ereignisse
nie blockiert.

**Zusammenführen im Cluster.** Jede Node holt von ihren Partnern nur deren **eigene**
Zeilen (nie Zeilen, die diese selbst von anderen übernommen haben), ab einer Marke je
Partner und nie weiter zurück als das Aufbewahrungsfenster, bis zu 5.000 Zeilen pro
Sync-Durchlauf. Übernommene Zeilen werden mit der Knoten-ID des Partners als Ursprung
gespeichert, und eine bereits vorhandene Zeile wird nicht doppelt geschrieben. Der
vollständige Entscheidungs-Trace bleibt auf der Node, die geantwortet hat (siehe
[Entscheidungs-Trace](decision-trace.de.md#im-cluster)).

**Das Server-Abzeichen** löst den Ursprung einer Zeile — die Knoten-ID, mit der die
Cluster-Synchronisierung jeden übernommenen Eintrag markiert — zur Anzeigezeit zu einem Hostnamen
auf, anhand des HA-Rosters (Knoten-ID → beworbene Adresse je Knoten). Angezeigt wird der
Host-Teil dieser Adresse, also `dns-02` statt einer 16-stelligen ID. Das Roster kommt über
einen kleinen Endpunkt `/api/nodes`, den jeder angemeldete Nutzer aufrufen darf (er trägt
nur Knoten-IDs und Hostnamen, nie den Sync-Schlüssel oder den Peer-Zustand), damit der
Explorer Zeilen auch für Betrachter beschriften kann, nicht nur für Admins. Ein Knoten ohne
beworbene Adresse zeigt schlicht kein Abzeichen.

**Blättern.** „Ältere laden“ nutzt *Keyset*-Paginierung statt eines Offsets: Jede Seite
merkt sich `(Zeit, Zeile)` ihres letzten Eintrags, und die nächste Seite fragt nach
Zeilen, die strikt älter sind. Das bleibt korrekt und schnell auch über Millionen von
Zeilen und wenn viele Ereignisse dieselbe Millisekunde teilen — wo ein schlichtes
`OFFSET` driften oder langsam würde. Der Block-Grund eines Eintrags wird weiterhin bei
Bedarf geholt, wenn du ihn aufklappst, sodass das Filtern kein Schema und keine Kosten
pro Zeile hinzufügt.
