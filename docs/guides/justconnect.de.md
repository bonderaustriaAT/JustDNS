# JustConnect

*Eine englische Fassung dieser Anleitung liegt in [justconnect.md](justconnect.md).*

JustConnect öffnet SSH-Sitzungen zu den Geräten in deinem Heimnetz direkt im Browser. JustDNS baut
die SSH-Verbindung selbst auf und reicht das Terminal an den Browser weiter. Es gibt keine eigenen
Logins: Wer welches Gerät öffnen darf, legst du pro JustDNS-Benutzer fest.

| Was | Wie |
|---|---|
| **Terminal im Browser** | mehrere Sitzungen nebeneinander als Tabs |
| **Rechte** | pro Ordner und JustDNS-Benutzer, ein einzelnes Gerät kann sie überschreiben |
| **Gespeicherte Zugänge** | SSH-Schlüssel (erzeugen oder importieren) und Passwörter, verschlüsselt, nie wieder angezeigt |
| **Host-Key-Prüfung** | der Fingerabdruck wird beim ersten Verbinden bestätigt, ein geänderter Key blockt |
| **Zwei-Faktor-Anmeldung** | optional einmal TOTP beim Öffnen von JustConnect |
| **Scripts** | Befehle auf mehreren Geräten gleichzeitig, auf Wunsch nach Zeitplan (nur Admins) |
| **Dateien (SFTP)** | Verzeichnisse durchsuchen, Dateien hoch-/herunterladen, umbenennen, löschen |

JustConnect spricht SSH (Terminal und SFTP-Dateiübertragung).

## Einschalten

Schalte das Modul unter **Module → Übersicht** auf der Karte **JustConnect** ein. Die Seite
**JustConnect** erscheint dann unter **Geräte**. Solange das Modul aus ist, öffnet sich keine
Sitzung und nichts lässt sich ändern; gespeicherte Verbindungen bleiben erhalten.

## Wer darf was

JustConnect kennt nur die Benutzer aus JustDNS (siehe
[Benutzer, Rollen und Zwei-Faktor-Anmeldung](users-roles-mfa.de.md)).

- **Admins** sehen und ändern alles außer privaten Verbindungen anderer, legen Ordner und geteilte Zugänge an und vergeben die Rechte.
- Rechte gibt es **pro Ordner** und Benutzer, in drei Stufen:
  - **Verbinden**: darf eine Sitzung öffnen und das Passwort selbst eintippen.
  - **Zugang nutzen**: verbindet mit dem gespeicherten Zugang, ohne ihn je zu sehen.
  - **Verwalten**: legt Geräte im Ordner an, ändert sie und bestätigt neue Host-Keys.
- Ein einzelnes Gerät kann statt der Ordner-Rechte **eigene Rechte** bekommen (Schalter *Eigene
  Rechte für dieses Gerät*).
- **Bearbeiter** können zusätzlich **private** Verbindungen und private Zugänge anlegen, die nur sie
  sehen.
- **Betrachter** sehen nur die Geräte, die ihnen ein Ordner oder ein Gerät freigibt.
- API-Tokens können JustConnect nicht nutzen.

Die Rechte-Matrix liegt unter **Zugänge und Rechte → Rechte**. Ordner benennen Admins in der
Liste über den Stift neben dem Ordnernamen um; dort lässt sich ein leerer Ordner auch löschen.

## Eine neue Verbindung

**Verbindung** rechts oben öffnet den Dialog. Trag unter **Gerät oder Adresse** eine IP oder einen
Namen aus dem lokalen Netz ein. Beim Tippen schlägt JustConnect passende Einträge aus deiner
Geräteliste und aus [JustPort](justport.de.md) vor; *… direkt verwenden* übernimmt genau das, was du
getippt hast.

Das Feld **Port** ist anfangs leer, 22 steht nur als Platzhalter da, weil SSH auch auf anderen Ports
läuft. Erst wenn du einen Port einträgst, prüft JustConnect, ob er antwortet (*Port 22 ist
erreichbar* oder *antwortet nicht*). Die Prüfung öffnet nur eine TCP-Verbindung, sie meldet sich
nicht an.

Danach legst du den **Benutzer** auf dem Gerät fest, die **Ablage** (**Ordner** oder **Privat**) und
wie angemeldet wird: **Gespeicherter Zugang** oder **Bei jedem Verbinden fragen**. *Speichern und
verbinden* öffnet die Sitzung sofort.

