# Verschlüsseltes Client-DNS (DoT & DoH)

*Eine englische Fassung dieser Anleitung liegt in [encrypted-dns.md](encrypted-dns.md).*

Standardmäßig reden deine Geräte mit JustDNS **im Klartext** auf Port 53: Wer im
selben Netzwerk sitzt (oder dein Internetanbieter, sobald der Verkehr das Haus
verlässt), kann die abgefragten Namen mitlesen und manipulieren. Mit
**verschlüsseltem Client-DNS** erreichen deine eigenen Geräte JustDNS über einen
verschlüsselten Kanal:

- **DNS-over-TLS (DoT)** auf Port **853** — das, was Android **„Privates DNS“**
  nennt.
- **DNS-over-HTTPS (DoH)** unter **`/dns-query`** (Standard-Port 8443) — das, was
  Browser und viele Betriebssysteme unterstützen.

Verschlüsselt wird dabei nur die Strecke zwischen deinen Geräten und JustDNS. Was
JustDNS mit einer Anfrage macht — Filterung, deine Geräte- und Gruppenregeln,
Cache, die Upstream-Anfrage — ist genau dasselbe wie bei einer Klartext-Anfrage
auf Port 53. Die Strecke zu den *Upstream*-Servern ist eine eigene Einstellung
(*Upstream verschlüsseln* in der Gruppe *JustDNS → Upstream-Server*; die
mitgelieferten Vorgaben DNS4EU und Quad9 nutzen DoT); dies verschlüsselt zusätzlich
die *Client*-Seite.

Zu finden unter **Einstellungen → Verschlüsselung** (dazu oben auf der
Einstellungsseite den **Expertenmodus** einschalten), in der Gruppe *Deine Geräte
→ JustDNS*. Beide Endpunkte sind **aus**, bis du sie einschaltest.

## Einrichten

1. **Hostnamen wählen.** Trage den Namen ein, unter dem deine Geräte JustDNS
   erreichen, etwa `dns.fritz.box` oder `dns.home`. Dieser Name steht im
   Zertifikat und muss exakt der Name sein, den die Geräte ansprechen. Ohne
   Hostnamen lassen sich DoT und DoH nicht einschalten.
2. **Hostnamen auf JustDNS zeigen lassen** — im Netzwerk. Trag den Namen am besten
   **im Router** ein (lokaler Hostnamen-Eintrag), nicht in JustDNS selbst. Ein
   [DNS-Rewrite](rewrites.de.md) in JustDNS tut es zwar auch, hat aber einen Haken:
   Ein Gerät muss den Namen auflösen, **bevor** es verschlüsselt verbinden kann, und
   fragt dafür seinen bisherigen Klartext-Resolver. Beantwortet JustDNS den Namen
   selbst, hängt der verschlüsselte Zugang an der unverschlüsselten Auflösung durch
   dieselbe Instanz. Im Router liegt der Eintrag unabhängig davon.
3. **Je Endpunkt ein Zertifikat wählen** (siehe unten). Ein geänderter Hostname
   stellt ein vorhandenes Zertifikat nicht neu aus: Erzeuge auf der Seite
   Zertifikate eines für den neuen Namen. Bei einem aus der JustDNS-CA die CA als
   **CA als .crt** oder **CA als .pem** laden und auf jedem Gerät installieren.
4. **DoT und/oder DoH einschalten.** Die Endpunkte starten sofort — ohne Neustart.
5. **Geräte auf den Endpunkt zeigen lassen**, wie unter *Endpunkte zum Einrichten*
   angezeigt.

## Nachsehen, wer verschlüsselt fragt

Im [Protokoll](query-log.de.md) trägt jede Zeile den Transport, über den die Anfrage
hereinkam: ein Tag **DoT** oder **DoH**, unverschlüsselte Anfragen über Port 53 bleiben
ohne Tag. In der Filterleiste grenzt **Transport** darauf ein, auch auf mehrere
Transporte gleichzeitig. So siehst du, welches Gerät schon verschlüsselt fragt und welches
noch nicht.

## Das Zertifikat

