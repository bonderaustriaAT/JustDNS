# Zertifikate

*Eine englische Fassung dieser Anleitung findest du in [certificates.md](certificates.md).*

Mehrere JustDNS-Funktionen liefern TLS aus: die verschlüsselten Client-Endpunkte
[DoT und DoH](encrypted-dns.de.md) und die HTTPS-Seite des
Modul-Webservers. Statt dass jede ihr eigenes Zertifikat mitträgt,
hält JustDNS einen zentralen **Zertifikatsspeicher** — einen benannten Katalog, den
du an einer Stelle verwaltest und dann überall dort **auswählst**, wo ein
Zertifikat gebraucht wird, ohne erneuten Upload.

Du findest ihn unter **System → Zertifikate** (nur Admins).

JustDNS stellt ein Zertifikat aus der eigenen JustDNS-CA aus, speichert eines, das du anderswo
bezogen hast, oder holt mit dem Modul [JustACME](justacme.de.md) echte Zertifikate von
Let's Encrypt oder ZeroSSL und erneuert sie selbst.

## Was ein gespeichertes Zertifikat ist

Jeder Eintrag hat einen **Namen**, den du vergibst, einen **Typ** und die aus dem
Zertifikat selbst gelesenen Fakten — Betreff, die Namen, für die es gilt, das
Ablaufdatum (*Gültig bis*, mit dem Abzeichen *läuft bald ab* in den letzten 30 Tagen
und *abgelaufen* danach) und einen SHA-256-Fingerabdruck. Die Spalte **Genutzt von**
zeigt, welche Funktionen es gerade auswählen (DoT, DoH, den Modul-Webserver oder das
Dashboard über HTTPS, solange sie eingeschaltet sind, dazu JustACME, solange es das
Zertifikat verwaltet), damit du auf einen Blick siehst, was eine Änderung beträfe.

Drei Typen:

- **JustDNS-CA**: JustDNS hat es selbst aus der JustDNS-CA ausgestellt, der einen
  Zertifizierungsstelle des Clusters. Es gibt sie genau einmal je Instanz; wo
  JustPort oder JustHome sie zeigen, ist es dieselbe, erkennbar am Fingerabdruck.
  Lade diese CA einmal herunter und installiere sie auf
  jedem Gerät, das der Verbindung vertrauen soll (die Schritte je Plattform stehen in
  der [Anleitung zum verschlüsselten DNS](encrypted-dns.de.md)). Wie die
  JustPort-Zertifikate gilt es so lange, wie es öffentlich maximal erlaubt ist (jetzt
  200 Tage, ab 2027-03-15 100 Tage, ab 2029-03-15 47 Tage). JustDNS erneuert es
  selbst, wenn noch ein Drittel der Laufzeit übrig ist, und behält Name, Id,
  Hostnamen und IP-Adressen, sodass DoT, DoH und der Modul-Webserver das neue Zertifikat
  ohne Neustart übernehmen. Ausstellen und Erneuern passiert auf der Hauptnode, die
  anderen Nodes erhalten die Zertifikate über die Cluster-Synchronisation.
- **Hochgeladen** — eine Zertifikatskette und ein privater Schlüssel, die du
  bereitstellst, etwa von einer internen Firmen-CA oder über einen externen
  ACME-Client bezogen. Geräte, die dieser Ausstellerin bereits vertrauen, brauchen
  keine weitere Einrichtung.
- **JustACME**: von [JustACME](justacme.de.md) bei Let's Encrypt oder ZeroSSL geholt
  und von dort aus erneuert. Jeder Browser und jedes Gerät vertraut ihm ohne
  Einrichtung.

Eine frische Installation startet mit einem einzigen Zertifikat namens
**Standard**, beim ersten Start aus der JustDNS-CA ausgestellt (oder aus der Zeit vor
dem Speicher migriert, siehe unten); DoT und DoH zeigen darauf, bis du etwas anderes
wählst. Beim allerersten Start gibt es die JustDNS-CA noch nicht, das Zertifikat
Standard hat dann kurz eine eigene CA; auf dem Hauptnode wird es innerhalb von etwa
einer Minute aus der JustDNS-CA neu ausgestellt. Es
wird für den Encrypted-DNS-Hostnamen erzeugt, der in diesem Moment gesetzt ist; bei
einer neuen Installation ist der meist noch leer, dann gilt es nur für `localhost`.
Hast du deinen Hostnamen eingetragen, **erzeuge** ein neues Zertifikat dafür und
wähle es für DoT und DoH aus.

## Zertifikat hinzufügen

Gib unter **Zertifikat hinzufügen** einen Namen ein, dann entweder:

