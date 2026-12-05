# JustDNS aktualisieren

*Eine englische Fassung dieser Anleitung liegt unter [updates.md](updates.md).*

JustDNS prüft selbstständig auf neue Versionen und zeigt eine neue Ausgabe auf der
Seite **System & Diagnose** mit Änderungsprotokoll und einem **Jetzt updaten**-Knopf
an. Ein Klick legt eine Sicherung an, lädt die neue Version und startet den
Container neu, ohne SSH, ohne `docker`-Befehle. Kommt die neue Version nicht gesund
hoch, rollt der Updater von selbst auf die vorherige zurück.

## Erkennen, dass ein Update bereitsteht

Jede Instanz prüft alle dreißig Minuten leise auf GitHub nach dem neuesten Release-Tag
(kein Konto, kein Token nötig, es werden nur öffentliche Tags gelesen), und das Öffnen
der Seite System & Diagnose löst ebenfalls eine frische Prüfung aus. Gibt es eine neuere
Version:

- Oben im Dashboard erscheint für Admins ein **grünes Banner** mit Link zum Update.
- Die Seite **System & Diagnose** zeigt eine **Update**-Karte mit der neuen Version,
  den Neuerungen (direkt aus dem Änderungsprotokoll) und dem **Jetzt updaten**-Knopf.

Mit **Erneut prüfen** auf der Karte kannst du jederzeit sofort nachsehen. Ohne deinen
Klick wird nie etwas geladen oder installiert. Für eine abgeschottete Installation
lässt sich die Prüfung im Hintergrund über die Einstellung `updateChecks` abschalten
(über die Einstellungs-API auf `false` setzen); im Dashboard gibt es dafür keinen
Schalter.

### Update-Kanal

Auf der Karte wählst du auch den **Update-Kanal** dieses Knotens: **Stable** (nur
geprüfte Releases, Standard für jeden Knoten) oder **Beta** (Vorabversionen wie
`v1.2.0-rc1`, zum Testen). Die Wahl gilt je Knoten und liegt auf dem Datenträger
(`/data/update/channel`); `JUSTDNS_UPDATE_CHANNEL` setzt den Standard, solange nichts
gespeichert ist. Ein Beta-Update braucht ein Updater-Sidecar, das neu genug für
Vorabversionen ist; die Karte weist darauf hin, wenn das Sidecar zu alt ist.

## Ein-Klick-Update durchführen

Drücke **Jetzt updaten**. Es öffnet sich ein Dialog, der:

1. Nach einem **Verschlüsselungspasswort** fragt, zweimal eingegeben, um einen
   Tippfehler zu fangen. Die Sicherung wird damit verschlüsselt und ist nie im
   Klartext lesbar. Behalte das Passwort: es gibt keine Wiederherstellung, und
   ohne es lässt sich die Sicherung nicht zurückspielen.
2. Einen **Sicherungspfad vorschlägt** auf dem Datenträger (z. B.
   `/data/backups/justdns-backup-…`). Er muss ein neuer Dateiname direkt unter
   `/data/backups` sein, damit die Sicherung das Neuerstellen des Containers übersteht
   (genau darum geht es); eine vorhandene Datei wird nie überschrieben. Diese Sicherung
   schreibt der Server **von selbst, bevor irgendetwas passiert**, das Update hängt also
   an keinem Download.
3. Optional **Wiederherstellungsdatei herunterladen** anbietet, damit du
   zusätzlich eine Kopie auf dem eigenen Rechner behältst. Der Schritt ist
   freiwillig — überspringe ihn ruhig auf dem Handy, wo eine heruntergeladene
   Datei eh niemandem nützt.

Drücke **Update starten**. JustDNS schreibt die verschlüsselte Sicherung, dann lädt der
Updater das neue Image und erstellt den Container neu. Die Karte zeigt den Fortschritt
(*laden → neu starten → auf Neustart warten*); das Dashboard verbindet sich kurz
neu, während die neue Version hochkommt, meldet dann Erfolg und lädt sich in der neuen
Version neu.

