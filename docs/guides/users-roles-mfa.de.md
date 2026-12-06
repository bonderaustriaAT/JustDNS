# Benutzer, Rollen & Zwei-Faktor

*Eine englische Fassung dieser Anleitung liegt in [users-roles-mfa.md](users-roles-mfa.md).*

Neben dem ersten Administrator kannst du **weitere Konten** anlegen, jedem eine **Rolle** geben, die festlegt, was es ändern
darf, und Anmeldungen per **Zwei-Faktor-Authentifizierung (MFA)** absichern —
wahlweise **verpflichtend** für alle oder für einzelne Personen.

Das findest du an zwei Stellen: dein eigenes **Konto** liegt im Konto-Menü oben,
und — nur für Administratoren — **Benutzer** und das **Audit-Log** stehen in der
Gruppe **System** der Seitenleiste (am Handy fährt die Seitenleiste über den
Menü-Knopf oben links aus).

## Rollen

Jedes Konto hat eine von drei Rollen, von der mächtigsten zur eingeschränktesten:

| Rolle | Darf |
| --- | --- |
| **Administrator** | Alles: Benutzer und Audit-Log, Einstellungen, TLS und Zertifikate, Backups, Updates, Hochverfügbarkeit, Berichte, Benachrichtigungen, Freigaben, blockierte Dienste, die Schutz-Pause und System & Diagnose, plus alles darunter. |
| **Bearbeiter** | Filterinhalte ändern: Block-/Allow-Listen, DNS-Rewrites, Geräte, Gruppen, Zeitpläne und Cache leeren. Keiner der Administrator-Bereiche. |
| **Betrachter** | Nur lesen. Sieht Übersicht, Protokoll und die Inhaltsseiten, ändert nichts. Die Administrator-Seiten sind ausgeblendet. |

Eine höhere Rolle kann immer alles, was eine niedrigere kann. Auf einer Seite, die
deine Rolle nur lesen darf, erscheint oben ein kurzer **Nur-Lese**-Hinweis, damit
du siehst, dass eine Änderung abgelehnt würde, bevor du es versuchst. Der Server
erzwingt jede Rolle selbst — ein ausgeblendeter Knopf ist Bequemlichkeit, nicht die
Sperre. In einem [Cluster](high-availability.de.md) mit Hauptnode sind die anderen
Nodes für jede Rolle nur lesbar: Änderungen, auch am eigenen Passwort und MFA, machst
du auf der Hauptnode.

Dein bestehender Administrator bleibt unverändert: ein Konto von vor diesem Feature
lädt als **Administrator** mit Vollzugriff.

> **Der letzte Administrator ist geschützt.** JustDNS weigert sich, den einzigen
> verbleibenden Administrator herabzustufen oder zu löschen – du kannst dich also
> nie selbst aus der Verwaltung aussperren.

## Dein Konto-Menü

Rechts oben in der Leiste sitzt dein Konto-Menü: ein runder Badge mit deinem
Anfangsbuchstaben, dein Benutzername und deine Rolle. Unter 1180 Pixel Breite bleiben
nur Badge und Pfeil; am Handy liegen die Konto-Einträge im Blatt **Mehr**.

Der Ring um den Badge zeigt deinen Zwei-Faktor-Stand auf einen Blick:

- **Durchgehend grün**: Zwei-Faktor ist aktiv.
- **Gestrichelt bernsteinfarben mit kleinem Punkt**: Zwei-Faktor ist noch nicht eingerichtet.
- **Neutral**: das Konto kann kein Zwei-Faktor nutzen, oder der Stand lädt noch.

Ein Klick (oder Enter / Leertaste) öffnet das Menü:

- Oben stehen Name, Rolle und was die Rolle darf.
- **Mein Konto** öffnet die Konto-Seite.
- **Passwort und Zwei-Faktor** springt zum Abschnitt Passwort. Das Etikett zeigt
  **Aktiv**, wenn Zwei-Faktor an ist, sonst bernsteinfarben **Einrichten**.
