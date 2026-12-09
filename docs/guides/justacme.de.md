# JustACME

*Eine englische Fassung dieser Anleitung liegt in [justacme.md](justacme.md).*

JustACME holt echte Zertifikate von **Let's Encrypt** oder **ZeroSSL** und erneuert sie selbst.
Die Prüfung läuft über **DNS-01**: JustACME setzt über die API deines DNS-Anbieters kurz einen
TXT-Eintrag unter `_acme-challenge.<name>`, die CA liest ihn, danach räumt JustACME ihn wieder
weg. Dafür muss JustDNS nicht aus dem Internet erreichbar sein, und auch Wildcards wie
`*.home.example.com` funktionieren.

Die geholten Zertifikate landen im [Zertifikatsspeicher](certificates.de.md). Dort wählst du sie
wie jedes andere Zertifikat für DoT, DoH, den Modul-Webserver oder das Dashboard über HTTPS aus.

## Einschalten

Schalte das Modul unter **Module → Übersicht** auf der Karte **JustACME** ein. Danach
erscheint die Seite **JustACME** unter **System** neben **Zertifikate**. Nur Admins sehen und
ändern sie. Solange das Modul aus ist, wird nichts bestellt oder erneuert.

## DNS-Anbieter

Lege zuerst unter **DNS-Anbieter anlegen** den Zugang zu deinem DNS an:

| Anbieter | Was du brauchst |
|---|---|
| **Cloudflare** | API-Token mit dem Recht *Zone.DNS bearbeiten* für die Zone |
| **deSEC** | Token aus dem deSEC-Konto |
| **Hetzner** | API-Token aus der Hetzner Console, Projekt mit der DNS-Zone, Lesen und Schreiben |
| **RFC 2136** | DNS-Server, Zone, TSIG-Schlüsselname, Algorithmus und TSIG-Schlüssel (Base64), etwa für BIND, Knot oder PowerDNS |

Bei Cloudflare, deSEC und Hetzner findet JustACME die Zone selbst, bei RFC 2136 nimmt es
die Zone, die du einträgst. Mit **Testen** prüfst du für einen Namen, ob der Anbieter die
passende Zone findet; dabei wird nichts geändert. Token und Schlüssel liegen verschlüsselt auf
der Node und werden im Dashboard nie wieder angezeigt. Beim Bearbeiten bleibt ein leeres Feld
beim gespeicherten Wert. Einen Anbieter, den noch ein Zertifikat nutzt, kannst du nicht löschen.

## Schritt für Schritt

Dieselben Schritte stehen auch direkt im Dashboard: Im Dialog **DNS-Anbieter anlegen** klappt
**So richtest du … ein** die Anleitung für den gewählten Anbieter auf, unter **Konto** die für
ZeroSSL.

### Cloudflare

1. Unter dash.cloudflare.com anmelden und oben rechts über das Profil **API Tokens** öffnen.
2. **Create Token** klicken und die Vorlage **Edit zone DNS** wählen. Sie gibt das Recht
   *Zone · DNS · Edit*.
3. Bei **Zone Resources** *Include*, *Specific zone* und deine Domain wählen. So darf der Token
   nur diese eine Zone ändern.
4. **Continue to summary** und **Create Token** klicken. Den Token sofort kopieren, Cloudflare
   zeigt ihn nur einmal.
5. In JustDNS **Cloudflare** wählen, einen Namen vergeben, den Token beim Feld **API-Token**
   einfügen und speichern.

### deSEC

1. Unter desec.io anmelden und **Token Management** öffnen.
2. Mit **+** einen neuen Token anlegen, als Namen etwa *JustDNS*.
3. Den Token sofort kopieren, deSEC zeigt ihn nur einmal.
4. In JustDNS **deSEC** wählen, einen Namen vergeben, den Token einfügen und speichern. deSEC
   verlangt eine TTL von mindestens einer Stunde, das Ausstellen dauert daher etwas länger.

### Hetzner

1. Unter console.hetzner.com anmelden und das Projekt öffnen, in dem deine DNS-Zone liegt.
   Zonen aus der alten DNS Console vorher in die Hetzner Console umziehen.
2. Links **Security** öffnen, dann den Reiter **API Tokens** und **Generate API Token**.
3. Eine Beschreibung eingeben und die Rechte **Read & Write** wählen.
4. Den Token sofort kopieren, Hetzner zeigt ihn nur einmal.
5. In JustDNS **Hetzner** wählen, einen Namen vergeben, den Token einfügen und speichern.

### RFC 2136 (am Beispiel BIND)

1. Auf dem DNS-Server einen Schlüssel erzeugen: `tsig-keygen -a hmac-sha256 acme-update`
2. Die Ausgabe in die `named.conf` übernehmen und der Zone Updates für TXT-Einträge mit diesem
   Schlüssel erlauben. Die Zone muss dynamisch beschreibbar sein:

```
key "acme-update" {
    algorithm hmac-sha256;
    secret "…";
};

zone "example.com" {
    type primary;
    file "/var/lib/bind/example.com.zone";
    update-policy { grant acme-update zonesub TXT; };
};
```

