# JustConnect Scripts

*Eine englische Fassung dieser Anleitung liegt in [justconnect-scripts.md](justconnect-scripts.md).*

Mit Scripts kannst du Shell-Befehle auf einem oder mehreren Servern gleichzeitig ausfuehren und die
Ergebnisse pro Host vergleichen. Die Verwaltung oeffnet die Schaltflaeche **Scripts** in der Kopfzeile der JustConnect-Seite.

| Was | Wie |
|---|---|
| **Script-Verwaltung** | Name, Beschreibung, Shell (Bash/sh), Timeout, Code-Editor |
| **Parameter** | Vordefinierte Variablen (`{{hostname}}`, `{{ip}}`, `{{user}}`, `{{port}}`) und eigene mit Eingabefeld |
| **Multi-Host** | Script auf ausgewaehlten oder allen Hosts starten, parallele Ausfuehrung |
| **Ergebnisse** | Tabelle mit Status pro Host, Detail-Panel mit stdout/stderr |
| **Zeitplan** | Optionaler Cron-Zeitplan mit Klick-UI (stuendlich, taeglich, woechentlich, monatlich) |

## Berechtigung

Nur **Admins** koennen Scripts anlegen, bearbeiten, loeschen und ausfuehren.
Jeder Zielhost muss einen gespeicherten Zugang (Schluessel oder Passwort) haben.

## Script anlegen

1. Oeffne **JustConnect** und klicke auf **Scripts** in der Kopfzeile.
2. Klicke **+ Neues Script**.
3. Vergib einen Namen, waehle die Shell und stelle das Timeout ein.
4. Schreib den Befehl in das Code-Feld. Verfuegbare Variablen:
   - `{{hostname}}` Name des Hosts
   - `{{ip}}` Adresse
   - `{{user}}` SSH-Benutzername
   - `{{port}}` Port
   - Eigene Parameter erscheinen als `{{key}}` und werden vor der Ausfuehrung abgefragt.
     Jeder Parameter hat einen **Schluessel** (Key) und ein **Label** fuer die Anzeige.
     Optional lassen sich ein **Standardwert** und das Flag **Pflichtfeld** setzen.
     Hat ein Parameter einen Standardwert, ist das Eingabefeld beim Ausfuehren bereits gefuellt;
     der Benutzer kann ihn ueberschreiben. Bleibt die Eingabe leer, wird der Standardwert verwendet.
     Ist **Pflichtfeld** aktiv, muss der Benutzer vor dem Ausfuehren einen Wert eintragen.
5. Optional: Aktiviere einen Zeitplan und waehle die Ziel-Hosts.
6. Klicke **Speichern**.

## Script ausfuehren

Klicke auf ein Script in der Liste. Es oeffnet sich ein Dialog mit Host-Auswahl und Parameter-Eingabe.
Waehle die Hosts (oder alle) und klicke **Ausfuehren**.

Fuer einen einzelnen Server geht es schneller: Rechtsklick auf den Server in der Liste links oeffnet
ein Menue mit **Verbinden**, **Bearbeiten** und allen angelegten Scripts. Ein Klick auf ein Script
oeffnet denselben Dialog, mit diesem Server bereits ausgewaehlt.

Die Ergebnis-Ansicht laeuft live mit. Solange noch ein Host arbeitet, steht oben die Marke **LIVE**,
daneben zaehlt eine Zeile die Hosts nach **OK**, **Fehler** und **Laeuft**.

Links steht eine Tabelle mit Host, Status und Dauer. Ein Klick auf eine Zeile oeffnet rechts den
Detail-Bereich mit den Reitern **stdout** und **stderr**. Die Ausgabe erscheint waehrend der
Ausfuehrung Zeile fuer Zeile und scrollt mit, ein Cursor zeigt den laufenden Host an. Das Fenster
laesst sich jederzeit schliessen.

| Status | Bedeutung |
|---|---|
| OK (gruen) | Exit-Code 0 |
| Error (rot) | Exit-Code != 0 |
| Timeout (gelb) | Zeitlimit ueberschritten |
| Unreachable (rot) | Verbindung fehlgeschlagen |

## Zeitplan

Beim Anlegen oder Bearbeiten eines Scripts laesst sich ein Cron-Zeitplan aktivieren.
Die Frequenz (stuendlich, taeglich, woechentlich, monatlich) und die Uhrzeit klickst du zusammen.
Im Hintergrund wird daraus ein Cron-Ausdruck erzeugt.

Waehle unter dem Zeitplan die Hosts, auf denen das Script automatisch laufen soll.
Der Zeitplan laesst sich jederzeit aktivieren oder deaktivieren.

## Verlauf

Die letzten 25 Ausfuehrungen jedes Scripts werden automatisch gespeichert.
In der Script-Liste oeffnet das Uhr-Symbol den Verlauf mit Zeitstempel, Status-Badge und Host-Ergebnis je Lauf.
Ein Klick auf einen Eintrag zeigt die Ausgabe (stdout/stderr, gekuerzt auf 2048 Zeichen) pro Host.

Sowohl manuelle als auch geplante Laeufe erscheinen im Verlauf.
Beim Loeschen eines Scripts wird auch sein Verlauf entfernt.
Die Daten liegen in `justconnect-runs.json` und sind im Backup enthalten.

## Automatische Ausfuehrung

Wenn ein Script einen aktiven Zeitplan und mindestens einen Ziel-Host hat, wird es vom Scheduler automatisch gestartet.
Der Scheduler prueft alle 30 Sekunden auf faellige Scripts. Fehlgeschlagene Laeufe erscheinen im Audit-Protokoll
unter dem Akteur **scheduler**.

## Backup

Scripts werden in `justconnect.json` gespeichert und sind im Backup enthalten.
Der Verlauf liegt in `justconnect-runs.json`.
Im HA-Cluster synchronisieren sie sich wie Verbindungen und Zugaenge.