- **API-Tokens** springt zu deinen Tokens, die Zahl ist, wie viele du hast.
- **Sprache** wechselt zwischen DE und EN.
- **Abmelden** beendet die Sitzung.

Escape oder ein Klick daneben schließt das Menü, der Fokus geht zurück auf den Badge.

## Zwei-Faktor-Authentifizierung (MFA)

Zwei-Faktor fügt der Anmeldung einen zweiten Schritt hinzu: nach deinem Passwort
einen **6-stelligen Code** aus einer Authenticator-App auf dem Handy (Google
Authenticator, Microsoft Authenticator, Aegis und ähnliche). Selbst wer dein
Passwort kennt, kommt ohne dein Handy nicht hinein.

Beim Einrichten bekommst du außerdem **zehn Wiederherstellungscodes**. Jeder
funktioniert **einmal** anstelle des App-Codes bei der Anmeldung, falls du das Handy
nicht zur Hand hast. Auch jeder App-Code wird nur einmal angenommen: Ein gerade
benutzter Code lässt sich nicht wiederverwenden. Sie werden **nur einmal** angezeigt – bewahre sie sicher auf.

### Für dich selbst aktivieren

1. Öffne **Konto** im Menü.
2. Klick unter **Zwei-Faktor-Authentifizierung** auf **Einrichten**.
3. **Scanne den QR-Code** mit deiner Authenticator-App (oder gib den Schlüssel von
   Hand ein).
4. **Speichere deine Wiederherstellungscodes.**
5. Gib den 6-stelligen Code ein, den die App nun zeigt, und klick auf **Zwei-Faktor
   aktivieren**.

Ab der nächsten Anmeldung fragt JustDNS nach deinem Passwort einen Code ab.

### Deaktivieren oder neue Wiederherstellungscodes

Auf der **Konto**-Seite bei aktivem MFA:

- **Wiederherstellungscodes neu erzeugen** – erzeugt einen neuen Satz und macht den
  alten ungültig. Mit dem Passwort bestätigen.
- **Deaktivieren** – entfernt MFA (mit Passwort bestätigen) und meldet deine anderen
  Geräte ab. Nicht verfügbar, wenn MFA für dein Konto **vorgeschrieben** ist.

## MFA erzwingen (Administratoren)

Als Administrator kannst du MFA auf zwei Wegen verpflichtend machen – sie
kombinieren sich (der Server erzwingt das **Oder** aus beiden, eines davon genügt
also, um MFA für ein Konto vorzuschreiben):

- **Für alle** – das Banner **Zwei-Faktor für alle Konten verpflichtend** oben auf
  der **Benutzer**-Seite. Schalte es ein, und jedes Konto muss MFA nutzen. Solange
  es an ist, ist der Schalter je Person wirkungslos und zeigt stattdessen
  **Erzwungen**.
- **Für eine Person** – auf der **Benutzer**-Seite den Schalter in der Spalte
  **Pflicht** neben dem Konto umlegen.

Ist MFA für jemanden vorgeschrieben, der es nicht eingerichtet hat, führt die
nächste Anmeldung durch die Einrichtung – **bevor** das Dashboard erscheint. Es
lässt sich nicht überspringen, und solange es Pflicht bleibt, kann die Person MFA
danach nicht abschalten.

## Benutzer verwalten (Administratoren)

Öffne **Benutzer** in der Gruppe **System** der Seitenleiste.

### Jemanden hinzufügen

Klick auf **+ Benutzer anlegen**. Trage im Dialog einen **Benutzernamen** (höchstens
64 Zeichen, Groß- und Kleinschreibung zählen als verschieden), ein erstes **Passwort**
(8 bis 1024 Zeichen) ein, wähl eine **Rolle**, leg optional
den Schalter **Zwei-Faktor verpflichtend** um und klick auf **Anlegen**. Teile das Passwort über
einen vertrauenswürdigen Kanal mit; die Person kann es auf ihrer eigenen
Konto-Seite ändern.