**Kommt die neue Version nicht gesund hoch**, setzt der Updater die vorherige Version
wieder ein und erstellt den Container damit neu. Die Karte meldet das Update dann als
fehlgeschlagen, mit einer Nachricht, auf welche Version zurückgerollt wurde. Verloren
geht nichts: Datenträger und Sicherheits-Backup bleiben, wie sie waren.

In einem [Hochverfügbarkeits](high-availability.de.md)-Cluster mit Hauptnode werden
Updates von der Hauptnode aus verwaltet: Die Karte eines Followers weist darauf hin, und
die Hauptnode kann einzelne Knoten oder den ganzen Cluster in sicherer Reihenfolge
aktualisieren.

### Nach dem Update

Nichts zu tun. Nach einem erfolgreichen Update liegen auf dem Host genau zwei Images,
die eben installierte Version und die davor —, ein manuelles Zurückrollen ist also stets
einen Schritt entfernt, während ältere Images automatisch verschwinden. Der Updater räumt
sie direkt nach dem Update auf; es gibt keinen Knopf zu drücken.

### Von Hand zurückrollen

Jede Version stempelt den Datenträger mit ihrem Datenformat (`/data/.justdns-format`).
Eine Version verweigert den Start auf Daten, die in einem neueren Format geschrieben
wurden, als sie versteht, und meldet das in ihrem Log, statt sie zu beschädigen: erneut
aktualisieren oder das Backup von vor dem Update zurückspielen. Weiter als bis zur
Vorgängerversion zurückzugehen geht nicht immer: Versionen unter v0.48.1 können die
HA-Zustandsdatei (`ha.json`) nicht lesen, Versionen unter v0.47 keine IP-Feeds. In einem
Cluster aktualisierst du die Follower vor der Hauptnode.

## Installationen ohne Updater (manueller Ausweg)

Ein-Klick-Updates brauchen die offizielle Installation (siehe unten), die einen
kleinen **Updater**-Container mitbringt. Auf einer Installation ohne ihn zeigt der
**Jetzt updaten**-Dialog stattdessen den genauen Befehl für deinen Docker-Host —
und lässt dich die Wiederherstellungsdatei trotzdem zuerst herunterladen. Das
Update ist dann ein Copy-&-Paste.

## Die offizielle Installation (damit Ein-Klick-Updates gehen)

Das Ein-Klick-Update treibt ein **Updater-Sidecar**: ein winziger Container, der den
Docker-Socket hat und den JustDNS-Container für dich neu erstellt. Der DNS-Prozess
selbst bekommt den Socket nie. Installation mit dem beiliegenden Compose-File:

```sh
# aus dem Verzeichnis deploy/ eines Checkouts oder den Dateien unter /opt/justdns
cp .env.example .env     # JUSTDNS_IMAGE / JUSTDNS_TAG bei Bedarf anpassen
docker compose up -d
```

Das startet zwei Container: `justdns` (Resolver und Dashboard) und
`justdns-updater` (das Sidecar, ohne Ports und ohne eingehendes Netz). Ab da sind
Updates ein Klick im Dashboard.

Das Standard-Image kommt aus der **GitHub Container Registry** (`ghcr.io`), bei jedem
Release von GitHub Actions gebaut — läuft also überall ohne Login. Zum Selbst-Hosten
des Images `JUSTDNS_IMAGE` (und `JUSTDNS_UPDATER_IMAGE`) in der `.env` auf dein eigenes
Registry zeigen lassen.

---

## Für die technisch Neugierigen

**Der Prozess fasst Docker nie an.** Dem nach außen erreichbaren DNS-/API-Prozess
den Docker-Socket zu geben wäre ein unnötiges Risiko — und ein Container kann sich
ohnehin nicht selbst neu erstellen oder sein eigenes Image löschen. Deshalb *liest*
der Web-Prozess nur GitHub und *schreibt* eine kleine Anforderungsdatei auf das
gemeinsame Datenvolume (`/data/update/request.json`). Das isolierte Updater-Sidecar
beobachtet diese Datei, führt Pull/Neustart aus und räumt danach alte Images auf und
schreibt den Fortschritt nach `/data/update/status.json` (Phasen `pulling`,
`recreating`, `done`, `failed` und `rolled_back`). Eine Heartbeat-Datei
(`/data/update/updater.json`) sagt der Oberfläche, dass das Sidecar lebt und welche
Funktionen es kann, so kann sie Ein-Klick statt des geführten Befehls anbieten.

