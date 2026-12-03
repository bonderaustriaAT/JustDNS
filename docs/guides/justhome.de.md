# JustHome (Beta)

*Eine englische Fassung dieser Anleitung liegt in [justhome.md](justhome.md).*

> **Beta:** JustHome gibt es nur in Beta-Versionen (`vX.Y.Z-rcN`). In einer stabilen
> Version ist das Modul nicht sichtbar. Stelle dazu auf der Seite *System & Diagnose* in
> der Update-Karte den **Update-Kanal** auf **Beta**, siehe
> [JustDNS aktualisieren](updates.de.md#update-kanal).

JustHome baut Startseiten für dein Heimnetz: eine Seite mit allen Diensten, die es bei
dir gibt, etwa Nextcloud, Jellyfin, Home Assistant oder der Drucker. Du kannst mehrere
Portale anlegen, zum Beispiel eines für die Familie und eines nur für Admins.

- Jedes Portal hat **eine eigene Adresse**, zum Beispiel `home.justdns`. JustDNS legt den
  DNS-Eintrag dafür selbst an, du musst keinen Rewrite pflegen.
- Ein Portal ist **öffentlich im Heimnetz** oder **nur mit Login** erreichbar.
- Einträge ordnest du per **Drag and Drop** in Abschnitten an, jedes mit eigenem
  **Icon**: Symbol, Dienst-Logo, Emoji, Buchstabe oder eigenes Bild.
- Auf Wunsch zeigt jeder Eintrag, ob der Dienst gerade **erreichbar** ist.

## Einschalten

Schalte das Modul unter **Einstellungen → Module** auf der Karte **JustHome** ein.
Danach erscheint die Seite **JustHome** im Menü (mit Beta-Kennzeichen). Portale anlegen
und ändern dürfen nur Admins, alle anderen sehen sie nur.

## Wie die Adresse funktioniert

Du musst nichts eintragen. Jede Portal-Adresse endet auf `.justdns`, so ist klar, dass sie
von JustDNS kommt. Das erste Portal heißt `home.justdns`, jedes weitere bekommt einen Namen
aus seinem Titel, etwa `familie.justdns`. Den Teil vor `.justdns` kannst du im Baukasten
unter **Portal** ändern, die Endung bleibt fest. Benennst du das Portal um, bleibt die
Adresse gleich. Ältere Adressen wie `home.lan` stellt das Update von selbst auf `.justdns`
um.

JustDNS beantwortet die Adresse mit **seiner eigenen IP** und liefert die Seite selbst
aus, auf Port 80 (HTTP) und 443 (HTTPS). Das ist derselbe Dienst wie bei der
[Block-Seite](block-page.de.md); es startet kein zusätzlicher Webserver. Die eigene IP
erkennt JustDNS automatisch.

- Die Geräte müssen JustDNS als DNS-Server nutzen, sonst kennen sie die Adresse nicht.
- Gibt es für die Adresse schon einen eigenen [DNS-Rewrite](rewrites.de.md), gewinnt der
  Rewrite, und JustHome zeigt eine Warnung beim Portal. Neue Adressen weichen solchen
  Namen von selbst aus.
- Bei Diensten reicht die Adresse ohne `http://`, etwa `nas.lan:5000`. JustHome ergänzt
  `http://` selbst.
- Tippe die Adresse mit `http://` davor ein, also `http://home.justdns`. Ohne `http://`
  suchen manche Browser nach dem Wort, statt die Seite zu öffnen.
- Für Namen wie `home.justdns` gibt es kein öffentliches Zertifikat. Nutze im Heimnetz
  einfach `http://home.justdns`. Wer ein eigenes Zertifikat hat (zum Beispiel
  `*.home.example.at`), wählt es bei der Block-Seite aus; dann klappt auch HTTPS ohne
  Warnung.

## Im HA-Cluster

Die Portale werden auf alle Nodes abgeglichen, und **jeder Node liefert sie selbst aus**.
Jeder Node beantwortet die Portal-Adresse mit seiner eigenen IP. Fällt ein Node aus,
fragen die Geräte ihren zweiten DNS-Server, bekommen dessen IP und landen auf dem Portal
dieses Nodes. Dafür müssen die Geräte alle Nodes als DNS-Server eingetragen haben.

Eine Anmeldung an einem Portal gilt nur auf dem Node, an dem sie passiert ist. Nach
einem Ausfall meldet man sich einmal neu an.

## Portale mit Login

Bei **nur mit Login** meldet man sich direkt auf der Portal-Seite mit einem
JustDNS-Konto an. Du kannst den Zugriff auf bestimmte Benutzer beschränken; ohne Auswahl
dürfen alle JustDNS-Benutzer hinein.

Für Familienmitglieder, die nur das Portal brauchen, gibt es unter **Benutzer** die
Rolle **Nur JustHome**. Ein solches Konto kann sich nur an Portalen anmelden, nicht am
Dashboard. Ist bei einem Konto die Zwei-Faktor-Anmeldung aktiv, fragt das Portal den
Code mit ab. Eine Anmeldung gilt 12 Stunden.

## Erreichbarkeit

Ist bei einem Eintrag **Erreichbarkeit prüfen** an, versucht JustDNS jede Minute eine
Verbindung zum Port der Adresse (80 bei `http://`, 443 bei `https://` oder der Port aus
der URL). Auf der Portal-Seite zeigt die runde Klingel neben jedem Dienst den Zustand: grün mit der Antwortzeit in Millisekunden, rot mit „aus“ (dazu seit wann der Dienst nicht antwortet), „?“ wenn nicht geprüft wird. Oben steht ein Satz, der einen ausgefallenen Dienst beim Namen nennt. Geprüft wird nur,
ob der Port antwortet, nicht ob die Seite fehlerfrei lädt.

## Grenzen

- Bis zu 20 Portale, je 20 Abschnitte und 200 Einträge.
- Eigene Bilder werden auf 96 × 96 Pixel verkleinert, je höchstens 48 KB, zusammen
  höchstens 1 MB.
- Die Portale werden mit den Einstellungen gesichert.

## Probleme lösen

| Problem | Lösung |
|---|---|
| `home.justdns` lädt nicht | Mit `http://` davor eingetippt? Nutzt das Gerät JustDNS als DNS? Ist Port 80 im Container nach außen freigegeben? Zeigt die JustHome-Seite oben eine Warnung? |
| Statt dem Portal kommt die Block-Seite | Der Name ist auf einer Blockliste oder als Rewrite vergeben. Prüfe die Warnung beim Portal. |
| Login klappt nicht | Ist der Benutzer beim Portal erlaubt? Konten mit Zwei-Faktor-Anmeldung brauchen den Code. Nach zu vielen Fehlversuchen kurz warten. |
| Alle Punkte bleiben grau | Die erste Prüfung läuft bis zu einer Minute nach dem Einschalten. |
