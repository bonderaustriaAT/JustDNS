# Ersteinrichtung

*Eine englische Fassung dieser Anleitung liegt in [setup.md](setup.md).*

Beim ersten Öffnen von JustDNS läuft ein kurzer **Einrichtungs-Assistent**. Er legt
deinen Admin-Login an und bringt DNS zum Laufen, sodass du das Dashboard sofort nutzen
kannst. Du siehst ihn nur einmal — bei einer frischen Installation ohne Konto.

## Bevor du startest

Erreiche JustDNS im Browser (die Adresse der Maschine oder des Containers, auf dem es
läuft). Hast du schon ein [Backup](backup.de.md) aus einer anderen Installation,
halte die Backup-Datei (`.jdbak`) und ihr Passwort bereit — der Assistent kann
daraus wiederherstellen.

Öffne den Assistenten direkt aus deinem lokalen Netz. Die Ersteinrichtung wird nur von
einer lokalen oder privaten Adresse angenommen und über einen Reverse Proxy (eine
Anfrage mit Weiterleitungs-Headern) abgelehnt, außer der Container läuft mit
`JUSTDNS_TRUST_PROXY_SETUP=true`. Siehe
[JustDNS in Docker betreiben](docker.de.md#sicherheit).

Oben im Assistenten liegt ein Sprachumschalter, du kannst ihn also auf Deutsch oder
Englisch durchlaufen.

## Schritt 1 — Wähle, wie du startest

- **Neu einrichten**: Login, Upstream-Server und Aufbewahrung, für alles andere sinnvolle
  Vorgaben.
- **Backup einspielen**: Einstellungen, Listen, Rewrites, Adressobjekte, Geräte,
  Gruppen, Zeitpläne, Benutzerkonten und JustConnect aus einer Backup-Datei
  zurückholen.
- **Aus Pi-hole oder AdGuard übernehmen** *(Beta)*: Listen, Regeln und Geräte aus einer
  vorhandenen Installation holen, live über deren API oder aus einer Exportdatei. Vor
  dem Schreiben siehst du eine Vorschau und kannst Bereiche abwählen. Siehe
  [Übernahme aus Pi-hole und AdGuard](uebernahme.de.md).

Das Login legst du in allen drei Fällen zuerst an. Ein Backup bringt danach seine eigenen
Konten mit. Eine Übernahme bringt keine: sie liest nur Listen, Regeln und Geräte und
ergänzt sie.

## Schritt 2 — Admin-Konto anlegen

Wähle **Benutzername** und **Passwort** (mindestens 8 Zeichen, unter **Passwort
wiederholen** noch einmal eingegeben). Mit diesem Login meldest du dich künftig am
Dashboard an. Bei einer frischen Einrichtung kannst du hier auch **Name dieser
Node** ausfüllen (Standard: JustDNS); er erscheint oben in der Leiste und ist
praktisch, wenn du mehrere betreibst. Verwahre das Passwort sicher. Geht es verloren,
setzt du es auf der Kommandozeile oder über eine Umgebungsvariable zurück, siehe
[Passwort und MFA zurücksetzen](password-reset.de.md).

Das Konto wird in dem Moment angelegt, in dem du diesen Schritt verlässt; seine
Zugangsdaten lassen sich im Assistenten danach nicht mehr ändern.

## Wenn du „Neu einrichten" gewählt hast

**Schritt 3: Welche Upstream-Server sollen genutzt werden?** Wähle, wie JustDNS Namen nachschlägt, die es
nicht selbst beantwortet. Das Profil bestimmt die genutzten DNS-Server und wie eifrig
zwischengespeichert wird:

- **Privatsphäre**: datenschutzfreundliche Upstream-Server aus der EU, nichts wird über die
  Gültigkeit hinaus ausgeliefert.
- **Ausgewogen**: ein guter Mix aus Datenschutz und Tempo (Vorgabe).
- **Tempo**: die schnellsten öffentlichen Upstream-Server und ein aggressiv warmgehaltener
  Cache.

Das kannst du später unter [Einstellungen](settings.de.md) ändern.

**Schritt 4: Fast geschafft.** Wähle unter **Protokolle aufbewahren**, wie viele Tage
Verlauf behalten werden (7, 30, 90 oder 365), prüfe die Zusammenfassung (Node,
Upstream-Server, Aufbewahrung) und klicke **Fertig**. Du landest angemeldet auf dem
Dashboard.

## Wenn du „Backup einspielen" gewählt hast

**Schritt 3: Backup einspielen.** Wähle deine **Backup-Datei** (`.jdbak`), gib
das **Passwort des Backups** ein, mit dem sie heruntergeladen wurde, und klicke
**Wiederherstellen & starten**. JustDNS prüft, dass es ein echtes JustDNS-Backup
ist, und weist alles andere ab; ein falsches Passwort wird als solches gemeldet. Bei
Erfolg kommen deine Einstellungen, Listen, Rewrites, Adressobjekte, Geräte, Gruppen,
Zeitpläne, Benutzerkonten und JustConnect zurück und du landest auf dem Dashboard. Ein älteres, unverschlüsseltes
Backup lässt sich ebenfalls wiederherstellen: Lass das Passwort dafür leer.

Hinweis: Auch beim Wiederherstellen legst du in Schritt 2 ein Admin-Konto an, weil
das Einspielen einen angemeldeten Administrator braucht. Danach gelten die übrigen Konten
aus dem Backup mit ihren alten Passwörtern. Das Konto aus Schritt 2 behält das Passwort
und die Zwei-Faktor-Anmeldung, die du gerade gesetzt hast, auch wenn das Backup ein gleichnamiges
Konto enthält.

## Dashboard über HTTPS

Neuinstallationen liefern das Dashboard sofort über HTTPS auf Port `9443` aus, der
HTTP-Port `8080` leitet dorthin um. Das selbstsignierte Standard-Zertifikat löst beim
ersten Aufruf eine Browserwarnung aus — einmal akzeptieren und weitermachen. Um die
Warnung dauerhaft loszuwerden, lade ein vertrauenswürdiges Zertifikat hoch oder richte
eines per [JustACME](justacme.de.md) auf der [Zertifikate](certificates.de.md)-Seite ein.

Wer lieber bei reinem HTTP bleibt, schaltet HTTPS und die Umleitung unter
**System → Zertifikate → Dashboard über HTTPS** ab.

## Wie es weitergeht

- Richte das DNS eines Geräts auf JustDNS und sieh die [Übersicht](overview.de.md)
  lebendig werden.
- Benenne deine Geräte, damit das [Protokoll](query-log.de.md) in Klartext liest —
  siehe [Geräte](devices.de.md).
- Stell global ein, was geblockt wird, und verfeinere es dann je Gerät oder Gruppe mit
  [Richtlinien](policies.de.md).
- Schütze dein Login mit einer Zwei-Faktor-Anmeldung (TOTP), siehe
  [Benutzer, Rollen & Zwei-Faktor-Anmeldung](users-roles-mfa.de.md).

---

## Für die technisch Neugierigen

Der Assistent hängt daran, ob ein Admin-Konto existiert; sobald eines da ist, wird die
Route geschlossen und der normale Login übernimmt. Die Einrichtungs-Anfrage selbst wird
von einer öffentlichen Quelladresse abgelehnt, ebenso eine Anfrage mit
`X-Forwarded-For`, `Forwarded` oder `X-Real-IP`, solange `JUSTDNS_TRUST_PROXY_SETUP`
nicht gesetzt ist. Beide Zweige legen zuerst das Konto an, weil jeder spätere Aufruf
(Einstellungen speichern, Backup wiederherstellen) authentifiziert ist, die
Wiederherstellung läuft insbesondere als authentifizierte Anfrage gegen denselben
Endpunkt, den die Einstellungs-Seite nutzt. „Neu einrichten" liest die gespeicherten
Einstellungen und speichert sie mit nur den Feldern geändert zurück, die der Assistent
zeigt (Node-Name, Tempo-Profil, Protokoll-Aufbewahrung); auch der Server ändert nur
die Felder, die ein Speichervorgang mitbringt, sodass unberührte Einstellungen ihre
Vorgabewerte behalten. Das Tempo-Profil bildet auf einen Satz von Upstream-Servern ab; die
Aufbewahrung ist das Fenster, auf das der [Protokoll](query-log.de.md)-Store kürzt.
Alles, was der Assistent schreibt, landet auf dem `/data`-Volume und übersteht so
Image-Updates und Neustarts.
