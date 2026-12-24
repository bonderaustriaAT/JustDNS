# Die Übersicht

*Eine englische Fassung dieser Anleitung liegt in [overview.md](overview.md).*

Die **Übersicht** ist der Startbildschirm — ein Live-Dashboard dessen, was dein DNS
gerade und über den letzten Tag tut. Außer dem Pausieren des Schutzes stellst du hier
nichts ein; sie ist der Puls des Systems.

## Was du siehst

- **Kopfzeile**: ob der Schutz aktiv ist, und in einem Satz die letzten 24 Stunden
  (Anfragen, davon geblockt, Antwortzeit im Median). Darunter **Schutz pausieren**
  (nur Admins), **Protokoll öffnen** und im Cluster, wie viele Nodes synchron sind.
- **Schutz pausieren** (nur Admins): Blocklisten, Phishing-Schutz und NRD für
  **1 Min.**, **5 Min.** oder eine **eigene Dauer** in Stunden mit **Alles pausieren**
  abschalten, um einen Fehlalarm einzugrenzen. Danach läuft der Schutz von selbst
  wieder an; **Fortsetzen** beendet die Pause vorzeitig. Lokale Rewrites wirken
  während einer Pause weiter.
- **Neu in** *Version*: nach einem Update nennt eine Karte, was die neue
  Version bringt, und verlinkt dorthin. Pro Version einmal ausblendbar; eine
  Erstinstallation zeigt keine.
- **Tagesuhr** (siehe unten): die letzten 24 Stunden als Ring, je Stunde oder
  Viertelstunde ein Strahl.
- **Aktivste Geräte** und **Am häufigsten geblockt**: für die letzten 24 Stunden oder
  für den Zeitraum, den du in der Uhr gewählt hast, mit Namen, wenn du die Geräte
  [benannt hast](devices.de.md). Ohne eigenen Namen steht dort der PTR-Name, den
  [Conditional Forwarding](conditional-forwarding.de.md) beim Router erfragt hat.
- **Zuletzt aufgelöst**: die neuesten Anfragen mit Gerät und Art der Antwort, mit
  Link ins ganze Protokoll.
- **Zahlenzeile**: Anfragen insgesamt, davon geblockt, Anteil aus dem Cache und wie
  viele Geräte in den letzten 24 Stunden aktiv waren.
- **Zuletzt geblockt**: die zuletzt geblockte Domain mit Gerät und Uhrzeit. Mit
  **Freigeben** geht sie ab sofort durch, **Im Protokoll ansehen** zeigt die Anfrage.
- **Schutz**: die vier Ebenen, die jede Anfrage prüfen (Listen, Phishing, DNSSEC,
  Privatsphäre), je mit Link zur Seite.
- **Cluster** (nur mit mehreren Nodes): Anteil der Anfragen je Node in den letzten
  24 Stunden, mit Hauptnode und Folgenodes.
- **Antwortzeiten der Upstream-Server**: wie gut jeder Upstream-Server, an den du
  weiterleitest, gerade abschneidet (siehe unten).

## Die Tagesuhr

Die Uhr zeigt immer die **letzten 24 Stunden**, nicht den Kalendertag. Oben ist
00 Uhr, der **Zeiger** steht auf jetzt. Jeder Strahl ist eine Stunde (oder eine
Viertelstunde): innen rot der geblockte Teil, außen grün der erlaubte.

- **Heute** reicht von 00 Uhr bis zum Zeiger, in voller Farbe.
- **Gestern** beginnt direkt nach dem Zeiger und läuft bis 00 Uhr. Diese Strahlen
  sind **blasser**, und die Beschriftung lautet zum Beispiel *gestern 15:00 bis
  16:00*. Nach dem Zeiger steht also nichts aus der Zukunft, sondern der Vortag.
- **Überfahren** zeigt eine Stunde in der Mitte der Uhr (Anfragen, geblockt, aus dem
  Cache, Median). **Klicken** hält sie fest, **Ziehen** wählt mehrere Stunden. Am
  Handy antippen, halten und wischen. **Zurück zu jetzt** hebt die Auswahl auf.