**Die neue Version muss beweisen, dass sie gesund ist.** Nach `docker compose up -d`
fragt das Sidecar den neu erstellten Container bis zu 120 Sekunden lang ab
(`JUSTDNS_UPDATE_HEALTH_TIMEOUT`). Der Docker-Healthcheck des Images prüft
`/api/health`, das mit 503 antwortet, solange eine kritische Hintergrundaufgabe hängt,
eine Version, die startet, aber nicht funktioniert, gilt also als ungesund. Ein
Container, der ungesund wird, sich beendet oder nicht rechtzeitig gesund wird, wird
durch die vorherige Version ersetzt: Das Sidecar stellt das alte `JUSTDNS_TAG` in der
`.env` wieder her, erstellt den Dienst neu und meldet `rolled_back`. Ein Container ohne
Healthcheck gilt als gesund, sobald er 15 Sekunden läuft. Auch der Image-Pull selbst ist
begrenzt (`JUSTDNS_UPDATE_PULL_TIMEOUT`, standardmäßig 600 Sekunden).

**Alte Images werden automatisch aufgeräumt.** Nach einem erfolgreichen Update
behält das Sidecar genau das neue Image und seinen direkten Vorgänger und entfernt
alles Ältere — so sammeln sich auf dem Host keine veralteten Images an, und ein
Zurückrollen in einem Schritt ist trotzdem jederzeit möglich. Der Admin muss nichts
entscheiden oder anklicken.

**Nur eine Version überquert die Grenze.** Die Anforderung trägt lediglich eine
Release-Version (als `vX.Y.Z` geprüft, für den Beta-Kanal auch `vX.Y.Z-rcN`). Das Sidecar
bildet den Image-Namen aus seiner eigenen festen Umgebungsvariable `JUSTDNS_IMAGE`,
sodass selbst ein kompromittierter Web-Prozess es nicht dazu bringen kann, ein beliebiges
Image zu ziehen oder zu löschen. Das Neuerstellen ist ein schlichtes
`docker compose up -d justdns` mit dem neuen Tag in `.env`; der Updater läuft dabei durch,
so kann er melden, dass das Update fertig ist oder zurückgerollt wurde.

**Quelle und Änderungsprotokoll.** Die neueste Ausgabe ist der höchste Versions-Tag aus
der GitHub-Tags-API, der zum Kanal dieses Knotens gehört (Stable ignoriert
`-rcN`-Vorabversionen, Beta schließt sie ein; Nicht-Versions-Tags werden immer
ignoriert); gezeigt wird der passende Abschnitt der `CHANGELOG.md` zu diesem Tag. Beides
ist öffentlich, daher funktioniert es ohne Token out of the box. Für einen Fork lässt
sich das Repository per `JUSTDNS_UPDATE_REPO` übersteuern.

**Erst wenn der Build fertig ist.** Ein neuer Tag wird erst angeboten, wenn sein
Image-Build auf GitHub (Workflow `image.yml`: Image, Updater, Upgrade-Test, Docker Hub)
komplett und erfolgreich durchgelaufen ist und das Image in der Registry liegt. Läuft
der Build noch oder ist er fehlgeschlagen, bleibt die vorige Version das Angebot. Ist
die GitHub-API nicht erreichbar, entscheidet wie bisher nur, ob das Image vorhanden ist.

**Alles ist admin-only und auditiert.** Die `/api/update*`-Endpunkte erfordern die
Admin-Rolle; das Starten eines Updates wird im [Audit-Log](users-roles-mfa.de.md#das-audit-log-administratoren)
festgehalten. Das Aufräumen alter Images ist die eigene Hauswirtschaft des Sidecars
und braucht keinen Endpunkt.