In der Liste links zeigt jedes Gerät, ob sein gespeicherter Port antwortet: ein grüner Ring für
erreichbar, rot für nicht erreichbar. Das wird jede Minute neu geprüft, solange die Seite offen ist.
Eine offene Sitzung zeigt stattdessen ihren eigenen Zustand.

## Erstes Verbinden und Host-Keys

Beim ersten Verbinden zeigt JustConnect den Fingerabdruck des Geräts (etwa
`ssh-ed25519 SHA256:…`). Vergleiche ihn mit dem auf dem Gerät und bestätige mit *Vertrauen und
verbinden*. Bestätigen darf nur, wer das Gerät **verwalten** darf.

Ändert sich der Fingerabdruck später, blockt JustConnect die Verbindung. Ist die Änderung erwartet
(Gerät neu installiert), nutzt jemand mit **Verwalten** im Dialog des Geräts *Host-Key entfernen*
und bestätigt den neuen. Auch eine geänderte Adresse oder ein geänderter Port vergisst den Key.

## Zugänge

Unter **Zugänge und Rechte → Zugänge** legst du gespeicherte Zugänge an:

- **Schlüssel erzeugen**: JustDNS erzeugt einen Ed25519-Schlüssel. Die angezeigte Zeile trägst du
  auf dem Gerät in `~/.ssh/authorized_keys` ein. Der private Teil verlässt JustDNS nie.
- **Schlüssel importieren**: ein privater Schlüssel im OpenSSH- oder PEM-Format, mit Passphrase,
  falls er eine hat.
- **Passwort**: für Geräte, die nur Passwörter erlauben.

Geteilte Zugänge legen Admins an und hängen sie an Geräte, genutzt werden sie von allen, denen ein
Ordner *Zugang nutzen* gibt. Ändert jemand anderes Adresse, Port, Benutzer oder Ordner eines
solchen Geräts, wird der geteilte Zugang davon entfernt. Private Zugänge gehören einem Benutzer. Nach dem Speichern werden Schlüssel und
Passwörter nie wieder angezeigt, auch nicht für Admins; *Ersetzen* setzt ein neues Geheimnis,
*Umbenennen* ändert nur den Namen.

## Zwei-Faktor-Anmeldung beim Öffnen von JustConnect

Unter **Zugänge und Rechte → Sicherheit** kann ein Admin einen Zwei-Faktor-Code verlangen.
Standardmäßig ist das aus. Ist es an, zeigt JustConnect beim Öffnen zuerst *JustConnect entsperren*.
Nach einem gültigen Code öffnen sich beliebig viele Sitzungen ohne neuen Code, bis du dich abmeldest,
höchstens 12 Stunden. Eine neue Anmeldung fragt wieder. Benutzer ohne Zwei-Faktor-Anmeldung können
keine Sitzung öffnen, bis sie sie in ihrem Konto eingerichtet haben.

In einem Cluster gilt die Entsperrung für die Node, an der du angemeldet bist.

## Hinter einem Reverse Proxy

Das Terminal läuft über einen WebSocket (`/api/connect/ws`). Öffnest du JustDNS über einen Reverse
Proxy (etwa Nginx Proxy Manager, Traefik oder Caddy), muss der Proxy WebSockets für diesen Host
durchreichen. Bei Nginx-artigen Proxys heißt der Schalter meist *WebSockets Support*; von Hand
gesetzt sind das die Header `Upgrade` und `Connection: upgrade`. Der Proxy muss außerdem den
ursprünglichen `Host` weitergeben oder `X-Forwarded-Host` setzen.

Fehlt das, öffnet sich die Seite normal, aber jede Sitzung bricht sofort mit *Der WebSocket zu
JustDNS ließ sich nicht öffnen* ab. Den genauen Grund schreibt JustDNS ins Log, die Zeilen beginnen
mit `JustConnect: WebSocket` bzw. `JustConnect: no WebSocket upgrade`.

## Kopieren und Einfuegen

Im Terminal stehen diese Tastenkuerzel zur Verfuegung:

| Aktion     | Windows / Linux          | macOS        |
|------------|--------------------------|--------------|
| Kopieren   | `Strg + Shift + C`       | `Cmd + C`    |
| Einfuegen  | `Strg + Shift + V`       | `Cmd + V`    |

Rechtsklick auf markierten Text kopiert ihn in die Zwischenablage.
Rechtsklick auf ein Wort markiert es.

## Scripts

