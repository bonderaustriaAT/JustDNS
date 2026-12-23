# Backup & Wiederherstellung

*Eine englische Fassung dieser Anleitung liegt in [backup.md](backup.md).*

Ein **Backup** speichert deine ganze JustDNS-Konfiguration in eine einzige Datei,
die du sicher aufbewahren, auf eine andere Maschine bringen oder nach einer
Neuinstallation zurückspielen kannst. Backup und Wiederherstellung liegen unter
[Einstellungen](settings.de.md) in **Backup & Wiederherstellung** (und die
Wiederherstellung wird auch bei der [Ersteinrichtung](setup.de.md) angeboten). Dieselbe
Karte kann ein Backup auch nach Zeitplan auf ein Netzlaufwerk schreiben (siehe
[Automatisches Backup](#automatisches-backup-auf-ein-netzlaufwerk)).

## Was in einem Backup steckt

Alles, was du im Dashboard eingestellt hast:

- Deine Einstellungen (Upstream-Server, Safe Search, Block-Antwort, Protokollierung, …)
- Deine Block- und Freigabelisten und deine Feed-Abos
- Deine DNS-Rewrites und Adress-Objekte
- Deine benannten Geräte, Gruppen und ihre [Richtlinien](policies.de.md)
- Deine [Zeitpläne](schedules.de.md) und JustPort-Namen
- Alle Benutzerkonten mit Rolle, Passwort-Hash, Zwei-Faktor-Anmeldung und API-Tokens
- [JustConnect](justconnect.de.md): Ordner, Verbindungen, Rechte, vertraute Host-Keys
  sowie die gespeicherten SSH-Schlüssel und Passwörter
- [JustACME](justacme.de.md): DNS-Anbieter mit ihren Tokens, die Liste der Zertifikate,
  Konto und Kontoschlüssel (die geholten Zertifikate holt JustACME nach einer
  Wiederherstellung selbst neu)

Weil Konten und SSH-Schlüssel drinstecken, ist ein Backup immer verschlüsselt: mit
deinem Passwort beim Download und beim automatischen Backup, mit dem Admin-Passwort oder
sonst dem Schlüssel der Node beim Backup vor einem Update. Behandle Datei und Passwort wie einen Passwort-Tresor.

**Was bewusst fehlt:** das Anfrage-Protokoll (es ist Verlauf und wird neu erzeugt) und
die gespeicherten Zertifikate, auch die JustDNS-CA (nach dem Einspielen auf
einer neuen Node neu erstellen und auf den Geräten neu installieren). Auch die nur-schreibbaren Geheimnisse fehlen: die
Webhook-URL der Benachrichtigungen, das Metrics-Token und die Passwörter des
automatischen Backups.

## Ein Backup erstellen

1. Öffne **Einstellungen** → **Backup & Wiederherstellung**.
2. Gib ein **Verschlüsselungspasswort** ein und wiederhole es zur Bestätigung
   (**Passwort wiederholen**).
3. Klick **Backup herunterladen**.
4. Eine einzelne verschlüsselte `.jdbak`-Datei wird gespeichert. Bewahre sie — und das
   Passwort — sicher auf.

Das Passwort ist Pflicht: Dein Backup enthält weiterhin Dinge wie Adressen von Upstream-Servern,
daher wird die Datei durchgehend verschlüsselt und ist nie im Klartext lesbar. Mach das
nach jeder großen Änderung, und halte eine aktuelle Kopie vor einem Upgrade bereit.

> **Behalte das Passwort.** Es gibt keine Passwort-Wiederherstellung. Ohne das Passwort
> lässt sich das Backup nicht zurückspielen — bewahre es so auf wie jedes andere
> wichtige Geheimnis.

## Ein Backup zurückspielen

Du kannst an zwei Stellen wiederherstellen:

- **Bei der Ersteinrichtung**: Wähle *Backup einspielen*, lege dein Admin-Konto an,
  wähle dann die Datei und gib ihr Passwort ein. Die Ersteinrichtung ist nur aus dem
  lokalen Netz erreichbar; über einen Reverse-Proxy wird sie abgewiesen, außer
  `JUSTDNS_TRUST_PROXY_SETUP=true` ist gesetzt.
- **Auf einer laufenden Node**: Nutze unter **Einstellungen** → **Backup &
  Wiederherstellung** den Punkt **Aus Backup wiederherstellen**, wähle die Datei, gib
  das Passwort ein, mit dem sie heruntergeladen wurde, und bestätige.

Die Wiederherstellung ersetzt deine aktuellen Einstellungen, Listen, Rewrites,
Adress-Objekte, Geräte, Gruppen, Zeitpläne, Benutzerkonten und JustConnect durch den
Inhalt der Datei. Danach gelten die Passwörter und die Zwei-Faktor-Anmeldung aus dem Backup.
Das Konto, das die Wiederherstellung ausführt, behält sein aktuelles Passwort, seine
Zwei-Faktor-Anmeldung und die Administrator-Rolle, so sperrst du dich nie aus. Ein älteres Backup ohne Konten oder JustConnect lässt beides, wie es ist. JustDNS prüft,
dass die Datei wirklich ein JustDNS-Backup ist, und weist alles andere ab; ein
falsches Passwort wird als solches gemeldet, und nichts wird verändert. Scheitert ein
Teil beim Einspielen, wird alles auf den Stand vor der Wiederherstellung zurückgesetzt.
Was in der Datei fehlt (Webhook-URL, Metrics-Token), behält seinen aktuellen Wert, und
der Knoten behält seine eigene Konfiguration des automatischen Backups.

In einem [Hochverfügbarkeits](high-availability.de.md)-Cluster mit Hauptnode spielst du
das Backup auf der Hauptnode ein: Ein Follower weist sie ab, und von der Hauptnode aus
synchronisiert sich die wiederhergestellte Konfiguration auf jeden Knoten.

## Automatisches Backup auf ein Netzlaufwerk

Unter **Einstellungen** → **Backup & Wiederherstellung** legt **Automatisches Backup**
nach Zeitplan ein verschlüsseltes Backup auf einer Samba- (SMB) oder NFS-Freigabe ab,
ohne dass etwas gemountet wird. Über **Ziel und Zugang bearbeiten** setzt du
**Protokoll**, **Host**, **Freigabe** (bei NFS der Export-Pfad), einen optionalen
**Unterordner**, bei Samba **Benutzer**, **Passwort** und **Domain** (ein leerer Benutzer
bedeutet Gastzugang; NFS regelt den Zugriff über die IP der Node), das
**Backup-Passwort**, mit dem die Dateien verschlüsselt werden, das **Intervall
(Stunden)** (standardmäßig 24) und die **Aufbewahrung (Backups)** (standardmäßig 14).
**Verbindung testen** schreibt und löscht eine kleine Probedatei, **Jetzt sichern**
sichert sofort, und **Verbindung speichern** speichert die Einstellungen. Schalte die
Karte ein, damit der Zeitplan startet; sie ist standardmäßig aus. Die Karte zeigt das
letzte Backup, das Intervall, die Aufbewahrung und den letzten Fehler.

> **Nicht jede Version bringt NFS mit.** Fehlt NFS in deiner Version, bietet die
> Oberfläche nur **Samba** an und weist darauf hin: *NFS gibt es in dieser Version
> nicht. Sichere hier per Samba/SMB, das kann praktisch jede NAS.* Steht bei einem
> Knoten noch NFS eingestellt, meldet die Karte das und du stellst auf Samba um, sonst
> schlägt das automatische Backup fehl.

Die Dateien haben dasselbe Format wie ein manueller Download
(`justdns-backup-<Datum>-<Uhrzeit>.jdbak`) und lassen sich genauso zurückspielen. Ältere
Backups werden auf die Aufbewahrungszahl gekürzt, aber erst, wenn das neue Backup
vollständig auf der Freigabe liegt. Ein fehlgeschlagener geplanter Lauf wird nach 30
Minuten erneut versucht, danach jeweils nach doppelt so langer Zeit, nie später als im
regulären Intervall.

In einem Hochverfügbarkeits-Cluster schreibt nur ein Knoten das geplante Backup, damit
der Verlauf auf der Freigabe nicht verkürzt wird: die Hauptnode, oder ohne Hauptnode das
Mitglied mit der niedrigsten Knoten-ID unter den Knoten, die innerhalb des letzten Tages
synchronisiert haben.

## Gut zu wissen

- Ein Backup aus einer älteren Version lässt sich auf einer neueren zurückspielen.
  Auch ein älteres, unverschlüsseltes Backup (von vor dieser Funktion) kommt noch
  zurück — lass das Passwortfeld dafür leer.
- Nach einer Wiederherstellung wirkt alles live — kein Neustart nötig.
- Das Ein-Klick-[Update](updates.de.md) schreibt vor dem Start eine eigenes verschlüsseltes
  Backup nach `/data/backups`.

---

## Für die technisch Neugierigen

Das Backup ist ein einzelner versionierter JSON-Umschlag (`app`/`kind`/`version`),
sodass eine Wiederherstellung eine fremde oder zukünftige Formatdatei ablehnen kann,
bevor sie irgendetwas anfasst. Bevor er den Server verlässt, wird dieser Umschlag
versiegelt: das Passwort wird mit **Argon2id** (einer speicherharten KDF, sodass Raten
selbst mit GPU langsam bleibt) zu einem 32-Byte-Schlüssel gestreckt, und das JSON wird
mit **ChaCha20-Poly1305** verschlüsselt. Die Datei auf der Platte ist `MAGIC("JDBAK1") ||
Salt || Nonce || Ciphertext || Tag` — das Salt macht den Schlüssel jedes Downloads
einzigartig, und der Poly1305-Tag sorgt dafür, dass eine manipulierte oder abgeschnittene
Datei abgewiesen statt halb zurückgespielt wird. Der Server erkennt das Magic bei der
Wiederherstellung und fragt nach dem Passwort; eine Datei ohne Magic wird als
Alt-Klartext-Backup behandelt, sodass ältere Exporte weiter funktionieren. Neue
Abschnitte, Adress-Objekte, Geräte, Gruppen, Zeitpläne, wurden mit Defaults ergänzt,
sodass ein älteres Backup ohne sie trotzdem zurückkommt (die fehlenden Teile kommen
einfach leer zurück). Bei der Wiederherstellung wird zuerst jeder Speicher als Snapshot
festgehalten; Rewrites werden zuerst angewendet, weil sie beim Speichern validiert werden,
Gruppen kommen zusammen mit den Geräten zurück, die sie referenzieren, und jedes Teil
wirkt live über denselben On-Change-Pfad, den die UI nutzt. Scheitert ein Schritt, kehrt
jeder Speicher zu seinem Snapshot zurück. Konten, Zertifikate und Protokoll auf dem Ziel
bleiben unangetastet.

Das automatische Backup läuft im Userspace: SMB über `smbclient` (Zugangsdaten in einer
kurzlebigen, nur für den Besitzer lesbaren Datei, nie auf der Kommandozeile; ein Lauf,
der hängt, wird nach 10 Minuten beendet), NFS im Prozess über libnfs. Jeder Upload geht
zuerst nach `<Name>.part` und wird umbenannt, sobald er vollständig ist; dann wird seine
Größe auf der Freigabe mit der versiegelten Datei verglichen. Erst danach werden ältere
Backups gelöscht, und übrig gebliebene `.part`-Dateien eines unterbrochenen Laufs werden
entfernt. Eine abgebrochene Übertragung ersetzt also nie ein gutes Backup.

All dieser Zustand liegt auf dem `/data`-Volume, der Schlüssel für die Verschlüsselung im
Ruhezustand auf seinem eigenen `/keys`-Volume (siehe
[Verschlüsselung im Ruhezustand](secrets-at-rest.de.md)); diese beiden Volumes überstehen
ein Image-Update, ein Backup ist also deine Kopie dieses Zustands außerhalb der Kiste.