### Ein Konto ändern

Jede Zeile erlaubt dir:

- Die **Rolle** im Auswahlmenü ändern.
- Den Schalter in der Spalte **Pflicht** umlegen, um MFA für die Person zu verlangen
  (hinter **Erzwungen** verborgen, solange die globale Pflicht oben an ist).
- **Passwort zurücksetzen** – ein neues setzen (z. B. nach einer Aussperrung). Jede
  Sitzung dieses Kontos wird sofort abgemeldet, ein Reset als Reaktion auf eine
  kompromittierte Anmeldung greift also tatsächlich.
- **Zwei-Faktor zurücksetzen** – MFA nach einem verlorenen Handy löschen. Ist MFA
  weiter Pflicht, richtet die Person es bei der nächsten Anmeldung neu ein. Auch ihre
  Sitzungen werden abgemeldet, da der zweite Faktor nun nicht mehr wacht.
- Das Konto **löschen** (seine Sitzungen enden sofort). Dein eigenes kannst du nicht
  löschen, und der letzte Administrator ist geschützt.

## API-Tokens

Skripte und Integrationen wie Home Assistant melden sich mit einem **API-Token**
statt mit einem Passwort an. Unter **Konto > API-Tokens**:

1. Gib einen **Namen** ein (zum Beispiel *Home Assistant*) und wähle eine **Rolle**:
   Betrachter reicht zum Lesen der Zahlen, Bearbeiter darf auch den Cache leeren oder
   Listen aktualisieren, Administrator darf auch den Schutz pausieren und Updates
   einspielen. Wählbar ist nur deine eigene Rolle oder eine niedrigere.
2. Bestätige mit deinem **Passwort** und, wenn Zwei-Faktor aktiv ist, mit einem Code
   aus der Authenticator-App. So kann eine fremd übernommene Sitzung allein keinen
   dauerhaften Token erstellen.
3. **Token erstellen** zeigt den Token (er beginnt mit `jdns_`) **ein einziges Mal**.
   Kopiere ihn sofort; JustDNS speichert nur einen Fingerabdruck und kann ihn nicht
   noch einmal anzeigen.
4. Die Liste zeigt jeden Token mit seinen ersten Zeichen, der Rolle, wann er erstellt
   und wann er auf dieser Node zuletzt benutzt wurde. **Widerrufen** und dann
   **Wirklich widerrufen** sperrt ihn sofort.

Das Programm schickt den Token als `Authorization: Bearer jdns_...`. Ein Token handelt
als dein Konto, aber nie mit mehr als seiner eigenen Rolle und nie mit mehr, als dein
Konto gerade hat: Wird deine Rolle gesenkt oder das Konto gelöscht, gilt das sofort
auch für alle seine Tokens. Ein neues Passwort lässt die Tokens bestehen; widerrufe
sie einzeln, falls einer in falsche Hände geraten sein könnte. Konten, Benutzer,
Tokens, HA und Backups lassen sich mit einem Token nicht verwalten; davon darf er nur
`GET /api/account` und die HA-Anzeigen (Status, Diagnose) lesen und das Cluster-Update
starten. Bis zu 20 Tokens pro Konto.

Im Cluster werden Tokens auf der Hauptnode erstellt und widerrufen und gelten nach
dem nächsten Abgleich auf allen Nodes. Integrationen, die pausieren, den Cache leeren
oder Listen aktualisieren, müssen die Hauptnode ansprechen; die anderen Nodes
beantworten nur Lesezugriffe. Administratoren sehen unter **Benutzer** die Anzahl
der Tokens je Konto und können sie dort ebenfalls widerrufen.

Aufrufe, die ein Skript typischerweise braucht:

