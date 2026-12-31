# JustHome

*Eine englische Fassung dieser Anleitung liegt in [justhome.md](justhome.md).*

JustHome baut Startseiten für dein Heimnetz: eine Seite mit allen Diensten, die es bei
dir gibt, etwa Nextcloud, Jellyfin, Home Assistant oder der Drucker. Du kannst mehrere
Portale anlegen, zum Beispiel eines für die Familie und eines nur für Admins.

- Jedes Portal hat **eine eigene Adresse**, zum Beispiel `home.justdns`. JustDNS legt den
  DNS-Eintrag dafür selbst an, du musst keinen Rewrite pflegen.
- Ein Portal ist **öffentlich im Heimnetz** oder **nur mit Login** erreichbar.
- Gestaltet wird **direkt auf der Seite**: Kacheln in Gruppen ziehen, Größe wählen, bis
  zu 6 Lieblingsdienste ins **Dock** legen, Hintergrund und Glas einstellen.
- Auf Wunsch zeigt jede Kachel, ob der Dienst gerade **erreichbar** ist. Das ist der
  einzige Live-Wert, Systemwerte wie Festplatte oder CPU zeigt JustHome bewusst nicht.

## Einschalten

Schalte das Modul unter **Module → Übersicht** auf der Karte **JustHome** ein.
Danach erscheint die Seite **JustHome** im Menü. Portale anlegen
und ändern dürfen nur Admins, alle anderen sehen sie nur.

## Portal gestalten

Auf der Seite **JustHome** öffnet **Bearbeiten** an der Portal-Karte die Portal-Seite im
Bearbeitungsmodus. Die Kacheln wackeln, solange du gestaltest.

- **Halten und ziehen** ordnet Kacheln, Gruppen und das Dock. Eine Kachel aufs Dock
  ziehen legt sie dort ab, aus dem Dock herausziehen nimmt sie wieder heraus.
- **Gruppen frei anordnen**: Die Seite liegt auf einem unsichtbaren Raster mit 12 Spalten.
  Eine Gruppe am Griff (⠿) packen und irgendwo ablegen, auch in leere Bereiche. Beim
  Ziehen erscheint das Raster, die Gruppe rastet ein. Liegt dort schon eine Gruppe, rutscht
  sie nach unten. Lücken bleiben, wo du sie lässt.
- **Breite**: Die Ecke unten rechts einer Gruppe zieht sie 3 bis 12 Spalten breit. Breite
  Gruppen zeigen mehrere Kacheln nebeneinander. Die Höhe richtet sich nach dem Inhalt.
- Auf schmalen Bildschirmen (Handy, kleines Tablet) und während einer Suche stehen die Gruppen untereinander, in der
  Reihenfolge des Rasters von oben links nach unten rechts. Bestehende Portale ohne
  gespeicherte Anordnung werden beim ersten Öffnen automatisch in drei Spalten verteilt.
  Im Cluster zuerst alle Nodes aktualisieren: ältere Nodes kennen die Anordnung nicht und
  können sie sonst verwerfen.
- **Antippen** einer Kachel öffnet ihr Menü: Größe (klein, mittel, groß),
  Erreichbarkeit prüfen, Name, Adresse, Zeile, Symbol, Farbe, Im Dock und Entfernen.
- Gruppennamen änderst du direkt im Titel. **Gruppe** legt eine neue an.
- **Hinzufügen** öffnet die Galerie mit den Diensten, die JustDNS in deinen DNS-Rewrites
  gefunden hat, und einem Feld für eine eigene Adresse.
- **Hintergrund und Stil**: Berge, See, Dünen, Wald, Ruhig oder ein eigenes Foto,
  Unschärfe und Deckkraft des Glases, hell oder dunkel (wie das Gerät, nach Uhrzeit oder
  fest).
- Ein Klick auf **Foto** ohne eigenes Bild öffnet die Dateiauswahl. Ist schon ein Foto
  gesetzt, stehen darunter **Foto austauschen** und **Foto entfernen**. Nach dem Entfernen
  schaltet der Hintergrund auf Berge zurück.
