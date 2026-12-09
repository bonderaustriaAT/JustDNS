# Conditional Forwarding

*Eine englische Fassung dieser Anleitung liegt in [conditional-forwarding.md](conditional-forwarding.md).*

Mit Conditional Forwarding schickt JustDNS Anfragen für bestimmte Zonen an einen
eigenen DNS-Server statt an die normalen Upstream-Server. Typische Fälle:

- **Lokale Gerätenamen:** `nas.fritz.box`, `drucker.home.arpa` oder `*.lan` an den
  Router, damit Gerätenamen im Heimnetz auflösen.
- **Rückwärts-Auflösung:** PTR-Anfragen für dein LAN (z. B. `192.168.20.0/24`) an den
  Router. Dann zeigt JustDNS im Protokoll Namen statt nur IP-Adressen.
- **Firma, VPN, Active Directory:** eine interne Domain an den Firmen-DNS.
- **Andere DNS-Dienste:** z. B. `ts.net` an Tailscale (`100.100.100.100`).

## Einschalten

Das Modul ist standardmäßig aus. Schalte es unter **Module → Übersicht** auf der
Karte **Conditional Forwarding** ein. Danach erscheint im Menü unter *Regeln* die Seite
**Conditional Forwarding**. Beim ersten Öffnen erklärt eine kurze Anleitung in drei
Schritten, wie eine Regel funktioniert. Mit **Nicht mehr anzeigen** bleibt sie weg, auch
wenn du sie abbrichst; über **Anleitung** oben auf der Seite holst du sie zurück.

## Eine Regel anlegen

Klicke auf **+ Neue Regel**. Im Formular legst du fest:

- **Vorlage:** standardmäßig *Keine Vorlage*. Eine Vorlage (FRITZ!Box, OPNsense/pfSense,
  UniFi, Tailscale, Active Directory, Router allgemein) füllt das Formular vor; die
  Vorschau zeigt, welche Regeln entstehen. Die FRITZ!Box-Vorlage legt zwei Regeln an,
  eine für `fritz.box` und eine für die Rückwärts-Auflösung des Netzes.
- **Art:** *Domain* oder *Netz (Rückwärts)*.
  - Eine **Domain** gilt für sich selbst und alle Subdomains. Namen mit Umlauten werden
    als Punycode gespeichert.
  - Ein **Netz** gibst du als CIDR an (`192.168.20.0/24` oder ein IPv6-Präfix). JustDNS
    leitet daraus die Rückwärts-Zonen selbst ab, auch bei Netzgrenzen, die nicht auf ein
    volles Oktett fallen (ein `/20` ergibt 16 Zonen). IPv4-Netze müssen mindestens `/8`,
    IPv6-Präfixe mindestens `/16` lang sein.
- **Ziel-Server:** ein bis vier Server, die der Reihe nach probiert werden. Für jeden
  wählst du **DNS** (Adresse, optional mit Port), **DoT** oder **DoH**; bei DoT und DoH
  gehört der TLS-Name des Servers dazu, bei DoH optional der Pfad (Standard
  `/dns-query`). Jeder Server bekommt höchstens 2 Sekunden; antwortet nach insgesamt
  4 Sekunden keiner, bekommt das Gerät SERVFAIL.
- **Gilt für:** leer lassen für alle Geräte, oder auf bestimmte Geräte und Gruppen
  einschränken (z. B. nur der Firmen-Laptop fragt den Firmen-DNS).
- **Filtern:** an (Standard) bedeutet, Blocklisten, Phishing-Schutz und Zeitpläne greifen
  weiter, nur der Ziel-Server ist ein anderer. Aus bedeutet, die Anfrage geht direkt zum
  Ziel und wird nie geblockt. Protokolliert wird sie in beiden Fällen.
- **DNSSEC prüfen:** standardmäßig aus, weil private Zonen meist nicht signiert sind und
  die Prüfung sie sonst als Fehler werten würde. Schalte es nur für signierte Zonen ein.
