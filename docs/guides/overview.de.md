# Die Übersicht

*Eine englische Fassung dieser Anleitung liegt in [overview.md](overview.md).*

Die **Übersicht** ist der Startbildschirm — ein Live-Dashboard dessen, was dein DNS
gerade und über den letzten Tag tut. Außer dem Pausieren des Schutzes stellst du hier
nichts ein; sie ist der Puls des Systems.

## Was du siehst

- **Schutz aktiv / Schutz pausiert**: die Statuszeile oben.
- **Schutz pausieren** (nur Admins): Blocklisten, Phishing-Schutz und NRD für
  **1 Min**, **5 Min** oder eine **eigene Dauer** in Stunden mit **Alles pausieren**
  abschalten, um einen Fehlalarm einzugrenzen. Danach läuft der Schutz von selbst
  wieder an; **Fortsetzen** beendet die Pause vorzeitig. Lokale Rewrites wirken
  während einer Pause weiter.
- **Neu in** *Version*: nach einem Update nennt eine Karte, was die neue
  Version bringt, und verlinkt dorthin. Pro Version einmal ausblendbar; eine
  Erstinstallation zeigt keine.
- **Anfragen aufgelöst** (**Gesamt**): der große Zähler, wie viele Abfragen JustDNS
  beantwortet hat, mit drei Werten daneben:
  - **Geblockt**: wie viele Abfragen gefiltert wurden.
  - **Aus dem Cache**: der Anteil der Antworten, die sofort aus dem Cache kamen statt
    aus einer frischen Upstream-Abfrage. Höher ist schneller.
  - **Aktive Geräte**: wie viele verschiedene Geräte die letzten 1.000 Abfragen
    gestellt haben.
- **Live-Rate**: Anfragen pro Sekunde oder pro Minute (**Sek.** / **Min.**),
  aktualisiert sich mit dem Verkehr, über einem Diagramm der Anfragen pro Stunde in
  den letzten 24 Stunden. Fahre über das Diagramm, um eine Stunde abzulesen.
- **Letzte 24 Stunden**: **Anfragen**, **Geblockt** und **Antwortzeit (Median)**.
- **Aktivste Clients**: die Geräte mit den meisten Abfragen der letzten 24 Stunden
  und ihr Anteil, mit Namen, wenn du sie [benannt hast](devices.de.md).
- **Resolver-Antwortzeiten**: wie gut jeder Upstream-Resolver, an den du
  weiterleitest, gerade abschneidet (siehe unten).
- **Zuletzt aufgelöst**: die neuesten Abfragen mit Gerät, Record-Typ, Art der
  Beantwortung und wie lange sie her sind.

## Antwortzeit

Die Kachel **Letzte 24 Stunden** zeigt die **Median**-Antwortzeit: die typische
Abfrage. Bei einem Cache-lastigen Setup liegt sie nahe null, weil die meisten
Antworten direkt aus dem Cache kommen. Der Median steht statt des Durchschnitts da,
damit eine langsame Abfrage dich nicht täuscht. Der langsame Rand (95. Perzentil,
p95) steht je Resolver, siehe unten.

## Resolver-Antwortzeiten

JustDNS leitet meist an mehr als einen Upstream-Resolver weiter (standardmäßig DNS4EU
und Quad9, gegeneinander gerennt). Dieser Abschnitt schlüsselt die Antwortzeit **je
Resolver** auf, sodass du siehst, welcher tatsächlich antwortet und wie schnell jeder
ist:

- Jeder Resolver steht mit Namen da — sein verschlüsselter (DoT/DoH)
  Zertifikatsname wie *dns.quad9.net* oder seine schlichte IP-Adresse — **der
  aktivste zuerst**.
- Die Hauptzahl ist die **Median**-Antwortzeit dieses Resolvers; fahre über eine
  Zeile, um auch sein **95. Perzentil** zu sehen.
- Darunter steht, wie viele Antworten dieser Resolver in den letzten 24 Stunden
  gegeben hat.

Nur Abfragen, die wirklich an einen Upstream **weitergeleitet** wurden, zählen hier —
Antworten aus dem Cache, Sperren und lokale Rewrites erreichen nie einen Resolver, auf
einer Cache-lastigen oder frisch gestarteten Instanz steht hier also womöglich wenig
oder nichts. So erkennst du schnell, ob einer deiner Resolver dauerhaft langsamer ist
als die anderen, oder bestätigst, dass ein selbst eingetragener Resolver wirklich
genutzt wird.

---

## Für die technisch Neugierigen

Die Live-Rate wird auf dem Client aus aufeinanderfolgenden Abfragen des
Statistik-Endpunkts abgeleitet, nicht serverseitig gespeichert. Die 24-Stunden-Werte
und die Antwortzeit-Perzentile werden über aufgezeichnete Abfragen im Protokoll-Store
berechnet, hängen also davon ab, dass das [Protokoll](query-log.de.md) aktiv ist. Die
24-Stunden-Antwortzeit wird über **alle** Abfragen genommen, Cache-Treffer
eingeschlossen, deshalb liest sich eine Cache-lastige Instanz schnell; der Median
steht gerade deshalb da, damit eine einzelne langsame Upstream-Abfrage die Schlagzahl
nicht aus dem Verhältnis ziehen kann.

Die Werte je Resolver werden getrennt geführt: Jede Upstream-Antwort wird beim
Aufzeichnen mit dem Resolver versehen, der sie gegeben hat, und nur Abfragen der
Quelle *Upstream* tragen einen — die Perzentile je Resolver werden also nur über die
weitergeleiteten Abfragen berechnet, nicht über die Cache-Treffer, die die
Schlagzahlen dominieren. Sie überstehen einen Neustart genauso wie die übrigen Werte,
beim Start aus dem Protokoll wiederaufgebaut.
