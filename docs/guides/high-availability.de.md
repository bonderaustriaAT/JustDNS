# Hochverfügbarkeit (Knoten-Mesh)

*Eine englische Fassung dieser Anleitung liegt in [high-availability.md](high-availability.md).*

Ein einzelner JustDNS ist ein einzelner Ausfallpunkt: Startet er neu, aktualisiert
er sich oder stürzt er ab, steht die Namensauflösung im Netz. Mit der
Hochverfügbarkeit betreibst du **bis zu acht JustDNS-Knoten**, die synchron bleiben —
so kann jeder für sich antworten, und du kannst einen abschalten, ohne dass das Netz
es merkt.

Ein Cluster läuft im Normalfall mit einer **Hauptnode**. Du legst sie einmal auf der
Seite Hochverfügbarkeit fest (**Zur Hauptnode machen**) und verwaltest ab dann alles
dort: Jede Änderung auf der Hauptnode fließt zu allen anderen. Die übrigen Knoten sind
**nur-lesende Follower**. Sie beantworten DNS, öffnen ihr Dashboard und bleiben
synchron, weisen aber Änderungen ab; nur ihre Seite Hochverfügbarkeit bleibt bedienbar,
damit du den Cluster reparieren oder von einem Follower aus übernehmen kannst. Solange
keine Hauptnode festgelegt ist, ist jeder Knoten beschreibbar und Änderungen werden in
beide Richtungen zusammengeführt (siehe
[Den ganzen Cluster von einer Node aus verwalten](#den-ganzen-cluster-von-einer-node-aus-verwalten)).
JustDNS hält die Konfigurationen synchron und zeigt dir den Zustand jedes Knotens; es
schwenkt den Verkehr aber **nicht** selbst um (siehe
[Warum es kein automatisches Failover gibt](#warum-es-kein-automatisches-failover-gibt)).

Die Knoten bilden ein **vollständiges Mesh**: Jeder synchronisiert direkt mit jedem anderen,
sodass ein ausgefallener Knoten die Synchronisierung der übrigen nie unterbricht und ein
zurückkehrender Knoten automatisch aufholt. Einen neuen Knoten verbindest du immer nur
mit **einem** bestehenden von Hand — die anderen findet und vermascht er selbst.

Die Funktion ist **standardmäßig aus**. Es läuft keine Synchronisierung und die
Knoten-Schnittstelle bleibt geschlossen, bis du sie aktivierst und die Knoten selbst
verbindest.

## Was synchronisiert wird

Alles, was du im Dashboard einstellst:

- **Einstellungen**: alle Servereinstellungen (Upstream-Server, DNSSEC, Tempo-Profil, das
  Ziel des automatischen Backups …).
- **Listen** — deine Block- und Freigabe-Einträge und deine Feed-Abos.
- **Rewrites** — DNS-Rewrites und die Adressobjekte, auf die sie verweisen.
- **Geräte und Gruppen** — benannte Geräte, ihre Gruppen und die Richtlinien je Ebene.
- **Zeitpläne** — die wiederkehrenden Zeitfenster.
- **Zertifikate** — der ganze [Zertifikatsspeicher](certificates.de.md),
  **inklusive der privaten Schlüssel**, sodass ein Zertifikat, das du auf einem Knoten
  anlegst, hochlädst oder erneuerst, auf allen vorhanden ist (sein Schlüssel reist nur
  über diese authentifizierte Knoten-zu-Knoten-Synchronisierung, nie zu einem Gerät). Die
  Zertifikatsauswahl des Modul-Webservers wird mitgeteilt; die DoT/DoH-Auswahl bleibt
  knotenlokal, weil jeder Knoten seinen eigenen Hostnamen bedient.
- **JustConnect**: Ordner, Verbindungen, Rechte, vertraute Host-Keys sowie die
  gespeicherten SSH-Schlüssel und Passwörter, damit eine Verbindung von jeder Node aus
  gleich funktioniert. Schlüssel und Passwörter laufen nur über den verschlüsselten
  Sync zwischen den Nodes und werden auf jeder Node mit deren eigenem Schlüssel neu
  versiegelt. Offene SSH-Sitzungen wandern nicht mit: Eine Sitzung läuft auf der Node,
  an der du angemeldet bist.
- **JustACME**: DNS-Anbieter mit ihren Tokens, Zertifikate, Konto und Kontoschlüssel.
  Bestellt und erneuert wird nur auf der Hauptnode (ohne Hauptnode auf keiner), die Zertifikate kommen über den
  Zertifikatsspeicher auf die anderen Nodes.
- **Dashboard über HTTPS**: Schalter, Zertifikat und HTTP-Umleitung gelten auf allen
  Nodes, eingestellt auf der Hauptnode. Die Umleitung greift auf einer Node erst, wenn sie
  dort einmal über HTTPS geöffnet wurde.
- **Benutzer und Logins** — alle Konten mit Rolle, Passwort und Zwei-Faktor-Anmeldung
  (TOTP-Secret und Wiederherstellungscodes). So gelten dieselben Logins, inklusive
  erzwungener Zwei-Faktor-Anmeldung, auf jedem Knoten. Mit einer Hauptnode folgen die Konten der
  Hauptnode: Passwort oder Zwei-Faktor-Anmeldung änderst du dort (ein Follower weist Kontoänderungen ab,
  weil die nächste Synchronisierung sie wieder zurücksetzen würde). Anmelden auf einem Follower
  funktioniert wie gewohnt, und ein auf einem Follower verbrauchter
  Wiederherstellungscode bleibt auf jedem Knoten verbraucht. Ohne Hauptnode gilt
  eine bestätigte Zwei-Faktor-Anmeldung als „klebrig": Hat ein Knoten sie für ein Konto, behält die Synchronisierung
  sie und trägt sie auf die anderen Knoten, eine versehentlich ältere Kopie kann die
  Zwei-Faktor-Anmeldung also nie still abschalten. Der Kompromiss ist bewusst: **In
  einem Cluster ohne Hauptnode musst du die Zwei-Faktor-Anmeldung auf jedem Knoten löschen, um sie von einem
  Konto zu entfernen**, sonst spielt ein Knoten, der sie noch hat, sie bei der nächsten
  Synchronisierung wieder ein.

- **Protokoll / Statistik-Historie** — jeder Knoten zieht auch die
  **Protokolleinträge der anderen Knoten**, sodass der *Protokoll*-Explorer auf jedem
  Knoten den gesamten Cluster-Verkehr über das Aufbewahrungsfenster zeigt und die
  Lebenszeit-Statistik nach einem Schwenk auf einen anderen Knoten nicht bei null
  steht. Nur der Explorer und die Gesamtzähler vereinigen sich; das Live-Dashboard
  (der jüngste Ring, die heutige Aktivität, die Geräte- und Upstream-Server-Ansichten)
  bleibt knotenlokal. Jede Protokollzeile trägt ein kleines **Knoten-Badge**, das
  zeigt, von welchem Knoten sie stammt. Wie weit das zurückreicht, bestimmt die
  **Protokoll-Aufbewahrung** unter *Einstellungen → Protokoll* (standardmäßig sieben
  Tage): dieses Fenster beschneidet jetzt das lokale Log **und** begrenzt, was
  synchronisiert wird.

- **Schutz-Pause** — deaktivierst du den Schutz vorübergehend (die Fehlersuche-Pause
  auf dem Dashboard), gilt das für den **ganzen Cluster** bis zum selben
  Ablaufzeitpunkt, nicht nur für den Knoten, an dem du sie gesetzt hast. Sonst würde
  ein Gerät, das mehrere Knoten als DNS nutzt, nach kurzer Zeit wieder auf einen noch
  blockenden Knoten treffen. Sie bleibt laufzeit-only: ein vollständiger Neustart des
  Clusters löscht sie.

Bewusst **nicht** synchronisiert wird alles Knotenlokale — die Knoten-ID, die eigene
Adresse und der Anzeigename dieses Knotens, sein DoT/DoH-**Hostname** samt
Zertifikatsauswahl, die **Server-IP des Modul-Webservers** (jeder Knoten ist unter
seiner eigenen erreichbar), die Mesh-Mitgliedschaft, **Login-Sitzungen** (du meldest dich
an jedem Knoten separat an) und der Betriebszustand. Die Hochverfügbarkeit auf einem
Knoten abzuschalten schaltet sie darum nie auch auf den anderen ab.

## Einrichtung

Du richtest zuerst **jede JustDNS-Node ganz normal** ein, jede auf eigenem Host.
Dann auf **jedem** Knoten:

1. **Öffne *Hochverfügbarkeit*** in der Seitenleiste (nur für Admins).
2. **Schalte die Hochverfügbarkeit ein** (Schritt 1 des Assistenten).
3. **Setze den gemeinsamen Schlüssel** (Schritt 2): ein langes, zufälliges Geheimnis
   (mindestens 32 Zeichen aus mindestens zwei Zeichenklassen: Groß, Klein, Ziffer,
   Sonderzeichen). Er muss auf **jedem Knoten exakt gleich** sein; damit
   weisen sie sich gegenseitig aus. Alternativ pinnst du ihn über eine
   Umgebungsvariable (siehe unten). Wie auch immer du ihn setzt: Ein Knoten bewahrt ihn
   **im Ruhezustand verschlüsselt** auf, zusammen mit seinen übrigen Geheimnissen
   (siehe [Verschlüsselung im Ruhezustand](secrets-at-rest.de.md)).
4. **Setze die eigene Adresse dieses Knotens** (Schritt 3) — die Web-Adresse, unter der
   die anderen Knoten ihn erreichen (z. B. `http://192.168.20.5:8080`). Sie ist aus der
   Adresse vorausgefüllt, über die du die Seite aufgerufen hast. Sie wird im Cluster
   bekannt gemacht, damit sich neu hinzukommende Knoten mit diesem vermaschen können;
   ohne sie kann dieser Knoten zwar von anderen ziehen, bleibt neuen aber unsichtbar.
   **`http` und `https` gehen beide.** Hast du das Dashboard über HTTPS offen, steht
   hier die HTTPS-Adresse, und der Beitritt funktioniert trotzdem: Knoten prüfen
   untereinander das Zertifikat nicht, denn ein Zertifikat aus der JustDNS-CA kennt
   kein öffentlicher Wurzelspeicher. Der Schutz hängt hier nicht am Zertifikat,
   sondern am gemeinsamen Schlüssel, unter dem jede Nutzlast versiegelt ist.
5. **Tritt dem Cluster bei** (Schritt 4) — trage die Adresse **irgendeines** Knotens
   ein, der bereits im Cluster ist (z. B. `http://192.168.20.6:8080`). JustDNS prüft die
   Verbindung mit dem gemeinsamen Schlüssel und vermascht sich bei Erfolg mit diesem
   Knoten — den Rest findet und verbindet es dann von selbst.

Der **erste** Knoten, den du aufsetzt, hat noch niemanden zum Beitreten; er wartet
einfach bei Schritt 4, bis ein anderer Knoten ihm beitritt, und wechselt dann von
selbst in die Cluster-Ansicht.

Sobald ein Knoten vermascht ist, wird die Seite zur **Knotenliste**: dieser Knoten und
jeder Partner, je mit Ampel, Adresse, Version und Zeitpunkt der letzten Synchronisierung, dazu
die Knöpfe **Jetzt synchronisieren** und **Cluster verlassen** sowie **Knoten
entfernen** je Partner (das × auf seiner Karte).

Zum Schluss **legst du die Hauptnode fest**: Drücke auf dem Knoten, von dem aus du
verwalten willst, auf seiner Karte **Zur Hauptnode machen**. Die Festlegung
synchronisiert sich auf jeden Knoten, und die anderen werden zu nur-lesenden Followern.

### Einen Knoten entfernen

Einen Partner mit dem **×** entfernen oder selbst **Cluster verlassen** fragt zuerst
nach und **benachrichtigt dann die verbleibenden Knoten**, der Knoten verschwindet also
mesh-weit auf einmal und bleibt nicht als unerreichbarer Eintrag liegen, den jeder
Knoten weiter anzusprechen versucht. Auch der entfernte Knoten selbst wird direkt
benachrichtigt und verlässt den Cluster; ist er in dem Moment offline, geht er bei der
nächsten Synchronisierung, sobald er die Entfernung sieht. Das Entfernen bleibt: Die Kopie
eines anderen Knotens kann ihn nicht wieder hereinholen, und ein Knoten, der gegangen
ist, wird nie von selbst zurückgeholt.

Einen versehentlich entfernten Knoten holst du durch **ausdrückliches erneutes
Beitreten** zurück, von beiden Seiten aus: auf dem entfernten Knoten mit **Beitreten**
oder indem du seine Adresse auf einem Cluster-Knoten einträgst. Seine Daten auf den
anderen Knoten bleiben erhalten, die Synchronisierung konvergiert also günstig. Ein Knoten, der
gegangen ist, vergisst außerdem seine alte Hauptnode und kann so sauber einem anderen
Cluster beitreten.

**Wird die Hauptnode entfernt, wird die Festlegung gelöscht**, damit die übrigen Knoten
nicht nur-lesend zurückbleiben: Sie werden wieder beschreibbar, und du legst mit **Zur
Hauptnode machen** eine neue Hauptnode fest.

Einen nur **vorübergehend offline** stehenden Knoten lässt du stehen: Er holt von selbst
auf, wenn er zurückkommt. Ein Knoten, der **länger als 30 Tage** weg war, übernimmt bei
seiner Rückkehr einmalig den Stand des Clusters, damit zwischenzeitlich gelöschte
Einträge nicht zurückkommen.

### Automatische Entfernung nach 7 Tagen

Ein Knoten, der **7 Tage** lang nicht erfolgreich synchronisiert hat, wird automatisch
aus dem Cluster entfernt. Der entfernte Knoten bekommt einen Roster-Tombstone und alle
verbleibenden Knoten werden benachrichtigt, genau wie bei einer manuellen Entfernung.
Ab **Tag 3** zeigt die Karte des offline-Knotens eine Warnung mit den verbleibenden
Tagen bis zur Entfernung.

Wenn der entfernte Knoten wieder startet, sieht er seinen eigenen Tombstone und geht in
den *abgelösten* Zustand: Er löscht seine Partner, sein Roster und seine Fremddaten. Um
dem Cluster wieder beizutreten, muss der Admin den Beitritt ausdrücklich wiederholen
(über den HA-Assistenten oder eine Seed-Adresse). Das verhindert, dass ein vergessener
Knoten sich still mit veralteten Daten zurückmeldet.

Für ein HomeLab sind **zwei Knoten** die empfohlene Größe: eine Hauptnode und ein
Follower geben dir Redundanz ohne zusätzliche Komplexität.

Für weitere Knoten öffne in der Knotenliste **Weiteren Knoten
hinzufügen**. Der Assistent führt dich durch und zeigt einen Live-Knotenzähler (z. B.
*2/8 Knoten*): Richte den neuen Knoten ein, schalte HA ein und setze dann am neuen
Knoten denselben **gemeinsamen Schlüssel** (**Schlüssel anzeigen** zeigt ihn hier zum
Kopieren, sobald du dein aktuelles Passwort und, falls aktiv, deinen Zwei-Faktor-Code eingibst)
und trage **eine** Seed-Adresse dieses Clusters ein (der Assistent bietet die Adresse
dieses Knotens zum Kopieren an). Der neue Knoten vermascht sich dann von selbst mit
allen, bis zu acht Knoten insgesamt; ab acht meldet der Assistent, dass der Cluster
voll ist.

### Wer beim Beitritt Vorrang hat

Jeder Knoten wurde getrennt eingerichtet, hat also schon eigene Einstellungen, einen
eigenen Admin, vielleicht überlappende Listeneinträge.

**Hat der Cluster eine Hauptnode**, übernimmt der beitretende Knoten immer deren
Konfiguration und Konten, unabhängig von der Wahl im Beitritts-Schritt (der Schritt
weist darauf hin). Was nur auf dem beitretenden Knoten existiert, bleibt nicht
erhalten; übertrage es vorher auf die Hauptnode, wenn du es brauchst.

**Hat der Cluster keine Hauptnode**, triffst du beim Beitritt **eine Wahl**: *der
Cluster* (Standard: dieser Knoten übernimmt dessen Konfiguration) oder *diese Node*
(die Konfiguration dieses Knotens setzt sich durch). Diese Wahl entscheidet **jeden
echten Konflikt** auf einmal: dieselbe Einstellung, denselben Listeneintrag, dieselbe
Gruppe, denselben Gerätenamen, Benutzer und so weiter. Was nur auf **einer** Seite
existiert, bleibt immer erhalten, ein Beitritt ist eine Vereinigung, nie eine Löschung.
Nach dem Beitritt konvergieren die Knoten, und ab dann gilt die normale Regel: **Die
jeweils neuere Änderung hat Vorrang.** (Genau darum überträgt sich eine auf einem Knoten neu
eingerichtete Zwei-Faktor-Anmeldung auf alle: Eine frische Einrichtung ist schlicht die neueste Änderung.)

### Den Schlüssel per Umgebungsvariable pinnen

Statt den Schlüssel im Assistenten einzutippen, kannst du ihn auf jedem Knoten setzen:

```
JUSTDNS_SYNC_KEY=<eine lange, zufällige Zeichenkette>
```

Ist er so gesetzt, zeigt der Assistent den Schlüssel als außerhalb der App verwaltet
und lässt ihn dort nicht ändern. Zwei weitere optionale Variablen justieren den Sync:

```
JUSTDNS_NODE_ID=<stabile ID>       # wird automatisch erzeugt und gespeichert, wenn leer
JUSTDNS_SYNC_INTERVAL=30           # Sekunden zwischen den Synchronisierungen (mindestens 5)
```

### Sicherheit: Behandle den Schlüssel wie die Passwort-Datenbank

Seit Benutzer mitsynchronisiert werden, trägt der Snapshot, den ein Knoten vom Partner
holt, **alle Konten samt Passwort-Hashes und TOTP-Secrets** sowie die privaten
Zertifikatsschlüssel. Diese Nutzlast reist **verschlüsselt** — jeder Knoten leitet aus
dem gemeinsamen Schlüssel einen symmetrischen Schlüssel ab (HKDF-SHA256) und versiegelt
jede Peer-Antwort mit ChaCha20-Poly1305. Ein Mitleser auf der Leitung sieht also nur
Geheimtext, und der gemeinsame Schlüssel selbst reist **nie** — ein Knoten beweist, dass
er ihn hält, indem er eine Nutzlast schickt, die sich unter ihm öffnen lässt. Das gilt
auch über eine offene `http`-Leitung im selben Netz. Der gemeinsame Schlüssel bleibt
damit das Kronjuwel: Wer ihn hat, kann denselben Schlüssel ableiten, den Snapshot lesen
und verändern (und damit auch die Zwei-Faktor-Anmeldung aushebeln). Darum:

- **Nutze einen langen, zufälligen Schlüssel** (mindestens 32 Zeichen aus mindestens
  zwei Zeichenklassen: Groß, Klein, Ziffer, Sonderzeichen; der Assistent verlangt das).
  Ein kurzer oder erratbarer Schlüssel gibt die Credential-Datenbank preis.
- **TLS ist jetzt optionale Härtung, keine Pflicht.** Die Nutzlast ist ohnehin
  verschlüsselt; eine HTTPS-Adresse des Partners legt nur eine zweite Schicht darüber.
- **Den Schlüssel anzuzeigen verlangt dein Passwort.** **Schlüssel anzeigen** fragt nach
  dem aktuellen Passwort (und bei aktiver Zwei-Faktor-Anmeldung nach dem Zwei-Faktor-Code), eine gestohlene Sitzung
  allein kann ihn also nicht lesen.
- **Bei Verdacht auf einen kompromittierten Schlüssel:** den Schlüssel auf jedem Knoten
  wechseln **und** alle Passwörter neu setzen, denn der alte Schlüssel konnte die Hashes
  bereits kopiert haben.

> **Gemischte Versionen während eines Updates.** Knoten auf verschiedenen Versionen
> synchronisieren weiter: Ein älterer Knoten behält Daten, die er von einem neueren nicht
> lesen kann, und reicht sie unverändert weiter, statt sie zu löschen. Aktualisiere die
> Follower vor der Hauptnode (**Cluster aktualisieren** unter **System & Diagnose** erledigt
> das für dich).
> Versionen von vor der verschlüsselten Peer-Synchronisierung können mit aktuellen gar nicht
> sprechen; dort pausiert die Synchronisierung, bis jeder Knoten aktualisiert ist, die Auflösung
> läuft die ganze Zeit weiter.

## Den ganzen Cluster von einer Node aus verwalten

Die **Hauptnode** (der Primary) ist der normale Weg, einen Cluster zu betreiben. Du
legst sie auf der Seite Hochverfügbarkeit mit **Zur Hauptnode machen** auf der Karte
dieses Knotens fest. Ab dann gilt:

- **Die Hauptnode ist der Ort zum Verwalten.** Alles, was du dort änderst,
  synchronisiert auf jeden Knoten.
- **Jede andere Node ist eine nur-lesende Follower-Node.** Ihr Dashboard öffnet sich
  weiterhin, zum Einloggen und Nachsehen beim Debuggen, zeigt aber einen Hinweis mit der
  Adresse der Hauptnode und weist Änderungen ab, auch Kontoänderungen. (Die Seite
  Hochverfügbarkeit selbst bleibt auf einer Follower-Node bedienbar, damit du den Cluster
  reparieren oder die Rolle übernehmen kannst.)
- **Die Konfiguration der Hauptnode hat immer Vorrang.** Follower spiegeln die Konfiguration
  der Hauptnode als Ganzes, ein veralteter Knoten kann also nie eine Einstellung
  clusterweit abschalten.

Ohne festgelegte Hauptnode ist jeder Knoten beschreibbar, und eine Änderung auf einem
beliebigen Knoten synchronisiert per Last-Writer-Wins zu den anderen (der Legacy-Modus).
In diesen Modus fällt ein Cluster auch zurück, wenn die Hauptnode entfernt wird, weil das
Entfernen die Festlegung löscht.

Jeder Knoten hat zudem ein paar Einstellungen, die *nie* synchronisieren, weil sie pro
Knoten verschieden sein müssen: Anzeigename, DoT/DoH-Hostname, welches gespeicherte
Zertifikat er zeigt und seine Server-Adresse (jeder Knoten ist unter seiner eigenen
erreichbar). Von der Seite Hochverfügbarkeit der Hauptnode aus setzt du diese auf
**jeder** Node: Öffne die Karte der Node, bearbeite **Node-Einstellungen** und speichere.
Ebenso löst du dort mit **Node aktualisieren** ein Ein-Klick-Update auf jeder Node aus (sie
sichert sich zuerst, verschlüsselt mit dem eingegebenen Passwort), sodass du dich nie auf
den anderen Knoten einloggen musst.

Du kannst von der Hauptnode aus auch den **ganzen Cluster auf einmal** aktualisieren. Auf
ihrer Seite **System & Diagnose** aktualisiert **Cluster aktualisieren** jede Node in
sicherer Reihenfolge: jeden Follower einzeln, die Hauptnode **zuletzt**. Zur nächsten Node
geht es erst, wenn die eben aktualisierte wieder läuft und die **neue Version** ausliefert
(so ist nie mehr als eine Node gleichzeitig unten), und die Hauptnode selbst kommt erst
dran, wenn alle Follower gesund sind. Jede Node nimmt **dieselbe** Version, sichert sich
zuerst (verschlüsselt mit dem einen Passwort, das du eingibst), und du musst dich auf
keiner Node einloggen. Bevor die erste Node angefasst wird, lässt die Hauptnode den Updater
auf **jeder** Node eine Prüfung machen (Docker erreichbar, Container gefunden, neues Image
verfügbar, genug Plattenplatz). Meldet eine Node ein Problem, wird nichts aktualisiert, und
der Grund steht bei dieser Node. Kommt eine Node nicht rechtzeitig zurück (oder hat ihr Updater sie
zurückgerollt), **stoppt der Vorgang und die Hauptnode bleibt unangetastet**, du stehst
also nie mit dem ganzen Cluster mitten im Update da: Node in Ordnung bringen und erneut
starten.

Ist die Hauptnode einmal weg, öffne die Seite Hochverfügbarkeit einer überlebenden Node
und wähle **Als Hauptnode übernehmen**. Diese Node wird zum Primary und ist wieder
beschreibbar. Ist die alte Hauptnode dauerhaft weg, entferne sie danach aus dem Cluster.
Einen Knopf, der die Festlegung löscht, ohne eine neue Hauptnode zu wählen, gibt es
nicht; das Entfernen der Hauptnode löscht sie, ebenso die API (`POST /api/ha/primary`
mit leerer `nodeId`).

## Knoten neu starten

Auf der **Hochverfügbarkeit**-Seite kann die Hauptnode mehrere Knoten auf einmal neu
starten. Die Schaltfläche "Knoten neu starten" oeffnet eine Auswahl:

- Folger werden zuerst angeboten, die Hauptnode steht immer zuletzt.
- Nicht erreichbare Knoten sind ausgegraut.
- **Nacheinander** startet einen nach dem anderen, der naechste erst, wenn der vorige
  antwortet. **Gleichzeitig** startet alle auf einmal (kurz ohne Redundanz).

Einzelne Knoten lassen sich auch direkt auf der **Zustand**-Seite neu starten.

## Verlauf, Diagnose und Werkzeuge

Die Seite **Hochverfügbarkeit** hat die Reiter **Nodes**, **Verlauf & Diagnose** und
**Werkzeuge**. Das Cluster-Update startest du auf der Hauptnode unter **System & Diagnose**.

**Verlauf & Diagnose** beginnt mit einem Ergebnis (*Alles in Ordnung*, *Achtung* oder
*Gestört*) und diesen Prüfpunkten:

- **Nodes erreichbar**: jede Node synchronisiert.
- **Synchronisierung pünktlich**: Anteil erfolgreicher Synchronisierungen der letzten 24 Stunden.
- **Gleiche Version**: alle Nodes laufen auf derselben Version.
- **Uhrzeit**: Abweichung der Uhren unter 5 Sekunden (sonst NTP prüfen).
- **Konfiguration gleich**: alle synchronisierten Bereiche haben dieselbe Prüfsumme.
- **Geräte je Node**: wie viele Geräte in 24 Stunden mehr als eine Node gefragt haben.
  Das ist nur ein **Hinweis** (grauer Punkt) und kein Befund: Geräte fragen meist die
  erste eingetragene DNS-Adresse und wechseln erst, wenn sie nicht antwortet. Dass
  viele Geräte nur eine Node fragen, ist also normal, auch wenn beide Nodes
  eingetragen sind.

Darunter liegen Kennzahlen, die Synchronisierung je Node im 15-Minuten-Raster über 24 Stunden,
die Liste **Geräte je Node**, der Vergleich der Konfiguration je Bereich, die
Verbindung zu jeder Node (Dauer der Synchronisierung, Uhr) und die Ereignisse des
Clusters. Laufzeit, Container-RAM, Festplatte und Updater je Node stehen auf der Seite
[Zustand](health.de.md).

Unter **Werkzeuge**:

- **Ausfall proben** nimmt eine Node für kurze Zeit aus dem DNS (sie beantwortet dann
  keine Anfragen) und zeigt danach, wie viele Geräte auf eine andere Node
  ausgewichen sind. So prüfst du, ob der Ausweichweg deiner Geräte wirklich
  funktioniert. Die Probe endet von selbst und startet nur, wenn eine andere Node
  gerade synchronisiert.
- **Hinweise bei Ausfall** zeigt, ob ein Webhook meldet, wenn die Synchronisierung mit
  einer Node länger ausfällt, und führt zu den Einstellungen dafür.

### Cluster-Update

Das Cluster-Update liegt auf der Hauptnode unter **System & Diagnose** (**Cluster
aktualisieren**). Muss der Updater einer Node einmal von Hand erneuert werden (ein alter
Updater von vor v0.56.0 oder gar keiner), zeigt die Seite [Zustand](health.de.md) auf der
Hauptnode das für jede Node, mit dem Befehl zum Kopieren. Den Befehl per SSH auf dem Host dieser Node ausführen; der Hinweis verschwindet,
sobald der neue Updater läuft. Die Hauptnode aktualisiert einen Follower nach dem anderen
und sich selbst zuletzt.
Während eine Node neu startet, zeigt ihre Zeile, wie lange
die Hauptnode noch wartet (höchstens 15 Minuten). Der Lauf hält früher an, die
Hauptnode bleibt dann unverändert, wenn:

- die Prüfung vor dem Update auf einer Node ein Problem findet. Dann ist noch keine Node
  angefasst; der Grund steht in der Zeile der Node.

- der Updater auf dieser Node meldet, dass das Update fehlgeschlagen ist oder
  zurückgerollt wurde. Der Grund steht dabei, Einzelheiten zeigt
  `docker logs justdns-updater` auf dieser Node.
- die Node sich 15 Minuten lang nicht mit der neuen Version meldet. Mit einem älteren
  Updater auf **macvlan** ist das meist eine neue IP nach dem Neustart. Ein aktueller
  Updater behält IP- und MAC-Adresse des Containers, auch ohne feste `ipv4_address`,
  dort passiert das also nicht.

Ist die Node aktualisiert, meldet sich aber von einer anderen Adresse als ihrer
Cluster-Adresse, läuft das Update weiter und die Zeile zeigt die neue Adresse.
Korrigiere die Adresse (feste `ipv4_address` oder die neue Adresse im Cluster),
sonst scheitert die Synchronisierung mit dieser Node.

## Beide Knoten bei den Geräten eintragen

Weil JustDNS den Verkehr nicht selbst umschwenkt, sollten deine Geräte **beide**
Knoten nutzen können. Zwei gängige Wege:

- **Zwei Resolver.** Verteile beide JustDNS-IPs per DHCP (oder in den
  Netzwerkeinstellungen jedes Geräts). Das Betriebssystem weicht auf den zweiten
  Resolver aus, wenn der erste nicht antwortet. Einfach und überall verfügbar. Bis
  dahin fragen die meisten Geräte nur den ersten, ob der Wechsel klappt, zeigt
  **Werkzeuge > Ausfall proben**.
- **Eine gemeinsame virtuelle IP.** Setze etwas wie `keepalived` vor das Paar, sodass
  eine schwebende IP immer auf einen lebenden Knoten zeigt. Mehr bewegliche Teile,
  aber die Geräte sehen nur eine Adresse.

**Verschlüsseltes DNS (DoT/DoH) mit zwei Nodes.** Gib jeder Node ihren eigenen
Hostnamen, etwa `dns1.home.example` und `dns2.home.example`. Die Zertifikate werden im
Cluster synchronisiert, Hostname und Zertifikatsauswahl bleiben je Node. Browser nehmen
nur eine DoH-URL und weichen nicht aus; wie du unter Windows 11 echtes Ausweichen
bekommst, steht unter [Verschlüsseltes Client-DNS](encrypted-dns.de.md). DoH nicht
hinter einen Reverse Proxy stellen.

**Dashboard hinter einem Reverse Proxy.** Jede Node hat ihr eigenes Dashboard, lege
also je Node einen Proxy-Eintrag an (`dns1…` → Node 1, `dns2…` → Node 2). Im Alltag
verwaltest du fast alles auf der Hauptnode, die Einstellungen kommen per Abgleich zu den
Followern. Den Eintrag für einen Follower brauchst du, um ihn direkt zu erreichen, etwa
wenn die Hauptnode gerade weg ist.

## Warum es kein automatisches Failover gibt

Automatisches Failover — ein Knoten erklärt den anderen für tot und reißt dessen
Adresse an sich — ist die Stelle, an der Hochverfügbarkeits-Setups meist scheitern:
Ein kurzer Netz-Aussetzer lässt beide Knoten glauben, sie seien allein, beide
beanspruchen die Adresse, und die Auflösung ist kaputter als ohne jedes Failover. Es
sicher zu machen braucht Quorum und Fencing — viel Maschinerie für einen Resolver im
Heim- oder Kleinbüro-Einsatz.

JustDNS hört bewusst bei **Sync + Status** auf. Beide Knoten antworten weiter, deine
Geräte erreichen ohnehin beide — das gibt dir die Ausfallsicherheit ohne das
Split-Brain-Risiko. Der Resolver-Rückfall des Betriebssystems *ist* dein Failover,
und er ist erprobt.

---

## Für die technisch Neugierigen

**Mit einer Hauptnode ist die Hauptnode maßgeblich.** Je Zyklus holt ein Follower den
Snapshot der Hauptnode und spiegelt deren Konfiguration und Ledger als Ganzes; seine
eigene Kopie oder die eines anderen Followers hat nie Vorrang, und synchronisiert er mit einem
anderen Follower, behält er, was er hat. Genau das hindert einen veralteten Knoten
daran, eine Einstellung (einen Schutzschalter, das Privacy-Modul, die Festlegung der
Hauptnode selbst) clusterweit zu löschen, nur weil er etwas anderes mit neuerem Stempel
speichert. Eines wird weiterhin von der Follower-Seite zusammengeführt: auf einem
Follower verbrauchte Wiederherstellungscodes (ist die Code-Liste einer Seite eine echte
Teilmenge der anderen, hat die kleinere Vorrang). Danach stellt jeder
Knoten seine eigenen Identitätsfelder wieder her, das Spiegeln benennt also nie einen
Knoten um und zeigt seine Zertifikate nie woanders hin.

**Ohne Hauptnode ist das Modell Last-Writer-Wins mit Tombstones.** Jeder Knoten führt ein
kleines *Ledger* in `/data/ha.json`: Für jede synchronisierte Entität (Schlüssel
`"<Sammlung>/<ID>"`) vermerkt er einen Inhalts-Hash, den Zeitpunkt, zu dem ihr
aktueller Zustand gesetzt wurde, und welcher Knoten ihn gesetzt hat. Je Zyklus holt
ein Knoten das Ledger und die Sammlungen des Partners; pro Schlüssel hat das
spätere `(Zeitstempel, Knoten-ID)` Vorrang. Eine Löschung hinterlässt einen **Tombstone** —
eine datierte Markierung, dass die Entität weg ist —, damit „auf A gelöscht" Vorrang vor
„auf B noch vorhanden" hat, statt dass B sie in der nächsten Runde neu anlegt.
Tombstones werden nach 30 Tagen entfernt. Ein Knoten, der nach mehr als diesen 30 Tagen
zurückkommt, stempelt sein ganzes Ledger einmalig auf den ältesten Zeitpunkt um, sodass
beim ersten Merge jeder Konflikt an den Cluster geht und Löschungen, die er nie gesehen
hat, nicht rückgängig gemacht werden.

**Es konvergiert, weil der Merge symmetrisch und kommutativ ist.** Jeder Knoten zieht
und mergt jedes Intervall dasselbe gegen jeden seiner Partner, und der Merge ist eine
reine Funktion über eine *totale* Ordnung aus `(Zeitstempel, Knoten-ID)` — die
Knoten-ID bricht den Gleichstand, wenn zwei Uhren dieselbe Millisekunde zeigen.
`merge(A, B)` und `merge(B, A)` liefern dasselbe, und Mergen ist idempotent; alle
Knoten landen also bei identischer Konfiguration, egal wer zuerst und in welcher
Reihenfolge gemergt hat. Weil der Snapshot auch die Ledger-Einträge des Partners
trägt, propagiert eine Änderung **transitiv**: A's Änderung erreicht C über B, auch
wenn A und C nie direkt sprachen — darum trägt dieselbe Engine zwei Knoten wie acht.

**Das Mesh baut sich aus einem gegossipten Roster selbst auf.** Neben der Konfiguration
trägt jeder Snapshot einen *Roster* — Knoten-ID → Adresse —, zusammengeführt mit
demselben Last-Writer-Wins (für die eigene Adresse ist ein Knoten maßgeblich). Zieht
ein Knoten von einem Partner, meldet er in den Request-Headern zugleich seine eigene ID
und Adresse an — so wird selbst ein Knoten bekannt, der nur zieht. Jeden Zyklus
verbindet sich ein Knoten mit jedem Roster-Mitglied, mit dem er noch nicht vermascht
ist, bis zu sieben Partner; **eine** Seed-Adresse genügt also, damit ein neuer Knoten den
ganzen Cluster findet und sich mit ihm vermascht. Der Roster trägt auch **Tombstones**:
einen Knoten entfernen — oder ein Knoten, der geht — markiert seinen Roster-Eintrag als
entfernt, auf diesen Moment gestempelt, und diese Markierung hat Vorrang und gossippt
genauso, sodass eine lebende Kopie auf einem anderen Knoten ihn nicht wiederbeleben kann
und das Auto-Mesh die Verbindung einstellt. Der entfernende (oder gehende) Knoten meldet
den Weggang zusätzlich direkt bei den verbleibenden Partnern und beim entfernten Knoten
selbst (`/api/ha/depart`), damit er sofort wirkt statt erst beim nächsten Zug; ein in
dem Moment nicht erreichbarer Partner erfährt es später über den Tombstone. Ein Knoten,
der gegangen ist oder entfernt wurde, gilt als *abgelöst*: Er verwirft Partner und
Roster, stoppt das Auto-Mesh und vergisst seine alte Hauptnode. Nur ein ausdrücklicher
Beitritt stempelt seinen eigenen Roster-Eintrag neu, was den alten Tombstone schlägt und
den abgelösten Zustand beendet; das Auto-Mesh tut das nie, ein entfernter Knoten wird
also nie per Gossip zurückgeholt. Unlesbarer Zustand wird nie überschrieben: Eine
beschädigte `ha.json` wird als `ha.json.bad-<Zeit>` beiseitegelegt und die
Hochverfügbarkeit startet ausgeschaltet.

**Ein Beitritt ist nur ein einmaliger Zeitstempel-Schub.** Die Wahl „der Cluster /
diese Node" ist kein eigener Modus: Das gesamte Ledger des beitretenden Knotens wird
einmalig gestempelt — weit zurück, um den Cluster zu übernehmen, oder auf jetzt, um Vorrang zu
bekommen —, sodass das normale Last-Writer-Wins danach jeden echten Konflikt
entscheidet, während Einträge, die es nur auf einem Knoten gibt, keinen Gegner haben
und einfach erhalten bleiben. Automatisch entdeckte Partner stempeln nie um; der Seed
hat das bereits entschieden. Ein alleinstehender Knoten, der mit *der Cluster* beitritt,
verwirft zuerst eine Hauptnode-Festlegung aus einem früheren Cluster, damit der Cluster,
dem er beitritt, entscheidet, wer die Hauptnode ist. Sobald der beitretende Knoten die
Hauptnode des Clusters kennt, gilt das maßgebliche Spiegeln von oben, und die Wahl spielt
keine Rolle mehr.

**Die Zwei-Faktor-Anmeldung wird so zusammengeführt, dass eine Synchronisierung sie nicht abschalten kann.** Ein
Benutzerdatensatz wird als Ganzes per Last-Writer-Wins aufgelöst — das konnte, als die
Knoten erstmals Benutzer synchronisierten, einen Knoten, dessen Kopie einen späteren
Zeitstempel *ohne* Zwei-Faktor-Anmeldung trug, allen die Zwei-Faktor-Anmeldung nehmen lassen. Darum wird die Zwei-Faktor-Anmeldung in
einem Cluster ohne Hauptnode eigens zusammengeführt: Hat eine der Seiten eine
*bestätigte* Zwei-Faktor-Anmeldung für ein Konto, behält sie der zusammengeführte Datensatz. Die
Auswahl ist deterministisch und symmetrisch, sodass die Knoten auf „Zwei-Faktor-Anmeldung aktiv"
konvergieren statt zu flattern. Der bewusste, sichere Preis: Das Entfernen der Zwei-Faktor-Anmeldung propagiert
dort nicht, lösche sie auf jedem Knoten. Mit einer Hauptnode werden Konten von der
Hauptnode gespiegelt, die Zwei-Faktor-Anmeldung auf der Hauptnode zu entfernen propagiert also.

**Das Protokoll synchronisiert sich als append-only Vereinigung.** Ein Query-Event
wird nie geändert oder gelöscht, es gibt also keinen Konflikt zu lösen: jeder Knoten
zieht die Events der *anderen* Knoten und hängt sie an sein eigenes durable Log an.
Eine Zeile trägt eine **Herkunft** — leer für eine lokal beantwortete Anfrage, die
Knoten-ID des Peers für eine gezogene — und ein Knoten liefert **nur seine eigenen**
Zeilen aus, sodass im Vollmesh nichts weitergeleitet wird und keine Schleife entsteht.
Die Synchronisierung ist inkrementell: jeder Knoten führt je Peer ein **Wasserzeichen** (das
jüngste `at_ms`, das er eingespielt hat) und fragt nur Zeilen ab dort an, wobei die
Grenz-Millisekunde erneut gezogen und per natürlichem Schlüssel entdoppelt wird. Ein
Hintergrund-Prune löscht auf jedem Knoten Zeilen jenseits des Aufbewahrungsfensters,
sodass das Log begrenzt bleibt; der Pull ist auf dasselbe Fenster begrenzt, damit kein
Knoten Zeilen holt, die er sofort wieder verwerfen würde. Die gezogenen Zeilen
speisen das durable Log und die Lebenszeit-Summen, nie die Live-Hot-View — darum bleibt
das Dashboard knotenlokal, während der Explorer vereinigt.

**Der Hash ist über Builds hinweg stabil.** Es ist ein 64-bit-FNV-1a über die
kanonische JSON-Form jeder Entität, nicht Rusts `DefaultHasher` (dessen Ausgabe sich
zwischen Builds ändern kann und nie gespeichert werden darf). Nur so kann ein Knoten
über Neustarts und Versionen hinweg „unverändert" von „bearbeitet" unterscheiden.

**Rollende Updates reichen Unbekanntes durch.** Ein Knoten, der Einträge erhält, die er
nicht lesen kann (eine Sammlung oder einen Listentyp aus einer neueren Version), legt sie
beiseite und gibt sie in seinen eigenen Snapshots unverändert weiter, statt sie zu
löschen, ein Cluster mitten im Update verliert also keine Daten, die die neueren Knoten
geschrieben haben.

**Die Knoten-Endpunkte authentifizieren und verschlüsseln mit dem gemeinsamen
Schlüssel, nicht mit einem Login.** Ein Knoten hält keine Dashboard-Sitzung. Aus dem
gemeinsamen Schlüssel leiten beide Seiten per HKDF-SHA256 denselben AEAD-Schlüssel ab.
Ein Aufruf trägt im Header `X-Ha-Auth` ein versiegeltes, zeitgestempeltes Token (Knoten-ID
und eigene Adresse, verschlüsselt mit ChaCha20-Poly1305); dass es sich öffnen lässt, ist
zugleich der Authentizitätsbeweis — der Schlüssel reist nie als Token, und ein Stempel
außerhalb eines 60-Sekunden-Fensters wird abgewiesen, was Replays begrenzt. Die
Antworten von `/api/ha/hello`, `/api/ha/snapshot` und `/api/ha/queries` sind ebenso
versiegelt, sodass die Nutzlast — Zertifikatsschlüssel, Passwort-Hashes, TOTP-Secrets —
nie im Klartext über die Leitung geht. Versuche mit falschem Schlüssel werden gebremst,
der Schlüssel lässt sich also nicht in Leitungsgeschwindigkeit erraten. Die Endpunkte
antworten mit **404**, bis die Hochverfügbarkeit aktiv *und* ein Schlüssel gesetzt ist,
auf einer Node, die die Funktion nicht nutzt, existiert die Sync-Fläche also gar
nicht. Eine bestehende Paarung wird bewusst **nicht** verlangt (der Schlüssel ist die
Absicherung), sonst könnten sich zwei frische Knoten nie zum ersten Mal verbinden. Die
Verwaltungs-Endpunkte (aktivieren, Schlüssel setzen, Schlüssel anzeigen, verbinden,
jetzt synchronisieren, Hauptnode festlegen) liegen hinter dem normalen Admin-Login.

**Die Hauptnode wird an zwei Stellen durchgesetzt.** Die Knoten-ID des gewählten Primary
reist in der synchronisierten Konfiguration (`cluster.primaryNodeId`) als eigener Eintrag
mit eigenem Stempel (`primarySetAtMs`), der sich nur bei einer ausdrücklichen Änderung
bewegt (Hauptnode festlegen oder übernehmen, oder das Löschen, wenn die Hauptnode
entfernt wird). Die neueste ausdrückliche Wahl hat auf jedem Knoten Vorrang, ein unabhängiges
Speichern von Einstellungen kann sie also weder verschieben noch löschen. Auf einer
Follower-Node weist der Auth-Guard jeden Schreibzugriff (jede Anfrage außer GET, HEAD und
OPTIONS) mit einem 403 ab, das die Adresse der Hauptnode nennt. Ausgenommen ist nur die
Fläche `/api/ha`, damit du den Cluster von einer Follower-Node aus reparieren oder
übernehmen kannst; Kontoänderungen sind **nicht** ausgenommen, weil die nächste Synchronisierung
den Benutzerbestand des Followers von der Hauptnode ersetzen und sie still rückgängig
machen würde. Das Dashboard spiegelt dieselbe Regel, indem es seine Bearbeiten-Elemente
abschaltet, du siehst also eine Nur-Lese-Ansicht statt Knöpfen, die fehlschlagen würden.
Ein Knoten mit ausgeschalteter Hochverfügbarkeit oder ohne Partner ist immer
beschreibbar, ebenso jeder Knoten, sobald die festgelegte Hauptnode entfernt wurde (ihr
Roster-Eintrag ist ein Tombstone), ein Cluster kann sich also nie an einer Hauptnode
aussperren, die es nicht mehr gibt. Aus demselben Grund wird eine **unbekannte**
Knoten-ID als Hauptnode abgelehnt.

**Die Fern-Verwaltung der Knoten nutzt den versiegelten Peer-Kanal.** Die vier
Node-eigenen Felder und das Ein-Klick-Update werden von der Hauptnode über denselben
schlüssel-authentifizierten ChaCha20-Poly1305-Kanal wie der Snapshot gesetzt – die Nutzlast
(samt dem Backup-Passwort eines Fern-Updates) ist versiegelt, nie im Klartext. Eine Node
schreibt immer nur ihre *eigenen* Identitätsfelder und führt ihr *eigenes* Update aus (das
Backup landet in ihrem eigenen Datenverzeichnis), die Hauptnode fragt also an, statt
hineinzugreifen. Nur der Knoten, der *gerade* die Hauptnode ist, verwaltet einen anderen
Knoten aus der Ferne; ein Follower, der dazu aufgefordert wird, lehnt ab – „Verwaltung von
einer Stelle" gilt also auch für die Verwaltungsaktionen selbst, nicht nur für normale
Änderungen. Der gemeinsame Schlüssel ist ohnehin das Wurzel-Credential des Clusters
(er öffnet jeden Passwort-Hash im Snapshot), diese Endpunkte fügen also kein neues
Vertrauen hinzu.

**Das Cluster-Update ist orchestriert, nicht einfach ausgelöst.** „Cluster
aktualisieren" fährt eine kleine Zustandsmaschine auf der Hauptnode. Sie fixiert eine
Zielversion für den ganzen Lauf, lässt jede Node, die das Update braucht, über ihren
Updater prüfen (`GET /api/ha/update-check`, versiegelt wie jeder Peer-Aufruf; der Updater
antwortet über `/data/update/check.json`) und hält an, bevor etwas angefasst wird, wenn eine
ein Problem meldet. Nodes oder Updater von vor dieser Prüfung überspringen sie einfach.
Dann je Follower der Reihe nach: löst das Update der Node
über den versiegelten Kanal aus (mit der fixierten Version) und pollt dann deren
`/api/ha/hello`, bis es genau diese Version meldet – das passiert erst, wenn der Container
auf dem neuen Image neu erstellt wurde und wieder ausliefert, sodass eine Node, die nur auf
dem *alten* Image neu gestartet ist (oder von ihrem Updater zurückgerollt wurde), nicht
fälschlich als fertig gilt. Erst wenn jeder Follower die Zielversion meldet, aktualisiert
sich die Hauptnode selbst. Beim Warten liest sie zusätzlich den Updater-Bericht, den
der Follower im Hello mitschickt: ein frisches `failed` oder `rolled_back` für die
fixierte Version bricht sofort ab statt erst nach Ablauf der Zeit. Außerdem merkt sie
sich die Version, die jeder Peer bei seinen eigenen Sync-Aufrufen mitsendet
(User-Agent), und die Absenderadresse: ein Follower, der eine Minute lang mit der neuen
Version von einer anderen IP abgleicht, während seine Cluster-Adresse nicht antwortet, gilt als
aktualisiert, mit der Absenderadresse als Hinweis (typisch für macvlan ohne feste IP).
Scheitert ein Follower oder kommt er nicht im Zeitfenster
zurück, bricht der Lauf ab und die Hauptnode bleibt unangetastet – der Cluster steht nie
mit allen Nodes mitten im Update. Der Lauf-Zustand liegt im Speicher der Hauptnode (er
wird beim eigenen Update am Ende zurückgesetzt); deshalb ist das Dashboard beim letzten
Schritt kurz weg – das ist die Hauptnode, die sich selbst neu erstellt.

**Der Read-only-Follower ist eine Bequemlichkeit, keine Sicherheitsgrenze zwischen
Admins.** Die Hauptnode beantwortet „wo wird konfiguriert", nicht „wer darf
konfigurieren". Da Konten und Rollen mitsynchronisiert werden, ist *jedes* Admin-Konto auf
jedem Knoten ein vollwertiger Admin: Das read-only Dashboard eines Followers ist der
alltägliche „hier nicht verwalten"-Hinweis und schützt vor versehentlichen Änderungen,
aber ein auf einem Follower eingeloggter Admin kann jederzeit **Als Hauptnode übernehmen**
drücken, eine bewusste Aktion, und dieser Knoten wird beschreibbar. Behandle einen
Admin-Login daher als clusterweit und voll privilegiert, egal wo er stattfindet; verlass
dich nicht auf „ist ja nur ein Follower", um eine Sitzung einzugrenzen. Die echten
Grenzen sind der Admin-Login selbst und der gemeinsame HA-Schlüssel, nicht das
Hauptnode-Kennzeichen.

**Uhren-Drift ist wichtig.** Last-Writer-Wins und die Peer-Tokens vertrauen den Uhren,
halte also jeden Knoten per NTP synchron. Der Knoten-ID-Tiebreak verhindert Flattern, wenn
zwei Stempel auf genau dieselbe Millisekunde fallen, aber eine stark falsche Uhr kann einer
veralteten Änderung Vorrang geben, der übliche Vorbehalt jedes LWW-Systems. Weichen die
Uhren zweier Knoten um mehr als 60 Sekunden ab, weist der Partner das Token ab, und die
Knotenkarte zeigt einen Uhrzeit-Fehler („clock skew over 60 s between this node and the
peer; check NTP/time sync on both") statt eines Authentifizierungsfehlers.

**Einstellungen mergen als eine Einheit.** Ohne Hauptnode ist das gesamte
Einstellungsobjekt ein einzelner Ledger-Eintrag; werden also *zwei verschiedene*
Einstellungen fast gleichzeitig auf zwei Knoten geändert, verliert der ältere Gesamtstand
beide. Der Modul-Webserver und die Festlegung der Hauptnode reisen als eigene Einträge, ein
unabhängiges Speichern von Einstellungen kann sie also nicht umkippen. Für einen Cluster
im Heim- oder Kleinbüro-Einsatz ist das ein vertretbarer Kompromiss; mit einer Hauptnode
stellt sich die Frage nicht, weil nur die Hauptnode bearbeitet.

## IP-Adresse einer Node ändern

Die IPv4/IPv6-Adressen des Modul-Webservers sind an die Netzwerk-Identität der Node
gebunden. Solange eine Node Teil eines Clusters ist, sind diese Felder in der UI
**schreibgeschützt** und werden von der API ignoriert. Das verhindert versehentliche
Adress-Abweichungen zwischen den Nodes.

### Einzelne Node (kein Cluster)

1. IP im Docker / Host-System ändern.
2. JustDNS UI > Einstellungen: Server IPv4 / IPv6 anpassen.
3. Falls HA aktiviert: Eigene Adresse (Advertised URL) anpassen.

### Im Cluster

1. Auf **jeder** Node: Cluster verlassen (Hochverfügbarkeit > Cluster verlassen).
2. Auf **jeder** Node: IP im Docker / Host-System ändern.
3. Auf **jeder** Node: Einstellungen > Server IPv4 / IPv6 anpassen.
4. Cluster neu aufbauen: Auf der ersten Node HA aktivieren, auf den anderen
   per Seed-URL verbinden.