Eine verschlüsselte Verbindung braucht ein Zertifikat, dem das Gerät vertraut. DoT
und DoH haben je ein **Zertifikats-Dropdown** (*Zertifikat für DoT* / *Zertifikat
für DoH*): wähle einen Eintrag aus dem [Zertifikatsspeicher](certificates.de.md) oder
*Standard (automatisch erzeugt)* für den Speicher-Standard. Du kannst beide auf dasselbe Zertifikat
zeigen lassen oder jedem ein eigenes geben.

Die Zertifikate selbst werden auf der Seite **Zertifikate** (System → Zertifikate)
erstellt und verwaltet. Dort **erzeugst** du eines aus der JustDNS-CA oder **lädst**
dein eigenes **hoch**, gibst ihm einen Namen, **erneuerst** es bei Fälligkeit an Ort
und Stelle und **lädst die JustDNS-CA** herunter, um sie auf deinen
Geräten zu installieren. Eine frische Installation hat bereits ein Zertifikat
aus der JustDNS-CA namens **Standard**, das beide Endpunkte nutzen, bis du etwas anderes
wählst. Es wird beim ersten Start für den dann gesetzten Hostnamen ausgestellt; bei einer
neuen Installation ist der meist leer (das Zertifikat gilt dann nur für
`localhost`), erzeuge also ein Zertifikat für deinen Hostnamen, sobald du ihn
eingetragen hast. Den vollen Ablauf beschreibt die
[Zertifikate-Anleitung](certificates.de.md).

Ein Zertifikat hier zu wählen speichert nur deine **Auswahl**; auf dieser Seite wird
nichts hochgeladen, und ein auf der Zertifikate-Seite erneuertes Zertifikat wird
live ausgeliefert, ohne diesen Bildschirm anzufassen.

## Ein Gerät auf JustDNS zeigen lassen

Die Seite zeigt die beiden fertigen Endpunkt-Adressen — kopiere sie mit
**Kopieren**:

- **DoT** — `dein-hostname:853`
- **DoH** — `https://dein-hostname:8443/dns-query`

**Android (Privates DNS):** Einstellungen → Netzwerk & Internet → Privates DNS →
*Hostname des privaten DNS-Anbieters* → deinen Hostnamen eintragen. Android nutzt
DoT auf 853. Bei einem Zertifikat aus der JustDNS-CA zuerst die CA installieren (unten).

**Ein Browser (Firefox, Chrome):** in der Einstellung für sicheres DNS / DoH einen
benutzerdefinierten Anbieter wählen und die DoH-URL einfügen.

**iOS / iPadOS:** iOS hat keinen Schalter „Privates DNS“. Nutze **Profil laden
(.mobileconfig)** unter *Endpunkte zum Einrichten* (dafür muss der Hostname gesetzt
sein) und installiere das Profil über Einstellungen → Allgemein → VPN &
Geräteverwaltung. Das Profil zeigt das Gerät auf den DoT-Endpunkt. Es ist nicht
signiert, daher zeigt iOS bei der Installation einmalig den Hinweis „nicht
überprüft“. Mit einem öffentlich vertrauenswürdigen Zertifikat ist keine
CA-Installation nötig; bei einem aus der JustDNS-CA zuerst der CA vertrauen.

**Systemweites DoH (Windows 11, macOS):** akzeptieren eine DoH-URL in den
Netzwerkeinstellungen oder über ein Konfigurationsprofil. Bei einem Zertifikat aus der
JustDNS-CA muss das System zuerst der CA vertrauen.

**Mit zwei Nodes ([Hochverfügbarkeit](high-availability.de.md)).** Firefox und Chrome
nehmen genau **eine** DoH-URL und weichen nicht auf eine zweite aus: Ist diese Node weg,
scheitert der Browser oder fällt je nach Einstellung auf den System-Resolver zurück.
Für echtes Ausweichen DoH lieber systemweit einrichten. Unter Windows 11 beide
Node-IPs als DNS-Server eintragen (Einstellungen → Netzwerk und Internet → dein
Adapter → DNS-Serverzuweisung → Bearbeiten) und **jeder** IP ihre eigene DoH-Vorlage
geben, etwa `https://dns1.home.example:8443/dns-query` und
`https://dns2.home.example:8443/dns-query`. Windows wechselt dann auf den zweiten
Server, wenn der erste nicht antwortet. Jede Node braucht dafür ihren eigenen
Hostnamen und ein Zertifikat, das ihn abdeckt.