- Die gewählte Zeit gilt auch für **Aktivste Geräte** und **Am häufigsten geblockt**.
- Umschalten lassen sich **Stunden** oder **Viertelstunden**, im Cluster **Alle Nodes**
  oder eine einzelne Node.
- Läuft die Aufzeichnung noch keine 24 Stunden, bleiben die älteren Strahlen leer.

## Antwortzeit

Die Kopfzeile und die Tagesuhr zeigen die **Median**-Antwortzeit: die typische
Anfrage. Bei einem Cache-lastigen Setup liegt sie nahe null, weil die meisten
Antworten direkt aus dem Cache kommen. Der Median steht statt des Durchschnitts da,
damit eine langsame Anfrage dich nicht täuscht. Der langsame Rand (95. Perzentil,
p95) steht je Upstream-Server, siehe unten.

## Antwortzeiten der Upstream-Server

JustDNS leitet meist an mehr als einen Upstream-Server weiter (standardmäßig DNS4EU
und Quad9, gegeneinander gerennt). Dieser Abschnitt schlüsselt die Antwortzeit **je
Upstream-Server** auf, sodass du siehst, welcher tatsächlich antwortet und wie schnell jeder
ist:

- Jeder Upstream-Server steht mit Namen da — sein verschlüsselter (DoT/DoH)
  Zertifikatsname wie *dns.quad9.net* oder seine schlichte IP-Adresse — **der
  aktivste zuerst**.
- Die Hauptzahl ist die **Median**-Antwortzeit dieses Upstream-Servers; fahre über eine
  Zeile, um auch sein **95. Perzentil** zu sehen.
- Darunter steht, wie viele Antworten dieser Upstream-Server in den letzten 24 Stunden
  gegeben hat.

Nur Anfragen, die wirklich an einen Upstream-Server **weitergeleitet** wurden, zählen hier —
Antworten aus dem Cache, Blocks und lokale Rewrites erreichen nie einen Upstream-Server, auf
einer Cache-lastigen oder frisch gestarteten Node steht hier also womöglich wenig
oder nichts. So erkennst du schnell, ob einer deiner Upstream-Server dauerhaft langsamer ist
als die anderen, oder bestätigst, dass ein selbst eingetragener Upstream-Server wirklich
genutzt wird.

---

## Für die technisch Neugierigen

Die Live-Rate wird auf dem Client aus aufeinanderfolgenden Anfragen des
Statistik-Endpunkts abgeleitet, nicht serverseitig gespeichert. Die 24-Stunden-Werte
und die Antwortzeit-Perzentile werden über aufgezeichnete Anfragen im Protokoll-Store
berechnet, hängen also davon ab, dass das [Protokoll](query-log.de.md) aktiv ist. Die
24-Stunden-Antwortzeit wird über **alle** Anfragen genommen, Cache-Treffer
eingeschlossen, deshalb liest sich eine Cache-lastige Node schnell; der Median
steht gerade deshalb da, damit eine einzelne langsame Upstream-Anfrage die Schlagzahl
nicht aus dem Verhältnis ziehen kann.

Die Werte je Upstream-Server werden getrennt geführt: Jede Upstream-Antwort wird beim
Aufzeichnen mit dem Upstream-Server versehen, der sie gegeben hat, und nur Anfragen der
Quelle *Upstream* tragen einen — die Perzentile je Upstream-Server werden also nur über die
weitergeleiteten Anfragen berechnet, nicht über die Cache-Treffer, die die
Schlagzahlen dominieren. Sie überstehen einen Neustart genauso wie die übrigen Werte,
beim Start aus dem Protokoll wiederaufgebaut.

## Nächste Schritte

- [Geräte benennen](devices.de.md) — damit du im Protokoll siehst, welches Gerät was anfrägt
- [Listen verwalten](lists.de.md) — Blocklisten hinzufügen oder entfernen
- [Richtlinien](policies.de.md) — eigene Regeln für einzelne Geräte oder Gruppen
- [Statistik](stats.de.md) — Anfragen, Cache und Blockierungen im Zeitverlauf
