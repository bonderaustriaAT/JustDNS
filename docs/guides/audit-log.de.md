# Audit-Log

Das Audit-Log zeichnet sicherheitsrelevante Ereignisse auf: Anmeldungen, Kontoänderungen, Einstellungen und administrative Aktionen. Es ist nur für Administratoren sichtbar.

## Aufgezeichnete Ereignisse

- Anmeldungen (lokal + OIDC, erfolgreich + fehlgeschlagen, mit IP und User-Agent)
- Kontoverwaltung (erstellen, löschen, Passwort, MFA, Rollen)
- Einstellungsänderungen (mit geänderten Feldern)
- DNS-Cache leeren, GeoIP-Datenbank laden
- Schutz pausieren/fortsetzen (mit Dauer)
- Listen, Umschreibungen, Aliase, Clients, Gruppen, Zeitpläne
- Backups, Zertifikate, Updates
- HA-Aktionen (Verbinden, Trennen, Primär wechseln)
- JustPort, JustConnect

## Neue Felder

Jeder Eintrag enthält zusätzlich:

- **IP-Adresse** des Aufrufers (bei Anmeldungen, aus X-Forwarded-For oder Socket)
- **User-Agent** des Browsers (bei Anmeldungen)
- **Node-ID** des Nodes, der das Ereignis aufgezeichnet hat (für HA-Cluster)

## Filter und Suche

Die Audit-Seite bietet Filter nach:

- Benutzer (Akteur)
- Aktion (Präfix-Suche, z.B. `login` findet alle Login-Ereignisse)
- Ergebnis (Erfolg/Fehlgeschlagen)

Zusätzlich: Paginierung mit 50 Einträgen pro Seite und CSV-Export.

## Details anzeigen

Ein Klick auf einen Eintrag klappt die Details auf: IP-Adresse, User-Agent, Node und Detail-Information.

## HA-Cluster

Im Cluster sammelt der Hauptnode die Audit-Einträge aller Nodes. Jeder Eintrag trägt die Node-ID, damit ersichtlich ist, wo das Ereignis stattfand. Follower behalten eine lokale Kopie; der Hauptnode merged bei jedem Sync-Zyklus.

## CSV-Export

Über den Button „CSV-Export" lässt sich das gesamte Log als CSV herunterladen (alle Felder inkl. IP, User-Agent, Node).

## Aufbewahrung

Das Audit-Log speichert bis zu 2000 Einträge. Ältere Einträge werden nach Priorität verdrängt: Leseaktionen zuerst, dann Konfigurationsänderungen, Sicherheitsereignisse zuletzt.