Admins können Shell-Befehle auf mehreren Geräten gleichzeitig ausführen. Die Schaltfläche **Scripts**
in der Kopfzeile öffnet die Verwaltung; die Ausgabe läuft je Host live mit. Ein Rechtsklick auf ein
Gerät in der Liste bietet die angelegten Scripts für genau dieses Gerät an. Alles Weitere steht in
[JustConnect Scripts](justconnect-scripts.de.md).

## Dateien (SFTP)

Neben dem Terminal bietet JustConnect einen Dateimanager per SFTP. Rechtsklick auf ein Gerät
und **Dateien** öffnet einen neuen Tab mit der Verzeichnisansicht. Voraussetzung ist ein
bestätigter Host-Key und ein gespeicherter Zugang (kein Passwort bei jedem Verbinden).

| Aktion | Wie |
|---|---|
| **Verzeichnis wechseln** | Doppelklick auf einen Ordner oder Brotkrumen-Pfad oben |
| **Datei herunterladen** | Doppelklick auf eine Datei oder Rechtsklick → Herunterladen |
| **Hochladen** | Button *Hochladen* oder Drag-and-Drop in die Liste |
| **Neuer Ordner** | Button *Neuer Ordner*, Name eingeben |
| **Umbenennen** | Rechtsklick → Umbenennen |
| **Löschen** | Rechtsklick → Löschen |

Das Dateilimit liegt standardmässig bei 100 MB pro Datei. Die Einstellung `sftp_max_file_size`
in der Modulkonfiguration ändert diesen Wert.

Jeder SFTP-Zugriff wird im Audit-Log vermerkt.
## SSH-Agent-Forwarding

Wenn dein lokaler Rechner einen SSH-Agent hat (z.B. ssh-agent, Pageant), kann JustConnect diesen an
den Zielhost weiterleiten. So kannst du dich von dort aus mit deinen lokalen Schlüsseln auf weitere
Hosts verbinden, ohne private Schlüssel auf dem Zielhost zu speichern. Aktiviere die Option
**SSH-Agent weiterleiten** im Host-Dialog.

## Keyboard-Interactive-Auth

JustConnect unterstützt Keyboard-Interactive-Authentifizierung. Wenn der SSH-Server z.B.
eine 2FA-Abfrage schickt, erscheint im Terminal ein Dialog mit den Fragen des Servers.
Das funktioniert automatisch als Fallback nach Passwort-Authentifizierung.

## Sitzungsaufzeichnung

Du kannst pro Verbindung festlegen, ob die Sitzung aufgezeichnet wird. Aktiviere dazu
**Sitzung aufzeichnen** im Host-Dialog. Die Aufnahme speichert Ein- und Ausgabe mit
Zeitstempeln im asciicast-v2-Format (JSONL). Aufnahmen sind unter
**Einstellungen > JustConnect > Aufnahmen** abrufbar und können heruntergeladen oder
gelöscht werden. Nur Administratoren sehen die Aufnahmen anderer Benutzer.

## Grenzen

| Objekt | Obergrenze |
|---|---|
| Ordner | 100 |
| Hosts | 1 000 |
| Zugänge (Credentials) | 500 |
| Rechte-Einträge (Grants) | 200 |
| Scripts | 100 |
| Script-Inhalt | 64 000 Zeichen |
| Parameter pro Script | 20 |
| Offene Sitzungen pro Benutzer | 8 |
| Offene Sitzungen insgesamt | 32 |
| Script-Ausgabe pro Host | 512 KB |

- Nur Adressen im lokalen Netz: `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `100.64.0.0/10`
  und IPv6 `fc00::/7`. Ein Name muss auf eine solche Adresse auflösen.
- Eine Sitzung ohne Eingabe wird nach einer Stunde geschlossen.
- Aufnahmen werden nur gespeichert, wenn **Sitzung aufzeichnen** für den Host aktiv ist. Das
  [Audit-Log](users-roles-mfa.de.md#das-audit-log-administratoren) vermerkt weiterhin, wer eine
  Sitzung geöffnet oder beendet, Geräte, Ordner oder Zugänge geändert und einen Host-Key bestätigt
  oder entfernt hat.

## Backup und Hochverfügbarkeit

Ein [Backup](backup.de.md) enthält JustConnect vollständig: Ordner, Verbindungen, Rechte,
vertraute Host-Keys sowie die gespeicherten Schlüssel und Passwörter. In einem
[Cluster](high-availability.de.md) wird all das über den verschlüsselten Sync zwischen den Nodes auf
jede Node übertragen, eine Verbindung funktioniert also von jeder Node aus. Eine Sitzung läuft immer
auf der Node, an der du angemeldet bist.
