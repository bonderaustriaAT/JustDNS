# Verschlüsselung im Ruhezustand

*An English version of this guide is in [secrets-at-rest.md](secrets-at-rest.md).*

JustDNS bewahrt einige Geheimnisse auf seinem Datenträger auf: die Kontenliste
(Passwort-Hashes, TOTP-Secrets, Wiederherstellungscodes), die Einstellungen mit ihren
geheimen Teilen (ein Benachrichtigungs-Webhook oder Bot-Token, das Metrics-Token, die
Passwörter des automatischen Backups) und, falls du einen
[Hochverfügbarkeits](high-availability.de.md)-Cluster nutzt, den geteilten
Sync-Schlüssel, der allein die Peer-API und ihren Zugangsdaten-Snapshot öffnet. Die
Dateien, die sie enthalten (`auth.json`, `config.json` und `ha.json`), liegen als Ganzes
**verschlüsselt auf der Platte**: Eine kopierte Daten-Partition, ein Backup oder ein
VM-Snapshot ist ohne den Schlüssel wertlos.

Es gibt **nichts einzuschalten und nichts einzustellen.** Es passiert von selbst.

## Wogegen das schützt — und wogegen nicht

Die Verschlüsselung im Ruhezustand schützt deine Geheimnisse, wenn die **Daten**
entwendet werden: jemand kopiert das `/data`-Volume, zieht ein Backup-Archiv oder klont
die Platte bzw. die VM. Zu sehen ist dann nur Geheimtext.

Sie schützt **nicht** vor einem voll kompromittierten, laufenden Server. Ein laufendes
JustDNS muss seinen Schlüssel unbeaufsichtigt lesen, um ohne Passworteingabe zu starten
— wer also bereits Root auf dem laufenden Host hat, liest ihn ebenfalls. Dagegen zu
schützen hieße, bei jedem Start ein Geheimnis einzutippen; das vermeiden wir bewusst,
weil es aus einem Routine-Neustart oder einem Ein-Klick-Update einen drohenden Lockout
machen würde. Das realistische Angriffsszenario für eine selbstgehostete Node ist ein
geklautes Volume oder Backup — und genau das schließt dies.

## Der Schlüssel und das eine, was du dir merken musst

Der Schlüssel ist ein zufälliger Wert, erzeugt beim ersten Start von JustDNS. Er
liegt in **einem eigenen Volume** (`/keys`), getrennt von deinen Daten — diese Trennung
ist der ganze Sinn, damit ein kopiertes Daten-Volume nicht auch den Schlüssel preisgibt.

> **Sichere den Schlüssel, getrennt von deinen Daten.** Verlierst du den Schlüssel, sind
> die verschlüsselten Dateien nicht mehr lesbar — Kontenliste und Einstellungen sind
> weg, und du begännest mit einem frischen Admin-Konto neu. Die offizielle
> `docker compose`-Installation hält den Schlüssel in einem benannten Volume
> (`justdns-keys`), das Updates übersteht, sodass du ihn im Normalbetrieb nie anfässt.
> Nimm dieses Volume einfach in das auf, womit du die Node sicherst — und bewahre dieses
> Backup getrennt vom Daten-Backup auf, sonst hebst du die Trennung wieder auf.

## Beim Update

Startet eine Version, die diese Dateien verschlüsselt, zum ersten Mal auf älteren Daten,
liest sie dein vorhandenes Klartext-`auth.json`, `config.json` und `ha.json`, schreibt sie
**verschlüsselt** zurück und macht weiter. Du tust nichts, und am Anmelden oder am Umgang
mit dem Dashboard ändert sich nichts.

Das ist ein Einwegschritt. Eine **ältere** JustDNS-Version ohne Verschlüsselung im
Ruhezustand kann die verschlüsselten Dateien nicht lesen; rolle das Image eines Knotens
also nicht so weit zurück, ohne zugleich ein Backup von vor dem Update wiederherzustellen.
In einem [Hochverfügbarkeits](high-availability.de.md)-Cluster verschlüsselt jeder Knoten
seine eigenen Dateien unabhängig; dort braucht das Update keine Abstimmung.

## Ältere Installationen: `/keys` fehlt in der Compose-Datei

Compose-Dateien aus der Zeit vor dem eigenen Schlüssel-Volume mounten nur das
Daten-Volume. Das Image legt `/keys` dann als **anonymes** Volume an: solange der
Container läuft, ist alles in Ordnung, aber ein `docker compose down` gefolgt von
`docker compose up -d` hängt ein frisches, leeres `/keys` ein. Der Schlüssel liegt dann
noch im alten anonymen Volume, JustDNS findet ihn nicht und verweigert den Start mit

```
master.key missing at /keys/master.key, but /data/config.json is sealed with it;
restore it from backup or the old /keys volume
```

Das räumt der Updater von selbst auf, du musst nichts tun. Sobald er einen `/keys`-Mount
sieht, den keine Compose-Datei nennt, schreibt er ihn in die `docker-compose.override.yml`
neben deine Compose-Datei, so wie er es auch mit den Ports macht. Ist es ein anonymes
Volume, kopiert er dessen Inhalt vorher in das benannte Volume `justdns-keys`; ein Bind
oder ein benanntes Volume wird nur festgeschrieben, da ist nichts zu kopieren. Kopiert
wird nie über etwas Bestehendes hinweg, und der Schlüssel im Ziel wird gegen das Original
geprüft: liegt in `justdns-keys` schon ein **anderer** Schlüssel, etwa weil eine zweite
JustDNS-Instanz auf demselben Host ihn angelegt hat, bricht der Updater ab und schreibt
nichts. In diesem Fall gibst du der zweiten Instanz mit `JUSTDNS_KEYS_VOLUME` einen
eigenen Volume-Namen. Das alte Volume bleibt in jedem Fall liegen. Im Protokoll des
Sidecars steht dazu eine Zeile, die mit `keys:` beginnt.

