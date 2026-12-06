# JustACME

*Eine englische Fassung dieser Anleitung liegt in [justacme.md](justacme.md).*

JustACME holt echte Zertifikate von **Let's Encrypt** oder **ZeroSSL** und erneuert sie selbst.
Die Prüfung läuft über **DNS-01**: JustACME setzt über die API deines DNS-Anbieters kurz einen
TXT-Eintrag unter `_acme-challenge.<name>`, die CA liest ihn, danach räumt JustACME ihn wieder
weg. Dafür muss JustDNS nicht aus dem Internet erreichbar sein, und auch Wildcards wie
`*.home.example.com` funktionieren.

Die geholten Zertifikate landen im [Zertifikatsspeicher](certificates.de.md). Dort wählst du sie
wie jedes andere Zertifikat für DoT, DoH, die Block-Seite oder das Dashboard über HTTPS aus.

## Einschalten

Schalte das Modul unter **Einstellungen → Module** auf der Karte **JustACME** ein. Danach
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

Nach dem Speichern holt JustACME das Zertifikat sofort. Die Tabelle zeigt dabei die Schritte
**Konto, Auftrag, TXT setzen, Sichtbar, Prüfung, Ausstellen, Abholen**. Bei **Sichtbar** wartet
JustACME, bis die autoritativen Server des Anbieters den TXT-Eintrag ausliefern, höchstens drei
Minuten. Der Schlüssel jedes Zertifikats ist ECDSA P-256.

Änderst du später Namen, CA oder Anbieter, holt JustACME gleich ein passendes neues Zertifikat.
Ein Wechsel der CA legt einen neuen Eintrag im Zertifikatsspeicher an, sonst wird derselbe
Eintrag an Ort und Stelle ersetzt, und alles, was ihn ausgewählt hat, arbeitet weiter.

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

- **E-Mail**: optional. Die CA schickt dorthin Hinweise, etwa zu Änderungen.
- **ZeroSSL EAB Key-ID und HMAC-Key**: aus dem ZeroSSL-Dashboard unter *Developer*. Nur für
  ZeroSSL nötig. Der HMAC-Key wird verschlüsselt gespeichert und nicht wieder angezeigt.

Die Kontoschlüssel bei der CA legt JustACME beim ersten Zertifikat selbst an, einen je CA.

## Cluster

Mit [Hochverfügbarkeit](high-availability.de.md) bestellt und erneuert nur der **Hauptnode**.
Anbieter, Zertifikate, Konto und Schlüssel werden auf alle Nodes abgeglichen, die fertigen
Zertifikate kommen über den Abgleich des Zertifikatsspeichers dorthin. Auf den anderen Nodes ist
die Seite nur lesbar. Wird eine andere Node zum Hauptnode, erneuert ab dann diese. In einem Cluster ohne
Hauptnode bestellt keine Node, damit nicht jede dieselben Zertifikate holt; die Seite bittet
dann darum, einen Hauptnode festzulegen.

## Sicherung

Anbieter, die Liste der Zertifikate, Konto und alle Schlüssel sind Teil der
[Sicherung](backup.de.md). Die geholten Zertifikate selbst sind es wie der ganze
Zertifikatsspeicher nicht: Nach einer Wiederherstellung auf einer frischen Maschine holt
JustACME sie von selbst neu. Die Datei liegt unter `/data/justacme.json`
(`JUSTDNS_JUSTACME_PATH`) und ist verschlüsselt.

## Löschen

**Entfernen** bei einem Zertifikat beendet nur die Erneuerung. Das bereits geholte Zertifikat
bleibt im Zertifikatsspeicher. Solange JustACME ein Zertifikat verwaltet, lässt es sich dort
nicht löschen; entferne es zuerst hier.