- **Erzeugen**: ein neues Zertifikat aus der JustDNS-CA ausstellen. Lass den
  Hostnamen leer, um deinen Encrypted-DNS-Hostnamen zu verwenden, oder setze einen
  eigenen. Neben Namen kannst du IP-Adressen eintragen. JustDNS erstellt das
  Zertifikat für dich.
- **Hochladen** — eine Zertifikatskette und ihren privaten Schlüssel einfügen
  (beide PEM). Das Paar wird vor dem Speichern geprüft; passt es nicht zusammen,
  wird es mit klarer Meldung abgelehnt.

Das neue Zertifikat erscheint sofort im Katalog und ist in jedem Zertifikats-
Dropdown der Funktionen auswählbar.

## Zertifikat erneuern

Ein Zertifikat wird mit **Erneuern** **an Ort und Stelle** ersetzt: Lade eine
frische Kette samt Schlüssel hoch, und sind sie aktuell gültig, übernehmen sie
denselben Eintrag — gleicher Name, gleiche Id, sodass **jede Funktion, die es
bereits ausgewählt hatte, weiterarbeitet**, ohne dass du ihre Einstellungen
anfasst. Der Ersatz wird zuerst geprüft: Ein abgelaufener oder noch nicht gültiger
Upload wird verweigert, und das alte Zertifikat bleibt. So rotierst du ein
hochgeladenes Zertifikat vor dem Ablauf oder tauschst später ein JustDNS-CA-Zertifikat
gegen ein echtes. Beim Erneuern eines JustDNS-CA-Eintrags per Upload wird seine
`ca.pem` entfernt, weil die neue Kette ihre eigene Ausstellerin mitbringt; *CA herunterladen*
verschwindet dann für ihn.

## Zertifikat löschen

