# JustSpeed

*Eine englische Fassung dieser Anleitung liegt in [justspeed.md](justspeed.md).*

JustSpeed ist das eingebaute Speedtest-Modul von JustDNS. Es misst periodisch oder manuell Download, Upload, Latenz, Jitter und Paketverlust ueber oeffentliche LibreSpeed-Server und zeigt den Verlauf direkt im Dashboard.

## Einschalten

Schalte das Modul unter **Module > Uebersicht** auf der Karte **JustSpeed** ein. Danach erscheint die Seite **JustSpeed** in der Navigation.

### Zustimmung zur externen Datennutzung

Beim ersten Aufruf zeigt JustSpeed einen Hinweis, welche Daten an externe Dienste gesendet werden:

- **Oeffentliche IP-Adresse** an die Server der oeffentlichen LibreSpeed-Liste (Latenz-Vortest) und an den gewaehlten LibreSpeed-Server (Testdurchfuehrung)
- **Bandbreiten-Testdaten** (Download/Upload-Streams) an den LibreSpeed-Server

Es werden keine DNS-Daten, Geraetenamen oder interne Netzwerkdaten uebertragen. Die Ergebnisse bleiben lokal auf dem JustDNS-System gespeichert.

Ohne Zustimmung startet kein Test.

## Manueller Test

Klick auf **Jetzt testen** startet einen einzelnen Speedtest. JustSpeed waehlt automatisch den Server mit der niedrigsten Latenz. Das Ergebnis zeigt Download, Upload, Latenz, Jitter und den Servernamen.

Gemessen wird nach der Methodik des RTR-Netztests: drei parallele Verbindungen, 2 Sekunden Vortest und 7 Sekunden Messfenster je Richtung. Der Vortest waermt die Verbindungen und bestimmt beim Upload die Blockgroesse, er zaehlt nicht zum Ergebnis. Ein Test dauert damit rund 25 Sekunden.

Beim Upload zaehlen nur Bloecke, die der Server bestaetigt hat. Wuerde stattdessen beim Absenden gezaehlt, zaehlten auch Daten mit, die noch im Sendepuffer des Geraets oder des Routers stehen und die Leitung noch gar nicht verlassen haben. Auf Anschluessen mit schwachem Upload fiel der Wert dadurch deutlich zu hoch aus.

Waehrend der Test laeuft, zeigt die Seite den Zwischenstand: aktuelle Phase (Server suchen, Latenz, Download, Upload), Fortschrittsbalken und die bis dahin gemessenen Werte fuer Download, Upload und Latenz. Die Werte werden halbsekuendlich nachgeladen.

## Zeitplan

Unter **Zeitplan** lassen sich automatische Tests planen:

- **Wochentage**: Einzeln per Chip (Mo-So) oder alle ueber den Taeglich-Schalter
- **Uhrzeiten**: Mehrere Zeitpunkte in 30-Minuten-Schritten als Tags hinzufuegen

Die Mini-Vorschau zeigt die geplanten Tests als Punkte auf einer Wochenuebersicht.

## Erwartete Geschwindigkeit und Schwelle

Unter **Einstellungen** traegt man die vom Provider versprochene Download- und Upload-Geschwindigkeit (Mbit/s) ein. Der Schwellenwert (Standard 80 %) bestimmt, ab wann ein Ergebnis als schlecht markiert wird:

- **Gruen**: ueber der erwarteten Geschwindigkeit
- **Gelb**: zwischen Schwelle und Erwartung
- **Rot**: unter der Schwelle

## Benachrichtigungen

Ist **Benachrichtigen** aktiv, sendet JustSpeed bei Unterschreitung der Schwelle eine Warnung ueber die eingerichteten Kanaele (Webhook, Telegram, Mail, Ntfy). Zwischen zwei Warnungen liegt mindestens eine Stunde Pause.

## Server-Auswahl

- **Automatisch**: LibreSpeed-Server mit der niedrigsten Latenz, Vortest gegen alle Server der oeffentlichen Liste
- **Eigener Server**: URL einer eigenen LibreSpeed-Instanz, z.B. im LAN. Dann gehen keine Daten nach aussen.

## Im Cluster

Den Speedtest fuehrt nur die Hauptnode durch. Faellt sie aus, uebernimmt genau eine Follower-Node. Die Ergebnisse werden per HA-Sync an alle Nodes verteilt, sodass jede Node die volle Historie anzeigt.

## DNS-Bypass

Die Domains, die JustSpeed fuer den Testbetrieb braucht (LibreSpeed, Hetzner-Fallback), werden automatisch freigestellt, auch wenn sie auf einer Blockliste stehen. Diese System-Freigaben sind in der Freigaben-Uebersicht nicht sichtbar und erzeugen keine Protokolleintraege.

## Datenhaltung

Ergebnisse werden 365 Tage aufbewahrt. Aeltere Eintraege werden automatisch entfernt.