Danach übersteht der Schlüssel jedes `docker compose down && up -d`. Eine Override-Datei,
die du selbst angelegt oder ergänzt hast, fasst der Updater nicht an; dann trage den Mount
von Hand ein:

```yaml
services:
  justdns:
    volumes:
      - "justdns-keys:/keys"
volumes:
  justdns-keys:
    name: justdns-keys
```

**Steht der Knoten schon mit der Meldung von oben?** Dann liegt der Schlüssel im alten
anonymen Volume. So findest du es wieder und spielst es zurück. Die Befehle nutzen das
Image des Updaters, das auf dem Host schon liegt, es muss also nichts geladen werden:

```sh
IMG=$(docker inspect justdns-updater --format '{{.Config.Image}}')
# Welches Volume hat eine master.key? Nur lesend.
for v in $(docker volume ls -q); do
  docker run --rm --entrypoint /bin/sh -v "$v":/v:ro "$IMG" -c 'test -f /v/master.key' \
    2>/dev/null && echo "$v"
done
```

Mehrere Treffer heißen: mehrere Instanzen. Dann nimm das Volume, das zu deinem Stack
gehört, und vermische die beiden nicht. Das gefundene Volume dann kopieren und das
Ergebnis vergleichen:

```sh
docker volume create justdns-keys
docker run --rm --entrypoint /bin/sh -v <gefundenes-volume>:/from:ro -v justdns-keys:/to "$IMG" -c '
  test -f /to/master.key || cp -a /from/master.key /to/master.key
  for f in /from/.*.sealed; do [ -f "$f" ] && cp -a "$f" /to/; done
  cmp /from/master.key /to/master.key && echo "Schluessel identisch"'
```

Steht am Ende `Schluessel identisch`, den Mount wie oben in die Compose-Datei oder das
Override aufnehmen und `docker compose up -d` laufen lassen.

## Für die technisch Neugierigen

Der Schlüssel ist ein 32-Byte-Zufalls-Masterschlüssel, beim ersten Start mit dem
System-CSPRNG erzeugt und nach `JUSTDNS_SECRET_KEY_PATH` (vom Image auf `/keys/master.key` gesetzt)
mit Besitzer-Rechten geschrieben, vor der Nutzung auf die Platte geflusht. Daraus leitet
jede Secret-Datei per **HKDF-SHA256** unter einem eigenen Label (`auth-v1`, `config-v1`,
`ha-v1`) ihren eigenen Teilschlüssel ab, sodass keine zwei Dateien denselben Schlüssel
teilen. Die Nutzlast wird mit **ChaCha20-Poly1305** versiegelt; der Umschlag auf der
Platte ist `Magic || Nonce (12 Byte) || Geheimtext || Tag`, mit frischer Zufalls-Nonce
pro Schreiben.

Das Laden der Kontenliste und der Einstellungen ist **fail-closed**: Eine Datei mit dem
Versiegelungs-Magic, die sich nicht öffnen lässt (fehlender oder falscher Schlüssel, oder
manipuliert), wird als Fehler gemeldet und der Knoten verweigert den Start, statt für
„keine Konten" gehalten zu werden und still leer zu starten, was dem, der zuerst die
Einrichtungsseite erreicht, die Kontrolle gäbe. Eine Klartext-Altdatei (ohne Magic) wird
einmal gelesen und sofort versiegelt zurückgeschrieben, das ist das transparente Update
von oben. Der HA-Zustand wird dagegen schonend behandelt: Eine `ha.json`, die sich nicht
öffnen lässt, wird als `ha.json.bad-<Zeit>` aufbewahrt (damit Knoten-ID, Schlüssel und
Ledger von Hand wiederherstellbar bleiben) und die Hochverfügbarkeit startet
ausgeschaltet, während DNS und Dashboard weiterlaufen.

**Versiegelungs-Marker.** Sobald die Kontenliste einmal verschlüsselt gespeichert wurde,
legt JustDNS zwei kleine Marker-Dateien ab: `auth.json.sealed` neben der Kontendatei und
`.auth-v1.sealed` im Schlüsselverzeichnis. Taucht danach eine Klartext-`auth.json` auf
(etwa eine aus einer alten Kopie untergeschobene), verweigert der Knoten den Start, statt
sie als Kontenliste anzunehmen. Um eine Klartext-Kontendatei absichtlich zu migrieren,
starte einmal mit `JUSTDNS_ALLOW_PLAINTEXT_MIGRATION=true`.

Alles hängt an der Datei auf der Platte, der Mechanismus ist also unabhängig vom
HA-Sync (dessen Peer-Transport eine eigene, getrennte Verschlüsselung über den
gemeinsamen Cluster-Schlüssel hat).

Betreibst du JustDNS ohne die offizielle Compose-Datei — etwa per nacktem `docker run` —
mounte selbst ein persistentes Volume auf `/keys` (`-v justdns-keys:/keys`). Ohne es ginge
der Schlüssel bei jedem Neu-Erstellen des Containers verloren. JustDNS prüft das vor dem
Start: Fehlt `master.key`, sind `config.json` oder `auth.json` aber bereits versiegelt,
erzeugt es **keinen** neuen Schlüssel (ein neuer Schlüssel könnte diese Dateien nie
öffnen, und das nächste Speichern würde sie überschreiben). Stattdessen stoppt es mit
einer klaren Meldung („master.key missing at …, but … is sealed with it; restore it from
backup or the old /keys volume"). Das Mounten des ursprünglichen Schlüssel-Volumes oder
das Zurückspielen von `master.key` aus seinem Backup stellt ihn wieder her.