3. BIND neu laden, etwa mit `rndc reconfig`.
4. In JustDNS **RFC 2136** wählen und eintragen: **DNS-Server** (IP oder Name, JustDNS spricht
   DNS über TCP Port 53), **Zone**, **Schlüsselname** `acme-update`, **Algorithmus**
   `hmac-sha256` und als **TSIG-Schlüssel** den Wert hinter `secret`.

### Danach

1. Beim Anbieter **Testen** klicken und eine Domain eingeben. JustACME meldet die gefundene Zone.
2. **Zertifikat anlegen**, als CA zuerst **Staging** wählen und speichern. Die Tabelle zeigt die
   Schritte live.
3. Klappt das, das Zertifikat bearbeiten und auf **Let's Encrypt** umstellen. JustACME holt dann
   gleich das echte Zertifikat.
4. Unter **Zertifikate** das neue Zertifikat für DoT, DoH, den Modul-Webserver oder das
   [Dashboard über HTTPS](certificates.de.md#dashboard-über-https) wählen.

### ZeroSSL

1. Unter app.zerossl.com ein Konto anlegen oder anmelden.
2. **Developer** öffnen und bei **EAB Credentials for ACME Clients** auf **Generate** klicken.
3. *EAB KID* und *EAB HMAC Key* in JustDNS unter **Konto** in der Kachel **ZeroSSL** eintragen
   und **Speichern und prüfen** klicken. JustACME legt das Konto sofort bei ZeroSSL an.
4. Steht ZeroSSL auf **Bereit**, beim Zertifikat als CA **ZeroSSL** wählen.

## Zertifikat anlegen

**Zertifikat anlegen** öffnet das Formular:

- **Namen im Zertifikat**: einer oder mehrere, mit Komma getrennt, höchstens 20. Ein `*.` vorne
  holt ein Wildcard-Zertifikat.
- **Name**: wie das Zertifikat im Zertifikatsspeicher heißt. Leer lassen nimmt den ersten Namen.
- **DNS-Anbieter**: wo der TXT-Eintrag gesetzt wird.
- **CA**: Let's Encrypt, **Staging** oder ZeroSSL. Staging ist zum Ausprobieren ohne Limits da,
  die Zertifikate daraus sind nicht vertrauenswürdig. ZeroSSL braucht die EAB-Zugangsdaten unter
  **Konto**.
- **Auto-Erneuern**: siehe unten.

Beim Speichern fragt JustACME den DNS-Anbieter, ob jeder Name in einer seiner Zonen liegt.
Findet der Anbieter keine Zone, etwa wegen eines Tippfehlers, wird nicht gespeichert und die
Meldung nennt den Namen. Ist der Anbieter gerade nicht erreichbar, wird trotzdem gespeichert.

Nach dem Speichern holt JustACME das Zertifikat sofort. Die Tabelle zeigt dabei die Schritte
**Konto, Auftrag, TXT setzen, Sichtbar, Prüfung, Ausstellen, Abholen**. Bei **Sichtbar** wartet
JustACME, bis die autoritativen Server des Anbieters den TXT-Eintrag ausliefern, höchstens drei
Minuten. Der Schlüssel jedes Zertifikats ist ECDSA P-256.

Änderst du später Namen, CA oder Anbieter, holt JustACME gleich ein passendes neues Zertifikat.
Ein Wechsel der CA legt einen neuen Eintrag im Zertifikatsspeicher an, sonst wird derselbe
Eintrag an Ort und Stelle ersetzt, und alles, was ihn ausgewählt hat, arbeitet weiter.

### Aus Rewrites und Zonen

Im Dialog eines [DNS-Rewrites](rewrites.de.md#zertifikat-verknüpfen) oder eines
[JustZone](justzone.de.md)-Eintrags gibt es **Neues Zertifikat anfordern**. Das legt hier ein
Zertifikat mit den Namen des Eintrags an (Let's Encrypt, automatisch erneuern) und holt es
sofort. Ist nur ein DNS-Anbieter mit API-Token hinterlegt, wird er genommen, sonst wählst du
einen aus. Deckt ein vorhandener JustACME-Eintrag die Namen schon ab, auch über eine Wildcard,
wird kein neuer angelegt. Wiederverwendet werden nur Einträge mit automatischer Erneuerung, nicht
für Let's Encrypt Staging und, falls du einen Anbieter gewählt hast, nur von diesem Anbieter.

## Erneuern

**Auto-Erneuern** ist bei jedem Zertifikat einzeln schaltbar, direkt in der Tabelle oder im
Formular. Neue Zertifikate starten mit **an**.

- **an**: JustACME holt 30 Tage vor Ablauf selbst ein neues Zertifikat. Die Spalte *Gültig bis*
  zeigt, ab wann.
- **aus**: nichts passiert von allein. Erneuert wird nur über **Jetzt erneuern**. Die Spalte
  zeigt dann, wie viele Tage noch bleiben.

**Jetzt erneuern** holt jederzeit sofort ein neues Zertifikat, egal wie der Schalter steht.

Schlägt eine Bestellung fehl, steht der Grund in der Zeile, etwa ein fehlender TXT-Eintrag oder
ein abgelehnter Token. JustACME versucht es mit wachsendem Abstand erneut: nach einer Stunde,
dann zwei, vier und so weiter bis höchstens einmal am Tag. Beim ersten Fehlschlag kommt eine
[Benachrichtigung](notifications.de.md), wenn Benachrichtigungen an sind und
*Zertifikat läuft bald ab* gewählt ist. Jeder Versuch steht im [Systemprotokoll](system-logs.de.md)
unter *Zertifikate & TLS*.

## Konto

Oben steht, wie viele CAs bereit sind. Darunter hat jede CA eine Kachel mit Häkchen:
Zugangsdaten (nur ZeroSSL), Kontoschlüssel, bei der CA registriert und ausgestellte Zertifikate.
Der Zustand ist **Bereit**, **Nicht geprüft**, **Fehler** oder **Zugangsdaten fehlen**.

- **Jetzt prüfen** legt das Konto sofort bei der CA an oder fragt es ab. Lehnt die CA ab, etwa
  weil EAB Key-ID und HMAC-Key nicht zusammenpassen, steht ihre Antwort in der Kachel. Prüfen
  und Anfordern laufen nur auf der Hauptnode, jede Prüfung steht im
  [Audit-Log](users-roles-mfa.de.md) (`acme.account.check`).
- **ZeroSSL EAB Key-ID und HMAC-Key**: aus dem ZeroSSL-Dashboard unter *Developer*. Nur für
  ZeroSSL nötig. Der HMAC-Key wird verschlüsselt gespeichert und nicht wieder angezeigt.
  **Speichern und prüfen** speichert und prüft gleich. Neue Zugangsdaten legen ein neues
  ZeroSSL-Konto an, bestehende Zertifikate bleiben gültig.
- **E-Mail**: optional. Die CA schickt dorthin Hinweise, etwa zu Änderungen.

Die Kontoschlüssel legt JustACME selbst an, einen je CA. ZeroSSL braucht für Prüfung und
Ausstellung oft mehrere Minuten. JustACME wartet bei ZeroSSL bis zu 15 Minuten auf das
Zertifikat, bei Let's Encrypt zwei.

## Cluster

Mit [Hochverfügbarkeit](high-availability.de.md) bestellt und erneuert nur die **Hauptnode**.
Anbieter, Zertifikate, Konto und Schlüssel werden auf alle Nodes synchronisiert, die fertigen
Zertifikate kommen über die Synchronisierung des Zertifikatsspeichers dorthin. Auf den anderen Nodes ist
die Seite nur lesbar. Wird eine andere Node zur Hauptnode, erneuert ab dann diese. In einem Cluster ohne
Hauptnode bestellt keine Node, damit nicht jede dieselben Zertifikate holt; die Seite bittet
dann darum, eine Hauptnode festzulegen.

## Backup

Anbieter, die Liste der Zertifikate, Konto und alle Schlüssel sind Teil des
[Backups](backup.de.md). Die geholten Zertifikate selbst sind es wie der ganze
Zertifikatsspeicher nicht: Nach einer Wiederherstellung auf einer frischen Maschine holt
JustACME sie von selbst neu. Die Datei liegt unter `/data/justacme.json`
(`JUSTDNS_JUSTACME_PATH`) und ist verschlüsselt.

## Löschen

**Entfernen** bei einem Zertifikat widerruft es zuerst bei der CA (Let's Encrypt oder ZeroSSL)
und löscht es dann samt Eintrag aus dem Zertifikatsspeicher. So ist es auch bei der CA wirklich
weg; ZeroSSL erlaubt den Widerruf von ACME-Zertifikaten nur über den ACME-Client, nicht im
Portal. Der Widerruf läuft über dein ACME-Konto mit dem Grund "Betrieb eingestellt". Darf das
Konto nicht (etwa nach neuen ZeroSSL-Zugangsdaten), signiert JustDNS mit dem Schlüssel des
Zertifikats; die CA kann das als kompromittierten Schlüssel vermerken. Abgelaufene Zertifikate
werden ohne Widerruf entfernt. Läuft gerade ein Abruf für das Zertifikat, warte, bis er fertig
ist.

Ist die CA nicht erreichbar, bricht das Entfernen ab und nennt den Fehler. **Ohne Widerruf
löschen** entfernt es trotzdem, das Zertifikat bleibt dann bei der CA bis zum Ablauf gültig.
Das Audit-Log vermerkt `revoked`, `not revoked` oder `expired`.

Solange JustACME ein Zertifikat verwaltet, lässt es sich unter Zertifikate nicht löschen;
entferne es hier. Wird das Zertifikat noch von DoT, DoH, Modul-Webserver oder Dashboard genutzt,
lässt es sich nicht entfernen, weise dort zuerst ein anderes zu.

Ein Zertifikat, das noch mit einem Rewrite oder Zoneneintrag verknüpft ist, lässt sich hier
nicht entfernen. JustDNS nennt die Einträge, löse dort zuerst die Verknüpfung.
