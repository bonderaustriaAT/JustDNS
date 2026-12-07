# Zugangsanfragen

*Eine englische Fassung dieser Anleitung liegt in [access-requests.md](access-requests.md).*

Wenn jemand im Netzwerk auf einer geblockten Seite landet, bietet die
[Blockseite](block-page.de.md) jetzt einen Knopf — **Seite freigeben lassen** —, über
den er um Zugang bitten kann, statt nur gestoppt zu werden. Jede Anfrage landet in
einer Warteschlange, die du unter **System → Zugangsanfragen** abarbeitest (nur Admin). Ein
kleines Zeichen am Menüeintrag zeigt, wie viele warten.

## Was der Besucher sieht

Auf der Blockseite steht unter der Erklärung ein Knopf **Seite freigeben lassen**.
Öffnet er ihn, erscheinen ein optionales Begründungsfeld (warum er die Seite braucht)
und ein Knopf **Anfrage senden**. Nach dem Senden bestätigt die Seite mit *Anfrage
gesendet* — kein Konto, kein Login, nichts zu installieren. Freigeben kann der Besucher
nichts selbst; er fragt nur an.

Der Knopf erscheint, sobald die Blockseite weiß, welche Seite geblockt wurde: im
lokalen Modus aus der Adresse, die der Browser aufgerufen hat, im Hosted- und
Reverse-Proxy-Modus aus dem `?d=`-Wert, den die Weiterleitung mitführt. Ohne geblockte
Domain geöffnet (etwa die bloße Adresse der Blockseite) zeigt die Seite keinen Knopf. Für
einen Namen, der gar nicht geblockt ist, tut er nichts, so lassen sich keine
beliebigen Einträge unterschieben.

Grenzen schützen den öffentlichen Knopf vor Missbrauch:

- Die Begründung wird bis **280** Zeichen behalten, die Domain bis **253**.
- Ein Gerät darf höchstens **10** Anfragen pro Minute senden.
- Je Gerät bleiben höchstens **20** offene Anfragen; eine neue verdrängt die älteste
  dieses Geräts, damit es nicht alle anderen hinausdrängt.
- Die Warteschlange insgesamt behält die neuesten **500** Anfragen; darüber hinaus
  fallen die ältesten Einträge zugunsten frischer.

## Was eine Anfrage festhält

Jede Karte in der Warteschlange zeigt:

- **Die Seite** — die exakt geblockte Domain, als Überschrift.
- **Von** — das Gerät, von dem die Anfrage kam (sein Name aus deiner
  [Geräteliste](devices.de.md), und seine Gruppe, falls es eine hat). Eine Adresse,
  die JustDNS nicht als benanntes Gerät kennt, erscheint als *Unbekanntes Gerät*.
- **Wann** — wie lange die Anfrage her ist.
- **IP-Adresse** — die Client-Adresse, von der sie kam.
- **Geblockt durch** — *wodurch* die Seite gestoppt wurde: die passende eigene Liste
  bzw. das Feed, oder die Kategorie (*Werbung & Tracker*, *Malware*, *Eigene
  Liste*), mit der genauen Trefferregel, wenn sie von der Domain abweicht.
- **Begründung** — die Notiz des Besuchers, falls er eine hinterlassen hat.

## Eine Seite freigeben

Jede Karte hat einen Auswahlschalter **Freigeben für** mit drei Reichweiten, dann
**Freigeben** und **Ablehnen**:

- **Dieses Gerät** — nur das Gerät, das gefragt hat, darf die Seite künftig erreichen.
  Die Domain kommt in die eigene Freigabeliste dieses Geräts (zusammengeführt mit dem,
  was dort schon steht). Das ist die Voreinstellung.
- **Ganze Gruppe** — alle Geräte der Gruppe des fragenden Geräts dürfen sie erreichen.
  Die Domain kommt in die Freigabeliste der Gruppe. Nur verfügbar, wenn das Gerät in
  einer Gruppe ist.
- **Alle Geräte** — die Seite wird dauerhaft fürs ganze Netzwerk freigegeben. Die Domain
  landet in der **globalen Freigabeliste**. Weil das die weiteste Reichweite ist, fragt
  JustDNS vorher nach einer Bestätigung.

Eine Freigabe hat immer Vorrang vor einem Block, also löst die Seite nach der Freigabe für
die gewählte Reichweite wieder normal auf — ab der nächsten Anfrage, ohne Neustart. Das
Freigeben oder Ablehnen entfernt die Karte aus der Warteschlange; der bleibende Nachweis
ist der Freigabe-Eintrag selbst (sichtbar und umkehrbar unter [Block- & Freigabelisten](lists.de.md))
und das Audit-Protokoll.

**Ablehnen** räumt die Anfrage weg, ohne an der Filterung etwas zu ändern — für eine
Seite, die du nicht öffnen willst.

## Im Cluster

In einem [Hochverfügbarkeits-Cluster](high-availability.de.md) ist die Warteschlange
geteilt: Eine Anfrage, die auf der Node gestellt wurde, die die geblockte Anfrage
beantwortet hat (auch auf einem Follower), erreicht die Hauptnode und erscheint
innerhalb eines Sync-Intervalls auf jeder Node, und eine Freigabe oder Ablehnung
propagiert genauso. Einmal freigeben: auf der Hauptnode, wenn eine festgelegt ist
(Follower sind schreibgeschützt), sonst auf einer beliebigen Node.

## Für die technisch Neugierigen

Die Warteschlange ist ein kleiner JSON-Speicher (`access-requests.json`) auf dem
Datenträger, indexiert über eine deterministische Id aus Client-Adresse und Domain. So
frischt ein Besucher, der den Knopf malträtiert, nur einen Eintrag auf, statt Dubletten
zu stapeln. Die Blockseiten-
Listener schreiben über eine Senke hinein, die zuerst die Policy-Engine
(`PolicyEngine::explain`) für genau dieses Gerät und diesen Namen erneut befragt: Eine Anfrage
wird nur aufgezeichnet, wenn der Name für dieses Gerät wirklich geblockt ist — daraus
werden auch Gerät, Gruppe, Kategorie und passende Liste gefüllt. Die Admin-API
(`/api/access-requests`, admin-gated) listet die Warteschlange und gibt einen Eintrag
frei oder weist ihn ab; eine Freigabe bildet die Reichweite auf den passenden
Freigabe-Mechanismus ab — globale Freigabeliste, `PolicyDelta` des Geräts oder der
Gruppe — und führt die Domain in die bestehende Policy ein, sodass nichts anderes
verloren geht. Der Speicher spiegelt die übrigen JustDNS-Speicher (atomares Schreiben,
On-Change-Hook) und reitet damit auf dem bestehenden HA-Ledger-Merge mit
Last-Writer-Wins und Tombstones.