| Aufruf | Rolle | Was er tut |
|---|---|---|
| `GET /api/integration` | Betrachter | Alles für ein Dashboard in einem Aufruf (siehe unten) |
| `POST /api/cache/clear` | Bearbeiter | DNS-Cache leeren |
| `POST /api/lists/refresh` | Bearbeiter | Blocklisten sofort aktualisieren |
| `POST /api/blocking/pause` mit `{"seconds": 300}` | Administrator | Schutz pausieren (1 Sekunde bis 24 Stunden) |
| `POST /api/blocking/resume` | Administrator | Pause vorzeitig beenden |
| `POST /api/ha/cluster-update` mit `{}` | Administrator | Den ganzen Cluster der Reihe nach aktualisieren (nur Hauptnode) |

Ein falscher oder widerrufener Token bekommt **401**, eine fehlende Rolle oder ein
Schreibzugriff auf einer Folgenode **403** und eine Adresse mit zu vielen falschen
Tokens **429**.

`GET /api/integration` liefert Version, Node-Name, ob dies die Hauptnode ist und wo
sie liegt, den Pause-Status, die letzten 24 Stunden des ganzen Clusters wie in der Übersicht (Anfragen, geblockt,
aus dem Cache, Median, aktive Geräte, meistgeblockte Domain) und die Anzahl aktueller
Probleme. Mit einem Administrator-Token kommen der Update-Stand und die anderen Nodes
des Clusters mit ihrem Abgleich dazu.

## Das Audit-Log (Administratoren)

**Audit-Log** in der Gruppe **System** der Seitenleiste zeigt die jüngsten sicherheitsrelevanten Ereignisse,
neueste zuerst: wer sich angemeldet hat (und fehlgeschlagene Anmeldungen),
Abmeldungen, Konto- und MFA-Änderungen, Benutzerverwaltung, Einstellungs­änderungen
und eingespielte Backups, dazu weitere Admin-Aktionen wie Änderungen an HA,
Zertifikaten oder Updates. Auch Änderungen an Listen, Umschreibungen, Aliasen, Geräten,
Gruppen und Zeitplänen stehen darin, ebenso fehlgeschlagene Zertifikats-, Backup- und
Update-Aktionen, Backup-Exporte, gesperrte JustHome-Anmeldungen, Support-Bundles und
"Fehler nachstellen", außerdem erstellte und widerrufene API-Tokens (und eine Adresse,
die nach zu vielen falschen Tokens gesperrt wurde). Eine Änderung über einen Token
zeigt das Konto als Akteur; bei Listen, Freigaben, Umschreibungen, Aliasen, Geräten,
Gruppen und Zeitplänen nennen die Details zusätzlich den Token. Pause, Fortsetzen und
Updates zeigen nur das Konto. Jede Zeile zeigt
die Zeit, den **Akteur**, die **Aktion**, das **Ziel** und ob sie **erfolgreich** war.
Ereignisse ohne angemeldeten Benutzer, etwa eine fehlgeschlagene oder gedrosselte
Anmeldung, zeigen **system** als Akteur und den versuchten Benutzernamen als Ziel. Die
Seite zeigt die neuesten 300 Einträge; **Aktualisieren** lädt neu.

Es enthält nie ein Passwort, ein Geheimnis oder einen Code – nur, *dass* etwas
passiert ist. Damit beantwortest du „wer hat das wann geändert".

## Gut zu wissen

- Sitzungen liegen nicht auf der Platte, ein **Neustart von JustDNS meldet also alle
  ab** – sie melden sich einfach neu an. MFA und die Konten selbst bleiben erhalten.
- Ein eigenes Passwort zu ändern (oder das eigene MFA abzuschalten) behält die Sitzung,
  aus der du die Änderung machst, und **meldet jedes weitere Gerät dieses Kontos ab**.