- Nach dem Entfernen gibt es **Rückgängig**. **Vorschau** zeigt die Seite ohne
  Bearbeitungsleiste, **Fertig** speichert, **Abbrechen** verwirft nach einer Rückfrage.

Name, Adresse und wer das Portal öffnen darf stellst du an der Portal-Karte unter
**Einstellungen** ein. Dort lässt sich das Portal auch löschen.

## Wie die Adresse funktioniert

Du musst nichts eintragen. Jede Portal-Adresse endet auf `.justdns`, so ist klar, dass sie
von JustDNS kommt. Das erste Portal heißt `home.justdns`, jedes weitere bekommt einen Namen
aus seinem Titel, etwa `familie.justdns`. Den Teil vor `.justdns` kannst du unter
**Einstellungen** am Portal ändern, die Endung bleibt fest. Benennst du das Portal um, bleibt die
Adresse gleich. Ältere Adressen wie `home.lan` stellt das Update von selbst auf `.justdns`
um.

JustDNS beantwortet die Adresse mit **seiner eigenen IP** und liefert die Seite selbst
aus, auf Port 80 (HTTP) und 443 (HTTPS). Das ist derselbe Dienst wie beim
Modul-Webserver; es startet kein zusätzlicher Webserver. Die eigene IP
erkennt JustDNS automatisch.

- Die Geräte müssen JustDNS als DNS-Server nutzen, sonst kennen sie die Adresse nicht.
- Gibt es für die Adresse schon einen eigenen [DNS-Rewrite](rewrites.de.md), hat der
  Rewrite Vorrang, und JustHome zeigt eine Warnung beim Portal. Neue Adressen weichen solchen
  Namen von selbst aus.
- Bei Diensten reicht die Adresse ohne `http://`, etwa `nas.lan:5000`. JustHome ergänzt
  `http://` selbst.
- Tippe die Adresse mit `http://` davor ein, also `http://home.justdns`. Ohne `http://`
  suchen manche Browser nach dem Wort, statt die Seite zu öffnen.
- Für Namen wie `home.justdns` gibt es kein öffentliches Zertifikat. Ein eigenes Zertifikat
  für eine echte Domain passt auch nicht, weil die Adresse immer auf `.justdns` endet. HTTPS
  gibt es über die JustDNS-CA, siehe unten.

## HTTPS mit lokalem Zertifikat

Unter **Einstellungen** am Portal schaltest du **HTTPS mit lokalem Zertifikat** ein. Das
Portal bekommt dann ein Zertifikat der JustDNS-CA, derselben CA wie bei
[JustPort](justport.de.md), und ist unter `https://home.justdns` erreichbar.

- Sobald das Zertifikat da ist, leitet JustDNS Aufrufe über `http://` auf `https://`
  weiter, auch die Anmeldung am Portal. Bis dahin läuft das Portal weiter über `http://`.
- Gibt es noch keine CA, legt die Hauptnode sie an: sofort, wenn du dort speicherst, sonst
  spätestens nach einer Stunde. Das Zertifikat des Portals wird automatisch erneuert.
- Die Geräte vertrauen dem Zertifikat erst, wenn die JustDNS-CA einmal installiert ist.
  Der Download steht direkt in den Portal-Einstellungen, als `.crt` und als `.pem`; die
  Anleitung je Gerät steht bei den Zertifikaten. Es ist dieselbe CA wie dort. JustPort muss
  dafür nicht eingeschaltet sein.
- Schaltest du HTTPS wieder aus, läuft das Portal wieder über `http://` und das Zertifikat
  wird gelöscht.
- Im HA-Cluster gilt der Schalter auf allen Nodes, die CA ist dieselbe. Ältere Nodes
  reichen den Schalter weiter, liefern das Portal selbst aber über HTTP aus.

## Eigene Domain mit öffentlichem Zertifikat

