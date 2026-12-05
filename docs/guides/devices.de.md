# Geräte

*Eine englische Fassung dieser Anleitung liegt in [devices.md](devices.md).*

Dein Netzwerk spricht in IP-Adressen — `192.168.20.37`, `192.168.20.41` — die auf
einen Blick nichts sagen. Die Seite **Geräte** lässt dich diesen Adressen sprechende
Namen geben, sodass Übersicht und Protokoll *„Wohnzimmer-TV“* statt einer Zahl
zeigen. Ein Gerät zu benennen ist außerdem der erste Schritt, um ihm eigene
[Filterregeln](policies.de.md) zu geben.

## Die Geräteliste

Öffne **Geräte**. Zuerst kommen die [Gruppen](policies.de.md); darunter folgt der
Bereich **Geräte** mit dem Formular zum Hinzufügen und der zugeklappten Liste
**Benannte & gesehene Geräte** (zum Öffnen anklicken). Die Liste enthält zwei Arten
von Zeilen, die zuletzt gesehenen zuerst:

- **Benannte Geräte**, die du angelegt hast.
- **Gesehene, aber unbenannte Clients** — Adressen, die zuletzt DNS-Abfragen gestellt
  haben, aber noch keinen Namen haben. Jede zeigt eine **Zuletzt gesehen**-Zeit, eine
  **Anfragezahl** und einen Punkt, der leuchtet, wenn der Client **gerade aktiv** ist.

So liest sich die Seite wie „Was ist gerade in meinem Netzwerk“.

## Die meistgefragten Domains eines Geräts

Bei jeder Zeile — ob benanntes Gerät oder gesehener Client — gibt es die
Schaltfläche **Top-Domains**. Sie klappt direkt unter der Zeile die **meistgefragten
Domains der letzten 24 Stunden** für genau dieses Gerät auf, die häufigste zuerst,
jeweils mit der Anzahl der Abfragen. So siehst du auf einen Blick, womit ein Gerät am
meisten spricht — etwa um ein auffälliges IoT-Gerät einzuordnen oder zu prüfen, was
auf dem Tablet der Kinder am häufigsten nachgefragt wird. Hat ein Gerät in den letzten
24 Stunden nichts gefragt, bleibt die Liste leer. (Für einen **CIDR-Bereich** gibt es
die Schaltfläche nicht — die Top-Domains werden je exakter Client-Adresse geführt.)
In sehr großen Netzen merkt sich JustDNS pro Stunde höchstens 10.000 Einträge aus
Gerät und Domain, die aktivsten Geräte zuerst. Bei wenig aktiven Geräten kann die Liste
dann kürzer ausfallen.

## Ein Gerät benennen

1. Klick **Benennen** bei einem unbenannten Client (das füllt seine Adresse vor), oder
   tippe eine Adresse ins Feld **IP oder Bereich** oben.
2. Gib einen **Namen** ein (z. B. *Wohnzimmer-TV*).
3. Wähle eine **Art** (Handy, Laptop, Fernseher, …) — das setzt nur ein kleines Symbol.
4. Füge optional eine **Notiz** hinzu (z. B. *Kinderzimmer*).
5. Klick **Hinzufügen**.

Ab jetzt erscheint diese Adresse überall in JustDNS mit Namen, und auch die
Protokollsuche findet sie über den Namen.

## Einen ganzen Bereich benennen

Statt einer einzelnen Adresse kannst du einen **CIDR-Bereich** eintragen, z. B.
`192.168.30.0/24` mit Namen *Gast-WLAN*. Jede Adresse in diesem Bereich löst zum
Namen auf — praktisch für ein Gastnetz oder ein IoT-VLAN. Hat eine einzelne Adresse
*innerhalb* des Bereichs einen eigenen benannten Eintrag, gewinnt die exakte Adresse.

## Bearbeiten oder entfernen

- **Bearbeiten** lässt dich Adresse, Name, Art, Notiz, [Gruppe und Regeln](policies.de.md)
  ändern; **Aktualisieren** speichert.
- **Entfernen** (nach der Rückfrage *Gerät löschen?*) macht aus dem Gerät wieder eine
  unbenannte Sichtung, es stoppt die Abfragen nicht, es vergisst nur den Namen,
  zusammen mit seiner Gruppen-Zuordnung und seinen eigenen Regeln.

## Gut zu wissen

- „Gerade aktiv“ heißt, eine Abfrage wurde innerhalb des **Aktiv-Fensters** gesehen,
  das du unter [Einstellungen](settings.de.md) ändern kannst (Standard 5 Minuten).
- Ein Name ist Pflicht; eine Adresse muss eine gültige IPv4- oder IPv6-Adresse oder ein
  CIDR-Bereich sein (`/0` bis `/32` für IPv4, `/0` bis `/128` für IPv6).
- Benannte Geräte stecken in deiner [Sicherung](backup.de.md).

---

## Für die technisch Neugierigen

Gerätenamen sind eine **Lese-Angelegenheit**: Protokoll und Statistik lösen die
Quell-IP eines Clients erst bei der Anzeige zu einem Namen auf, über einen Resolver,
der aus einem Schnappschuss deiner Geräteliste gebaut wird. Es gibt keinen
Namens-Lookup pro Abfrage auf dem Hot-Path. Das *Ziel* eines Geräts wird normalisiert
und kanonisch gespeichert (eine maskierte CIDR-Basis, eine kanonische IP), sodass
Datei und UI genau das zurückspielen, was der Matcher nutzt. Die Zuordnung eines
Clients zu einem Gerät nutzt Longest-Prefix, also schlägt ein exaktes `/32` jeden
Bereich und ein `/24` schlägt ein `/16` — dieselbe Mechanik, die auch die
[Richtlinien](policies.de.md) nutzen, um zu entscheiden, welche Regeln gelten. Ein
Client, der JustDNS als IPv4-gemappte IPv6-Adresse erreicht (`::ffff:192.168.20.10`,
üblich bei Dual-Stack-Sockets), trifft den reinen IPv4-Eintrag, und ein Eintrag in
dieser gemappten Form trifft den IPv4-Client.