- Wiederholt falsche Passwörter oder Codes werden fünf Minuten **ratenbegrenzt**,
  um Rateversuche auszubremsen: je Nutzername zusammen mit der Quell-Adresse und je
  Quell-Adresse allein, sodass erfundene Nutzernamen in Serie das nicht umgehen. Weil
  die Grenze je Nutzername an die Adresse gebunden ist, kann niemand ein Konto von
  einer Stelle aus für alle sperren.
- Benutzernamen über 64 Zeichen und Passwörter über 1024 Zeichen werden bei der
  Anmeldung vor jeder Prüfung abgelehnt.
- Die Ersteinrichtung (das Anlegen des allerersten Admins auf einer frischen Box)
  ist nur aus dem lokalen Netzwerk erreichbar, sodass eine frisch ins Internet
  gestellte Instanz nicht von dem beansprucht werden kann, der sie zuerst findet.
  Hinter einem Reverse Proxy wirkt jede Anfrage lokal, daher wird die Einrichtung über
  einen Proxy (eine Anfrage mit `X-Forwarded-For`, `Forwarded` oder `X-Real-IP`)
  abgelehnt. Öffne das Dashboard für die Einrichtung direkt aus dem LAN, oder setze
  `JUSTDNS_TRUST_PROXY_SETUP=true`, wenn der Proxy nur aus deinem LAN erreichbar ist.
- Schreibende Anfragen von einer fremden Seite werden abgelehnt, sodass eine besuchte
  Webseite JustDNS nicht in deinem Namen ändern kann.
- Konten, MFA und API-Tokens sind Teil jeder [Sicherung](backup.de.md), die deshalb
  immer verschlüsselt ist. Eine Wiederherstellung ersetzt die Kontenliste, das
  ausführende Konto bleibt erhalten, falls es in der Sicherung fehlt.

---

## Für die technisch Neugierigen

**Wo es liegt.** Konten liegen in `auth.json` auf dem `/data`-Volume,
[verschlüsselt abgelegt](secrets-at-rest.de.md): Benutzername,
ein Argon2id-Passwort-Hash, die Rolle und – nach Einrichtung – der MFA-Zustand (ein
base32-TOTP-Secret, ein Bestätigt-Flag, der zuletzt angenommene Zeitschritt und
Argon2-Hashes der ungenutzten Wiederherstellungscodes). Im Cluster folgt die
Kontenliste der Hauptnode und reist mit dem HA-Sync. Jedes für dieses Feature ergänzte Feld hat einen
serde-Default, sodass eine ältere `auth.json` (ein einzelner Admin ohne Rolle oder
MFA) unverändert als vollwertiger Administrator lädt. Der globale Schalter
*Zwei-Faktor verpflichtend* ist ein Feld in `config.json`.

**API-Tokens** liegen in derselben Datei beim jeweiligen Konto: Name, Rolle, die ersten
Zeichen und ein SHA-256-Hash des Tokens, nie der Token selbst. Ein Token ist `jdns_`
plus 32 Zufallsbytes (base64url), darum reicht ein einfacher Hash, und die Prüfung
kostet keine Argon2-Runde pro Anfrage. Nur falsche Tokens zählen gegen eine Grenze je
Quelladresse: nach 20 innerhalb von fünf Minuten bekommt diese Adresse für falsche Tokens
429, bis die fünf Minuten um sind, ein gültiger Token funktioniert weiter. "Zuletzt
benutzt" liegt nur im Speicher der jeweiligen Node. Im Cluster reist jeder Token als
eigener Eintrag neben dem Konto, ein Widerruf ist also eine eigene Löschung und wird
nicht durch eine andere Änderung am Konto auf einer anderen Node rückgängig gemacht.

