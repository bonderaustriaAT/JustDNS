# Ersteinrichtung

*Eine englische Fassung dieser Anleitung liegt in [setup.md](setup.md).*

Beim ersten Öffnen von JustDNS läuft ein kurzer **Einrichtungs-Assistent**. Er legt
deinen Admin-Login an und bringt DNS zum Laufen, sodass du das Dashboard sofort nutzen
kannst. Du siehst ihn nur einmal — bei einer frischen Installation ohne Konto.

## Bevor du startest

Erreiche JustDNS im Browser (die Adresse der Maschine oder des Containers, auf dem es
läuft). Hast du schon eine [Sicherung](backup.de.md) aus einer anderen Installation,
halte die Sicherungsdatei (`.jdbak`) und ihr Passwort bereit — der Assistent kann
daraus wiederherstellen.

Öffne den Assistenten direkt aus deinem lokalen Netz. Die Ersteinrichtung wird nur von
einer lokalen oder privaten Adresse angenommen und über einen Reverse Proxy (eine
Anfrage mit Weiterleitungs-Headern) abgelehnt, außer der Container läuft mit
`JUSTDNS_TRUST_PROXY_SETUP=true`. Siehe [JustDNS in Docker betreiben](../docker.md#security)
(Englisch).

Oben im Assistenten liegt ein Sprachumschalter, du kannst ihn also auf Deutsch oder
Englisch durchlaufen.

## Schritt 1 — Wähle, wie du startest

- **Neu einrichten**: Login, Resolver und Aufbewahrung, für alles andere sinnvolle
  Vorgaben.
- **Sicherung einspielen**: Einstellungen, Listen, Rewrites, Adressobjekte, Geräte,
  Gruppen, Zeitpläne, Benutzerkonten und JustConnect aus einer Sicherungsdatei
  zurückholen.

Das Login legst du in beiden Fällen zuerst an. Eine Sicherung bringt danach ihre eigenen
Konten mit.

## Schritt 2 — Admin-Konto anlegen

Wähle **Benutzername** und **Passwort** (mindestens 8 Zeichen, unter **Passwort
wiederholen** noch einmal eingegeben). Mit diesem Login meldest du dich künftig am
Dashboard an. Bei einer frischen Einrichtung kannst du hier auch **Name dieser
Instanz** ausfüllen (Standard: JustDNS); er erscheint oben in der Leiste und ist
praktisch, wenn du mehrere betreibst. Es gibt keine Passwort-Wiederherstellung,
verwahre es also sicher.

Das Konto wird in dem Moment angelegt, in dem du diesen Schritt verlässt; seine
Zugangsdaten lassen sich im Assistenten danach nicht mehr ändern.

## Wenn du „Neu einrichten" gewählt hast

**Schritt 3: Über welche Resolver?** Wähle, wie JustDNS Namen nachschlägt, die es
nicht selbst beantwortet. Das Profil bestimmt die genutzten DNS-Server und wie eifrig
zwischengespeichert wird:

- **Privatsphäre**: datenschutzfreundliche EU-Resolver, nichts wird über die
  Gültigkeit hinaus ausgeliefert.
- **Ausgewogen**: ein guter Mix aus Datenschutz und Tempo (Vorgabe).
- **Tempo**: die schnellsten öffentlichen Resolver und ein aggressiv warmgehaltener
  Cache.

Das kannst du später unter [Einstellungen](settings.de.md) ändern.

**Schritt 4: Fast geschafft.** Wähle unter **Protokolle aufbewahren**, wie viele Tage
Verlauf behalten werden (7, 30, 90 oder 365), prüfe die Zusammenfassung (Instanz,
Resolver, Aufbewahrung) und klicke **Fertig**. Du landest angemeldet auf dem
Dashboard.

## Wenn du „Sicherung einspielen" gewählt hast

**Schritt 3: Sicherung einspielen.** Wähle deine **Sicherungsdatei** (`.jdbak`), gib
das **Passwort der Sicherung** ein, mit dem sie heruntergeladen wurde, und klicke
**Wiederherstellen & starten**. JustDNS prüft, dass es eine echte JustDNS-Sicherung
ist, und weist alles andere ab; ein falsches Passwort wird als solches gemeldet. Bei
Erfolg kommen deine Einstellungen, Listen, Rewrites, Adressobjekte, Geräte, Gruppen,
Zeitpläne, Benutzerkonten und JustConnect zurück und du landest auf dem Dashboard. Eine ältere, unverschlüsselte
Sicherung lässt sich ebenfalls wiederherstellen: Lass das Passwort dafür leer.

Hinweis: Auch beim Wiederherstellen legst du in Schritt 2 ein Admin-Konto an, weil
das Einspielen einen angemeldeten Administrator braucht. Danach gelten die übrigen Konten
aus der Sicherung mit ihren alten Passwörtern. Das Konto aus Schritt 2 behält das Passwort
und den zweiten Faktor, die du gerade gesetzt hast, auch wenn die Sicherung ein gleichnamiges
Konto enthält.

## Wie es weitergeht

- Richte das DNS eines Geräts auf JustDNS und sieh die [Übersicht](overview.de.md)
  lebendig werden.
- Benenne deine Geräte, damit das [Protokoll](query-log.de.md) in Klartext liest —
  siehe [Geräte](devices.de.md).
- Stell global ein, was geblockt wird, und verfeinere es dann je Gerät oder Gruppe mit
  [Richtlinien](policies.de.md).
- Schütze dein Login mit einem zweiten Faktor (TOTP), siehe
  [Benutzer, Rollen & Zwei-Faktor](users-roles-mfa.de.md).

---

## Für die technisch Neugierigen

Der Assistent hängt daran, ob ein Admin-Konto existiert; sobald eines da ist, wird die
Route geschlossen und der normale Login übernimmt. Die Einrichtungs-Anfrage selbst wird
von einer öffentlichen Quelladresse abgelehnt, ebenso eine Anfrage mit
`X-Forwarded-For`, `Forwarded` oder `X-Real-IP`, solange `JUSTDNS_TRUST_PROXY_SETUP`
nicht gesetzt ist. Beide Zweige legen zuerst das Konto an, weil jeder spätere Aufruf
(Einstellungen speichern, Sicherung wiederherstellen) authentifiziert ist, die
Wiederherstellung läuft insbesondere als authentifizierte Anfrage gegen denselben
Endpunkt, den die Einstellungs-Seite nutzt. „Neu einrichten" liest die gespeicherten
Einstellungen und speichert sie mit nur den Feldern geändert zurück, die der Assistent
zeigt (Instanzname, Tempo-Profil, Protokoll-Aufbewahrung); auch der Server ändert nur
die Felder, die ein Speichervorgang mitbringt, sodass unberührte Einstellungen ihre
Vorgabewerte behalten. Das Tempo-Profil bildet auf einen Resolver-Satz ab; die
Aufbewahrung ist das Fenster, auf das der [Protokoll](query-log.de.md)-Store kürzt.
Alles, was der Assistent schreibt, landet auf dem `/data`-Volume und übersteht so
Image-Updates und Neustarts.