Statt der `.justdns`-Adresse kann ein Portal auch unter einer eigenen Domain erreichbar
sein, zum Beispiel `portal.example.com`. Das Zertifikat kommt dann nicht von der
JustDNS-CA, sondern von JustACME (Let's Encrypt, ZeroSSL o. Ä.).

1. Unter **Einstellungen** am Portal trägst du die Domain ein.
2. Darunter wählst du ein vorhandenes Zertifikat oder bestellst ein neues über JustACME.
3. Die Domain muss per DNS auf die IP des Nodes zeigen (A- oder CNAME-Eintrag beim
   Domain-Anbieter). JustDNS legt keinen Eintrag an, weil die Domain nicht unter
   `.justdns` liegt.

- Eigene Domain und lokales Zertifikat schließen sich gegenseitig aus: wer eine
  eigene Domain setzt, braucht kein lokales Zertifikat, und umgekehrt.
- Alle Aufrufe über `http://` werden auf `https://` weitergeleitet.
- Im HA-Cluster gilt die Domain auf allen Nodes. Jede Node löst die Zertifikatsbestellung
  selbst ein; die Nodes müssen die Domain erreichen können.
- JustACME muss eingeschaltet und ein DNS-01-Provider eingerichtet sein.

## Im HA-Cluster

Die Portale werden auf alle Nodes synchronisiert, und **jede Node liefert sie selbst aus**.
Jede Node beantwortet die Portal-Adresse mit ihrer eigenen IP. Fällt eine Node aus,
fragen die Geräte ihren zweiten DNS-Server, bekommen dessen IP und landen auf dem Portal
dieser Node. Dafür müssen die Geräte alle Nodes als DNS-Server eingetragen haben.

Eine Anmeldung an einem Portal gilt nur auf der Node, an der sie passiert ist. Nach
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

Ist bei einer Kachel **Erreichbarkeit prüfen** an, versucht JustDNS jede Minute eine
Verbindung zum Port der Adresse (80 bei `http://`, 443 bei `https://` oder der Port aus
der URL). Die Kachel zeigt dann einen grünen Punkt mit der Antwortzeit in Millisekunden
oder rot „offline“. Vor der ersten Prüfung ist der Ring gestrichelt. Kacheln ohne Prüfung
zeigen kein Statuszeichen. Oben steht, wie viele geprüfte Dienste erreichbar sind, und
ein ausgefallener Dienst wird beim Namen genannt. Geprüft wird nur,
ob der Port antwortet, nicht ob die Seite fehlerfrei lädt.

Für die ganze Seite lässt sich die Prüfung unter **Hintergrund und Stil** bei
**Erreichbarkeit** ausschalten. Dann prüft JustDNS keinen Dienst dieser Seite, und Kacheln,
Gruppen und die Zeile oben zeigen keinen Status mehr. Das passt, wenn JustDNS die Dienste
selbst nicht erreicht, etwa weil sie in einem anderen Netz liegen, die Geräte im Heimnetz
aber schon. Die Einstellungen der einzelnen Kacheln bleiben erhalten und gelten wieder,
sobald der Schalter an ist.

## Grenzen

- Bis zu 20 Portale, je 20 Abschnitte und 200 Einträge.
- Eigene Bilder werden auf 96 × 96 Pixel verkleinert, je höchstens 48 KB, zusammen
  höchstens 1 MB.
- Ein eigenes Hintergrundfoto wird im Browser verkleinert, höchstens 600 KB pro Portal
  und 2 MB für alle Portale zusammen.
- Die Portale werden mit den Einstellungen gesichert.

## Probleme lösen

| Problem | Lösung |
|---|---|
| `home.justdns` lädt nicht | Mit `http://` davor eingetippt? Nutzt das Gerät JustDNS als DNS? Ist Port 80 im Container nach außen freigegeben? Zeigt die JustHome-Seite oben eine Warnung? |
| Statt dem Portal kommt eine Fehlerseite | Der Name ist auf einer Blockliste oder als Rewrite vergeben. Prüfe die Warnung beim Portal. |
| Login klappt nicht | Ist der Benutzer beim Portal erlaubt? Konten mit Zwei-Faktor-Anmeldung brauchen den Code. Nach zu vielen Fehlversuchen kurz warten. |
| Status-Ringe bleiben gestrichelt | Die erste Prüfung läuft bis zu einer Minute nach dem Einschalten. |
| Alles „offline“, obwohl die Dienste im Browser gehen | JustDNS selbst erreicht die Dienste nicht (anderes Netz, Firewall, Docker-Netz). Erreichbarkeit unter **Hintergrund und Stil** für die Seite ausschalten. |