**Löschen** entfernt ein Zertifikat endgültig aus dem Speicher. Ein Zertifikat, das
eine Funktion noch auswählt, **lässt sich nicht löschen**: Weise DoT, DoH, die
Modul-Webserver und das Dashboard über HTTPS zuerst einem anderen Zertifikat zu, dann löschen. Das gilt auch für den
Speicher-Standard, auf den eine leere Auswahl zurückfällt. Ein Zertifikat, das
JustACME verwaltet, entfernst du auf der Seite JustACME. Der Speicher behält
immer mindestens ein Zertifikat.
Ein JustACME-Zertifikat ohne Eintrag dort widerruft **Löschen** zuerst bei der CA, die es
ausgestellt hat. Ist die CA nicht erreichbar, bietet der Dialog **Ohne Widerruf löschen** an.
Ein Zertifikat, das mit einem [DNS-Rewrite](rewrites.de.md#zertifikat-verknüpfen) oder
einem JustZone-Eintrag verknüpft ist, lässt sich ebenfalls nicht löschen; die Spalte
**Genutzt von** zeigt dann Rewrite oder JustZone.

## Dashboard über HTTPS

Unten auf der Seite steuert die Karte **Dashboard über HTTPS** den eigenen
HTTPS-Port für das Dashboard, Standard `9443` (`JUSTDNS_WEB_HTTPS_LISTEN`). Wähle
dazu ein Zertifikat aus dem Speicher; ohne eigene Wahl steht dort der Speicher-Standard. Der Port startet
wenige Sekunden nach dem Einschalten, die Karte zeigt dann *Läuft auf Port 9443* und
einen Knopf zum Öffnen. Ein erneuertes Zertifikat übernimmt der Port von selbst.

**Neuinstallationen** starten mit HTTPS und der HTTP-Umleitung bereits aktiv, das
Dashboard wird also sofort über HTTPS mit dem selbstsignierten Standard-Zertifikat
ausgeliefert. Beim ersten Aufruf zeigt der Browser eine Zertifikatswarnung; einmal
akzeptieren, oder das Zertifikat durch ein vertrauenswürdiges ersetzen (hochgeladen oder
per [JustACME](justacme.de.md)), dann verschwindet die Warnung.

**Bestehende Installationen**, die vor diesem Standard eingerichtet wurden, behalten
ihre aktuelle Einstellung. Zum Umstellen die Zertifikate-Seite öffnen, ein Zertifikat
fürs Dashboard wählen und HTTPS einschalten, dann die Umleitung aktivieren.

Der normale HTTP-Port `8080` bleibt immer offen, damit du dich nie aussperrst. Mit
**HTTP auf HTTPS umleiten** springen Seitenaufrufe über HTTP auf den HTTPS-Port. Die
API, Prometheus und die Synchronisierung zwischen den Nodes bleiben auf HTTP, die Umleitung
greift nur, solange der HTTPS-Port wirklich läuft. Zum Einschalten der Umleitung öffnest
du das Dashboard zuerst über HTTPS, so ist sicher, dass der Port erreichbar ist. Die
Umleitung ist vorübergehend und wird nicht zwischengespeichert, Ausschalten wirkt also
sofort. Hinter einem Reverse Proxy, der `X-Forwarded-Proto: https` schickt, wird nichts
umgeleitet.

Nach einer Anmeldung über HTTPS ist das Sitzungs-Cookie als *Secure* markiert und geht
nie über reines HTTP; am HTTP-Port meldest du dich dann neu an.

Im HA-Cluster gilt die Einstellung für alle Nodes: Du stellst sie auf der Hauptnode ein,
die Follower übernehmen HTTPS, Zertifikat und Umleitung per Abgleich. Das gewählte
Zertifikat kommt über den Zertifikatsspeicher auf jede Node. Die Umleitung greift auf
einer Node erst, wenn ihr Dashboard dort einmal über HTTPS geöffnet wurde. So sperrt sie
niemanden aus, auch wenn Port 9443 auf einem Follower nicht veröffentlicht ist (siehe
unten). Ältere Nodes behalten ihre eigene Einstellung, bis sie aktualisiert sind.

**Hinter einem eigenen Reverse-Proxy** leitest du im Proxy auf Port `8080` dieser Node
weiter (HTTP) oder auf `9443` (HTTPS mit dem Zertifikat dieser Node). Nicht auf 80 oder
443, dort liegt der [Modul-Webserver](settings.de.md) für JustHome und JustPort. Schickt
der Proxy `X-Forwarded-Proto: https` mit, leitet JustDNS nicht noch einmal um. Die
Ersteinrichtung wird durch einen Proxy abgelehnt, bis `JUSTDNS_TRUST_PROXY_SETUP=true`
gesetzt ist.

**Der Port muss veröffentlicht sein.** *Läuft auf Port 9443* meint den Listener im
Container; ob der Port von außen erreichbar ist, kann JustDNS nicht sehen. Solange noch keine
Anfrage über HTTPS angekommen ist, sagt die Seite das ausdrücklich: dann fehlt fast
immer der veröffentlichte Port. Bei Compose
gehört `"9443:9443/tcp"` unter `ports`, beim Einzelcontainer `-p 9443:9443/tcp`; ein
laufender Container lässt sich nicht nachträglich um einen Port erweitern, er muss neu
angelegt werden. Ein Neustart reicht dafür nicht, weder der des Containers noch der des
Servers: Docker übernimmt die Ports nur beim Anlegen, erst `docker compose up -d` legt
den Container neu an. Wer über das Dashboard aktualisiert, bekommt den Port beim nächsten
Update von selbst dazu; das Sidecar legt den Container dafür auch im Leerlauf einmal
neu an, sobald der Port auf dem Host frei ist, und trägt ihn bei Compose zusätzlich in
die Override-Datei ein, sofern er in der Compose-Datei noch nicht steht. Mehr dazu unter
[Updates](updates.de.md).

## CA herunterladen

Oben auf der Seite steht die JustDNS-CA selbst, mit Laufzeit und Fingerabdruck.
**CA als .crt** und **CA als .pem** laden dieselbe Wurzel in den beiden gebräuchlichen
Formaten: `.crt` ist die Form, die Windows und Android beim Doppelklick erwarten,
`.pem` die, die Linux und viele Programme lesen. Dieselben beiden Knöpfe stehen bei
jedem erzeugten Zertifikat und auf den Seiten JustPort und JustHome, überall mit
derselben Wurzel. Eine installierte CA deckt
alle diese Zertifikate und die `.justdns`-Namen ab. Installiere sie als
vertrauenswürdige Stelle auf jedem Gerät, das ohne Warnung verbinden soll, und nur
auf deinen eigenen Geräten: Die CA ist nicht mehr auf bestimmte Namen beschränkt,
wer ihren Schlüssel bekommt, könnte also Zertifikate für beliebige Seiten erzeugen,
denen deine Geräte vertrauen. Schütze das Volume `/data` und Kopien davon. Ein
hochgeladenes Zertifikat hat keine JustDNS-CA, die Knöpfe erscheinen dort also nicht,
diese Geräte vertrauen ihm über die von dir hochgeladene Ausstellerin. Welche CA ein
Zertifikat ausgestellt hat, steht als Fingerabdruck in seiner Zeile.

Aktualisierst du von einer Version mit einer auf `.justdns` beschränkten CA, ersetzt
JustDNS sie einmalig auf der Hauptnode durch eine neue JustDNS-CA (Eintrag im
Journal) und stellt alle JustDNS-CA-Zertifikate daraus neu aus. Installiere die neue
CA einmal auf deinen Geräten; bis dahin zeigen JustPort-Kurznamen sowie DoT, DoH und
der Modul-Webserver mit erzeugten Zertifikaten eine Warnung. Hochgeladene und
JustACME-Zertifikate bleiben unberührt.

---

## Für die technisch Neugierigen

**Wo es liegt.** Der Speicher ist ein Verzeichnis, `JUSTDNS_CERTS_DIR`
(`/data/certs` im Image), mit einem Unterverzeichnis je Zertifikat, benannt nach
seiner stabilen Id. Jedes enthält `cert.pem` (Leaf + Kette), `key.pem` (den
privaten Schlüssel, Modus `0600`) und `meta.json` (Name, Typ und Erstellzeit); ein
JustDNS-CA-Eintrag hält zusätzlich `ca.pem`, das CA-Zertifikat (der CA-Schlüssel
bleibt beim Cluster in `local-ca` und wird nicht je Zertifikat gespeichert). Weil `/data` das
persistente Volume ist, **übersteht der Speicher Image-Updates und Neustarts**, ein
Fingerabdruck bleibt über Upgrades gleich und die CA wird einmal installiert. Eine
Erneuerung oder ein synchronisiertes Update schreibt jede Datei zuerst unter einem
temporären Namen und benennt sie dann an ihren Platz um (Schlüssel zuerst), sodass
ein Leser nie eine halb geschriebene Datei sieht.

**Migration.** Ist der Speicher beim Start leer, wird vorhandenes
Einzel-Zertifikat-Material im alten `JUSTDNS_TLS_DIR` (`/data/tls`) als Eintrag
**Standard** importiert (stabile Id `standard`), und DoT/DoH liefern es weiter aus.
Nichts geht verloren, und die CA muss nicht neu installiert werden.

**Gültigkeitsprüfung.** Ablauf, Betreff und SANs werden mit `x509-parser` aus dem
DER gelesen. Eine Erneuerung verweigert ein Zertifikat, dessen `notBefore` in der
Zukunft oder dessen `notAfter` in der Vergangenheit liegt, damit eine aktive
Funktion nie auf ein Zertifikat umgeschaltet wird, das keinen Handshake
abschließen kann.

**Hot-Swap.** Jede Funktion liest ihre TLS-Konfiguration je Verbindung aus einem
geteilten Slot (`ArcSwap<ServerConfig>`). Ein anderes Zertifikat zu wählen — oder
eines an Ort und Stelle zu erneuern — baut diese Konfiguration neu und tauscht sie
atomar; **kein Listener wird neu gebunden und keine Verbindung abgerissen.**

**Auswahl und Draht.** Eine Funktion speichert die gewählte **Id**, nicht das
Material. DoT und DoH halten ihre in den Encrypted-DNS-Einstellungen (`dotCertId` /
`dohCertId`), der Modul-Webserver hält `certId`. Eine leere / fehlende Auswahl bedeutet
„Speicher-Standard", sodass eine Funktion immer ein Zertifikat hat, selbst wenn das
benannte gelöscht wurde.

**Hochverfügbarkeit.** Der **Zertifikatsspeicher wird clusterweit geteilt**
([Cluster](high-availability.de.md)): Ein Zertifikat, das du auf einem Knoten
anlegst, hochlädst oder erneuerst, wird auf jeden anderen Knoten übertragen —
**inklusive privatem Schlüssel** —, sodass eine Speicher-Id überall dasselbe
Zertifikat meint. (Das Schlüsselmaterial reist nur über den eigenen,
authentifizierten Cluster-Sync, nie zu einem Client.) Weil die Ids übereinstimmen,
ist auch die Zertifikatsauswahl des **Modul-Webservers** geteilt. Die **DoT/DoH**-Auswahl
bleibt dagegen **knotenlokal**: Jeder Knoten antwortet unter seinem eigenen
Hostnamen und wählt daher das auf *seinen* Namen ausgestellte Zertifikat. Löscht du
ein Zertifikat auf einem Knoten, verschwindet es bei der nächsten Synchronisierung clusterweit.

**Private Schlüssel und Backups.** Schlüssel werden nur für den Eigentümer
lesbar geschrieben (`0600`) und sind **nicht** in einer
[Konfigurations-Backup](backup.de.md) enthalten — ein Backup trägt die
Auswahlen, nicht die private Identität des Servers. Nach dem Wiederherstellen auf
einer frischen Maschine die Zertifikate neu erzeugen oder hochladen.