- **Namen im Log** (nur bei Netzen): an (Standard) nutzt diese Regel, um Namen für die
  Client-Adressen im Protokoll nachzuschlagen, siehe unten.

## Welche Regel Vorrang hat

1. Die **genaueste Zone** hat Vorrang: eine Regel für `nas.fritz.box` schlägt eine für
   `fritz.box`.
2. Bei gleicher Zone hat die **genaueste Geltung** Vorrang: Gerät vor Gruppe vor alle
   Geräte. Die Reihenfolge in der Liste spielt keine Rolle.
3. **DNS-Rewrites** gehen immer vor.

## Testen

**Testen** gibt es in der Tabelle und im Formular, dort auch für eine noch nicht
gespeicherte Regel. Im Dialog trägst du einen Beispielnamen ein (vorausgefüllt mit der
Zone) und wählst optional den Typ. Das Ergebnis zeigt, ob es funktioniert, über welchen
Server und wie schnell, die gefundenen Einträge mit TTL, den Antwortcode und ob DNSSEC
geprüft wurde, dazu für jeden Ziel-Server, ob er antwortet. Gibt es eine passende
Rückwärts-Regel, steht darunter auch der Name zur Adresse. Testen darf jeder, der die
Seite sehen kann, auch Viewer; es ist auf 10 Tests pro Minute begrenzt.

## Namen im Protokoll

Gibt es eine Netz-Regel mit **Namen im Log**, fragt JustDNS im Hintergrund die Namen der
Client-Adressen aus diesem Netz ab. Im Protokoll steht dann hinter der IP der Name als
grünes Abzeichen mit dem kleinen Hinweis **PTR**. Geräte, denen du selbst einen Namen
gegeben hast, behalten ihren Namen. Abgefragt werden nur private Adressen, die Namen werden
zwischengespeichert (5 Minuten bis 24 Stunden, nicht gefundene Namen 10 Minuten) und nicht
dauerhaft gespeichert.

Die Namen erscheinen auch in der Übersicht unter **Aktivste Geräte**. Regeln, die Namen
liefern, tragen in der Liste das Abzeichen **Namen**.

Legst du eine Domain-Regel an (etwa `lan` oder `fritz.box`) und zeigt sie auf einen Server
im eigenen Netz, bietet der Editor **Auch Gerätenamen holen** an. Eingeschaltet legt
JustDNS beim Speichern zusätzlich eine Netz-Regel für das /24-Netz dieses Servers an, mit
demselben Server und **Namen im Log**. Gibt es für das Netz schon eine Netz-Regel, fehlt
der Schalter. Das Netz kannst du danach in der neuen Regel anpassen.

Weitergeleitete Anfragen erkennst du im Protokoll am Abzeichen **Weitergeleitet · Name**.
Der Entscheidungs-Trace nennt Regel und Server.

## Rechte und Cluster

Admins und Editoren bearbeiten Regeln, Viewer sehen sie nur. Im Cluster gelten die Regeln
für alle Nodes: Du pflegst sie auf der Hauptnode, die Follower übernehmen sie und sind auf
dieser Seite schreibgeschützt. Ältere Nodes während eines Updates reichen die Regeln
unverändert weiter.

## Für die technisch Neugierigen

- Die Regeln liegen in der Konfiguration (`forwarding.rules`), der Modul-Schalter unter
  `modules.conditionalForwarding.enabled`. Das normale Speichern der Einstellungen
  verändert die Regeln nie; das tun nur die eigenen Endpunkte unter `/api/forwarding`.
- Weitergeleitete Antworten werden im Cache pro Regel getrennt gehalten. Eine Regel, die
  nur für ein Gerät gilt, liefert ihre Antwort deshalb nie an ein anderes Gerät, und eine
  geänderte Regel nutzt sofort ihre neuen Server.
- Im Query-Log steht als Upstream-Server `forward:<Regelname>`. Dafür wurde das Format des
  Protokolls nicht geändert, ein Rollback bleibt also möglich.