**Nicht hinter einen Reverse Proxy.** Geräte direkt auf JustDNS an Port 8443 zeigen
lassen, nicht über Nginx Proxy Manager, Traefik, Caddy oder Ähnliches. JustDNS beendet
TLS selbst und vertraut bei DoH nie `X-Forwarded-For`. Hinter einem Proxy käme jede
Anfrage von dessen Adresse: Geräte- und Gruppenregeln griffen nicht mehr, und im
Protokoll stünde der Proxy statt des Geräts. Für ein vertrauenswürdiges Zertifikat
stattdessen [JustACME](justacme.de.md) oder ein Zertifikat von der Seite
[Zertifikate](certificates.de.md) nehmen.

## DoH ganz ohne Namensauflösung

DoT verlangt immer einen Hostnamen: Android nimmt im Feld *Privates DNS* keine
IP-Adresse an, und das Protokoll kennt keine Bootstrap-Adresse. Ein Gerät muss den
Namen also einmal unverschlüsselt auflösen, bevor es verschlüsselt verbinden kann.

Bei **DoH** lässt sich das umgehen. Auf der Seite [Zertifikate](certificates.de.md)
kannst du neben Namen auch **IP-Adressen** in ein Zertifikat eintragen. Erzeuge eines
mit der LAN-Adresse von JustDNS, wähle es als Zertifikat für DoH, und der Endpunkt
funktioniert direkt über die IP:

```
https://192.168.20.2:8443/dns-query
```

Damit entfällt jede Namensauflösung und damit jede Abhängigkeit von Port 53. Firefox
und Chrome nehmen so eine URL an. Die JustDNS-CA muss weiterhin auf dem Gerät
installiert sein.

Wechselt die IP von JustDNS, gilt das Zertifikat nicht mehr: Vergib der Instanz eine
feste Adresse, bevor du diesen Weg nimmst.

---

## Für die technisch Neugierigen

**Was die Endpunkte sind.** DoT ist schlicht DNS-over-TCP in TLS: JustDNS nutzt
seinen längenframten TCP-DNS-Handler über den entschlüsselten Stream wieder. DoH
ist RFC 8484 — ein einzelner `GET`/`POST /dns-query`-Endpunkt mit
`application/dns-message`, über HTTP/1.1 oder HTTP/2. Beide terminieren TLS in
JustDNS selbst; es gibt keinen Reverse-Proxy, also ist die **vom Policy-Modul
gesehene Client-IP die echte Geräteadresse** — Geräte- und Gruppenregeln greifen
unverändert. DoH-Antworten tragen ein `Cache-Control: max-age` gleich der
kleinsten Record-TTL der Antwort. Ein `GET` trägt die Anfrage base64url-kodiert im
Parameter `dns`; ein `POST`-Body ist auf 65.535 Byte begrenzt, ein größerer wird
abgewiesen, bevor er vollständig gelesen ist.

**Grenzen und Timeouts.** Jeder Listener (DoT, DoH und einfaches TCP auf 53) nimmt
höchstens **512** offene Verbindungen gleichzeitig an. Ein TLS-Handshake muss in
**5 s** fertig sein, DoH-Anfrage-Header müssen in **10 s** ankommen, und eine
Verbindung ohne Lese- oder Schreibfortschritt wird nach **15 s** geschlossen. HTTP/2
erlaubt 64 gleichzeitige Streams je Verbindung. Ein Fehler auf einer Verbindung hält
den Listener nie an. Hinter den Endpunkten hat jede Upstream-Anfrage **2 s** und eine
ganze Auflösung über alle versuchten Upstream-Server **4 s**; danach bekommt das Gerät
**SERVFAIL** statt einer hängenden Anfrage.

**Ports.** DoT lauscht standardmäßig auf `0.0.0.0:853`, DoH auf `0.0.0.0:8443`
(überschreibbar mit `JUSTDNS_DOT_LISTEN` / `JUSTDNS_DOH_LISTEN`). Das Container-Image
exponiert beide; dein Deployment mappt sie (`-p 853:853/tcp -p 8443:8443/tcp`).
Port 443 ist oft von anderen Diensten belegt, deshalb liegt DoH auf 8443; lege es
nur dann hinter dein eigenes 443, wenn dort nichts anderes gebraucht wird.