**TOTP.** Codes sind Standard-TOTP nach RFC 6238: SHA-1, 6 Stellen, 30-Sekunden-
Schritt, mit ±1 Fenster für Uhr-Drift. Der QR-Code ist eine `otpauth://`-URI, die
der Server selbst als SVG rendert – das Secret verlässt die Box also nie über einen
fremden QR-Dienst. Wiederherstellungscodes sind zehn `XXXXX-XXXXX`-Strings; nur ihre
Argon2-Hashes werden gespeichert, und ein benutzter wird sofort entfernt. Jeder
angenommene TOTP-Zeitschritt wird gespeichert, und ein späterer Code muss zu einem
neueren Schritt gehören, sodass ein Code nicht zweimal gilt (RFC 6238 §5.2).

**MFA neu einrichten.** Wer bei aktivem MFA eine neue Einrichtung startet, wird nach
dem aktuellen Passwort oder einem aktuellen Code gefragt. Das neue Secret und seine
Wiederherstellungscodes warten als *pending*; der aktive Faktor bleibt gültig, bis der
neue mit einem Code bestätigt ist, sodass eine abgebrochene Neueinrichtung das Konto
nie ohne zweiten Faktor lässt.

**Anmelde-Ablauf.** Die Passwortprüfung erzeugt eine kurzlebige *Pending*-Sitzung.
Hat die Person MFA, wartet die Sitzung im Zustand `PendingMfa`, bis ein gültiger
TOTP- oder Wiederherstellungscode sie hochstuft; ist MFA vorgeschrieben, aber nicht
eingerichtet, wartet sie in `PendingEnroll`, bis die Person sich einrichtet. Nur
eine vollständig hochgestufte Sitzung passiert den Auth-Wächter – ein Pending-Cookie
öffnet nichts. Volle Sitzungen halten eine Woche, Pending-Sitzungen laufen nach zehn
Minuten ab. Das Sitzungs-Cookie ist `HttpOnly` und `SameSite=Strict`, und `Secure`, wenn
das Dashboard über HTTPS ausgeliefert wird. Sitzungen liegen im Arbeitsspeicher der
jeweiligen Node, im Cluster meldest du dich also an jeder Node einzeln an.

**Autorisierung.** Eine Middleware läuft bei jeder API-Anfrage hinter dem Wächter:
sie löst die Sitzung zu einem Benutzer auf, schlägt die Rolle live nach (eine
Rollenänderung greift also sofort) und vergleicht sie mit dem Minimum, das der
Endpunkt braucht – Lesen ist für jeden Angemeldeten offen, Inhaltsänderungen
brauchen Bearbeiter, und Einstellungen, TLS, Backups, Benutzerverwaltung und das
Audit-Log brauchen Administrator. Die Selbstbedienungs-Endpunkte fürs eigene Konto
sind für den Inhaber offen und wirken nur auf ihn selbst.

**Audit-Log.** Ereignisse werden an `audit.log` auf `/data` angehängt, ein
JSON-Objekt pro Zeile, begrenzt auf die jüngsten 2000 Einträge (ist es voll, fallen zuerst
Konfigurationseinträge weg, Anmelde- und Kontoereignisse bleiben länger), damit die Datei nicht
grenzenlos wächst. Jede Node führt ihr eigenes Audit-Log. Sie wird bei jedem Ereignis atomar neu geschrieben und enthält
keine Geheimnisse – nur Akteur, Aktion, Ziel, Ergebnis und ein kurzes, geheimnisloses
Detail. Sie ist bewusst von Backups ausgenommen.

**Ratenbegrenzung.** Fehlgeschlagene Passwort- und Zweitfaktor-Versuche werden im
Speicher über ein Fünf-Minuten-Fenster gezählt: 10 je Benutzername und Quell-Adresse
und 40 je Quell-Adresse. Über einer Grenze werden weitere Versuche mit `429`
abgelehnt, bis das Fenster abläuft; die erste Ablehnung jedes Fensters landet als
`login.throttled` im Audit-Log. Das erneute Bestätigen einer sensiblen Aktion (etwa
MFA neu einrichten) hat ein eigenes Budget je Benutzer. Sie wird bei einem Neustart zurückgesetzt – passend für ein LAN-Gerät,
nicht für einen öffentlichen Server.