**Wo das Zertifikat liegt.** Zertifikate liegen im
[Zertifikatsspeicher](certificates.de.md) unter `JUSTDNS_CERTS_DIR` (`/data/certs`
im Image), ein Unterverzeichnis je Zertifikat. DoT und DoH speichern nur die **Id**
des ausgelieferten (`dotCertId` / `dohCertId`); eine leere Id meint den
Speicher-Standard. Weil `/data` das persistente Volume ist, **übersteht der Speicher
Image-Updates und Neustarts** — ein Fingerabdruck bleibt über Upgrades gleich, du
installierst die CA also nur einmal. Schlüssel liegen **nicht** in einer
[Konfigurations-Backup](backup.de.md) (ein Backup enthält die An/Aus-Schalter,
den Hostnamen und die Auswahlen, nicht die private Identität des Servers); nach dem
Einspielen auf einer frischen Maschine die Zertifikate auf der Zertifikate-Seite neu
erzeugen oder erneut hochladen. In einem [Cluster](high-availability.de.md) werden die
Zertifikate selbst zwischen den Nodes synchronisiert, jede Node behält aber ihren
eigenen Hostnamen und ihre eigene DoT/DoH-Auswahl.

**Die JustDNS-CA installieren.** Lade sie zuerst oben auf der
[Zertifikate-Seite](certificates.de.md) herunter, als `.crt` oder als `.pem`. Es ist
dieselbe CA für den ganzen Cluster, auch dort, wo JustPort oder JustHome sie zeigen.
Dann:

- **Windows:** die Datei doppelklicken → *Zertifikat installieren* →
  *Lokaler Computer* → *Alle Zertifikate in folgendem Speicher ablegen* →
  **Vertrauenswürdige Stammzertifizierungsstellen**.
- **macOS:** in der **Schlüsselbundverwaltung** (System-Schlüsselbund) öffnen, dann
  auf *Immer vertrauen* stellen.
- **iOS/iPadOS:** die Datei als Profil installieren (Einstellungen → Allgemein →
  VPN & Geräteverwaltung), dann unter **Allgemein → Info → Zertifikatsvertrauen**
  aktivieren.
- **Android:** Einstellungen → Sicherheit → *Verschlüsselung & Anmeldedaten* →
  *Zertifikat installieren* → **CA-Zertifikat**. Modernes Android vertraut
  nutzerinstallierten CAs für den System-Resolver (Privates DNS) — für Privates
  DNS reicht das, auch wenn Apps ihnen nicht zwangsläufig vertrauen.
- **Linux:** nach `/usr/local/share/ca-certificates/justdns-ca.crt` kopieren und
  `update-ca-certificates` ausführen.

**Von der Kommandozeile prüfen.**

```bash
# DoT
kdig +tls @dein-hostname -p 853 example.com
# DoH (eine Wire-Format-Anfrage per POST)
curl --http2 -H 'content-type: application/dns-message' \
  --data-binary @query.bin https://dein-hostname:8443/dns-query | xxd
```

**DDR-Schutz (RFC 9462).** Manche Clients (z.B. iOS) fragen beim WLAN-Beitritt
`_dns.resolver.arpa` per SVCB ab, um automatisch auf verschluesseltes DNS
umzusteigen (Discovery of Designated Resolvers). JustDNS faengt diese Anfragen
ab und beantwortet sie lokal mit einer leeren Antwort (NODATA). Ohne diesen
Schutz wuerde der Upstream seine eigenen DoT/DoH-Adressen zurueckgeben und der
Client wuerde JustDNS umgehen.

**Sicherheitshinweise.** Der private Schlüssel wird nur für den Eigentümer lesbar
geschrieben (`0600`). Ein hochgeladenes Zertifikat/Schlüssel-Paar wird vor der
Übernahme geprüft, und eine Erneuerung wird zuerst in temporäre Dateien geschrieben
und dann an ihren Platz umbenannt. Weil JustDNS TLS terminiert, vertraut es für die Client-IP nie
einem `X-Forwarded-For`-Header, sondern nimmt die echte TLS-Peer-Adresse.
