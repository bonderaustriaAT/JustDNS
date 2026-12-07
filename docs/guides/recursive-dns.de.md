# Rekursive Auflösung

*Eine englische Fassung dieser Anleitung liegt in [recursive-dns.md](recursive-dns.md).*

Normalerweise leitet JustDNS jede Anfrage, die weder geblockt noch im Cache ist, an
**Upstream-Server** weiter (zum Beispiel DNS4EU oder Quad9). Mit der **rekursiven
Auflösung** fragt JustDNS stattdessen selbst: erst die Root-Server, dann die Server der
Top-Level-Domain, dann die zuständigen Nameserver der Domain. Kein fremder Resolver
steht mehr dazwischen.

## Wann lohnt sich das?

- **Kein Anbieter sieht alles.** Beim Weiterleiten landen alle deine Anfragen gesammelt
  bei einem Resolver. Rekursiv sieht jeder Nameserver nur die Anfragen für seine eigene
  Zone.
- **Unabhängig von einem Dienst.** Fällt ein Upstream-Server aus oder filtert er anders als du
  willst, betrifft dich das nicht.

Der Preis:

- **Klartext über Port 53.** Die zuständigen Nameserver sprechen fast nur unverschlüsseltes
  DNS. Dein Provider kann die Anfragen also wieder mitlesen. Der Schalter
  **Upstream verschlüsseln** wirkt nicht auf die rekursive Auflösung, nur auf die Upstream-Server
  beim Ausweichen. Rekursiv heißt unabhängiger, nicht privater als DoT.
- **Die erste Anfrage dauert länger.** Eine Domain, die noch nicht im Cache ist, braucht
  mehrere Runden (typisch 100 bis 300 ms). Danach antwortet der Cache wie gewohnt.
- **Ausgehender Port 53 muss offen sein.** Manche Netze und Provider blocken DNS an
  beliebige Server.

## Einschalten

**Einstellungen → Upstream-Server → Selbst auflösen**:

- **Rekursiv auflösen** schaltet den Modus ein. Die Änderung greift sofort, ohne Neustart.
- **Bei Fehlern auf Upstream-Server ausweichen** ist standardmäßig **aus**. Aus heißt rein
  rekursiv: Scheitert die Auflösung, bekommt das Gerät SERVFAIL. An heißt: Scheitert die
  eigene Auflösung für eine Anfrage, beantworten die Upstream-Server diese Anfrage.
  Solange die Testanfrage (siehe unten) scheitert, fragt JustDNS die Upstream-Server zuerst.

Die Upstream-Liste darunter bleibt erhalten. Mit Ausweichen aus wird sie nicht gefragt,
mit Ausweichen an dient sie als Reserve.

Alle 30 Sekunden schickt JustDNS eine Testanfrage mit einem zufälligen Namen an die
Root-Server, egal ob Ausweichen an oder aus ist. Eine einzelne kaputte Domain zählt dabei
nicht als Ausfall. Scheitert die Testanfrage zweimal in Folge, erscheint auf der Seite
**System & Diagnose** ([Anleitung](system-logs.de.md)) ein Problem „recursive resolution
failing“, klappt sie wieder, „recursive resolution recovered“. Solange alles läuft, steht
dort nichts.

Im Query-Log tragen rekursiv beantwortete Anfragen die Markierung **rekursiv**. In den
Details eines solchen Eintrags steht „Selbst aufgelöst ab den Root-Servern“, und der
Filter **Upstream-Server** bietet **Rekursiv (Root-Server)** an. Wiederholte Anfragen nach
demselben Namen kommen aus dem Cache und zeigen dann **Cache**.

In der Übersicht steht in der Karte **Antwortzeiten der Upstream-Server** bei eingeschaltetem Modus
**Rekursiv (Root-Server)** ganz oben. Upstream-Server, die in den letzten 24 Stunden geantwortet
haben, stehen darunter mit einem Hinweis: Diese Antworten stammen von vor dem Umschalten
oder vom Ausweichen. Sie fallen heraus, sobald sie älter als 24 Stunden sind.

## Lokale Namen bleiben lokal

Namen ohne Punkt (etwa `nas`) und Namen in lokalen oder reservierten Zonen schickt JustDNS
nie an die Root-Server. Mit Ausweichen aus antwortet JustDNS sofort selbst (NXDOMAIN, für
Namen ohne Punkt eine leere Antwort), mit Ausweichen an beantworten sie die Upstream-Server
(etwa dein Router). `localhost` antwortet immer mit `127.0.0.1` und `::1`. Dazu gehören unter
anderem `.local`, `.lan`, `.home`, `.internal`, `home.arpa`, `fritz.box`, `localhost`,
`.test`, `.invalid` und die Reverse-Zonen privater Netze (etwa `168.192.in-addr.arpa` oder
`100.64.0.0/10`).

Sollen solche Namen ohne Ausweichen aufgelöst werden, etwa die Geräte deines Routers, richte dafür
[Conditional Forwarding](conditional-forwarding.de.md) ein oder trage sie in
[JustZone](justzone.de.md) ein. Beides greift vor der rekursiven Auflösung.

## Was gleich bleibt

- **Filter, Listen, Richtlinien, Zeitpläne, Rewrites** wirken vor der Auflösung und
  bleiben unverändert.
- **Conditional Forwarding** geht weiter an deine eigenen DNS-Server, zum Beispiel für
  deine Tailscale-Zone.
- **CNAME-Uncloaking** und **Antwort-IP-Filter** prüfen die fertige Antwort wie bisher.
- **Hochverfügbarkeit**: Die Einstellung wird wie alle anderen auf die Nodes verteilt.
  Jede Node braucht dann ausgehenden Port 53, sonst schalte das Ausweichen ein.

## DNSSEC

Ist die [DNSSEC-Validierung](dnssec.de.md) an, prüft JustDNS im rekursiven Modus die
Signaturen selbst, ab dem eingebauten Root-Trust-Anchor. Ein Upstream-Ergebnis wird nur
noch bei Anfragen übernommen, die beim Ausweichen die Upstream-Server beantworten. Eine Antwort
mit ungültiger Signatur wird wie gewohnt als **Manipuliert** mit SERVFAIL abgewiesen, auch
eine negative. Ein solches Ergebnis löst kein Ausweichen aus.

---

## Für die technisch Neugierigen

- Die Auflösung nutzt den Recursor aus hickory-dns mit fest eingebauten Root-Hints
  (a bis m). **IPv4-Roots** werden immer genutzt. **IPv6-Roots** kommen dazu, wenn der
  Container beim Start von JustDNS eine globale IPv6-Route hat. Ohne sie fragt
  JustDNS auch keine Nameserver über IPv6, damit keine Timeouts entstehen.
- Nameserver in privaten und reservierten Netzen werden nie gefragt.
- **QNAME-Minimierung** ist an: Jeder Nameserver erfährt nur so viel vom Namen, wie er
  für seine Antwort braucht.
- **0x20** ist an: Groß- und Kleinschreibung jeder Frage ist zufällig, gefälschte Antworten
  fallen so leichter auf. Server, die die Schreibweise nicht zurückgeben, fragt JustDNS
  über TCP.
- Der Recursor hält nur einen kleinen eigenen Cache (Nameserver und Antworten, höchstens
  1 Stunde, negative 15 Minuten). Der
  normale JustDNS-Cache sitzt davor, der Speicherbedarf steigt also kaum. Einstellungen
  zu speichern leert diesen Cache nicht.
- Höchstens 128 rekursive Auflösungen laufen gleichzeitig, weitere warten höchstens
  1 Sekunde und scheitern dann (SERVFAIL, mit Ausweichen an die Upstream-Server). Je Domain
  laufen höchstens 16 gleichzeitig. Das bremst Fluten aus zufälligen Subdomains, ohne dass
  eine einzelne Domain alle anderen blockiert. Namen mit mehr als 40 Labels löst JustDNS
  nicht rekursiv auf.
- Mit Ausweichen gilt die DNSSEC-Prüfung des jeweiligen Upstream-Servers für die Anfragen, die er
  beantwortet. Nimm dafür validierende Upstream-Server.
- Eine rekursive Anfrage hat ohne Ausweichen höchstens 10 Sekunden, damit ein toter
  Nameserver nicht gleich zu SERVFAIL führt. Mit Ausweichen sind es 4 Sekunden, dann
  übernehmen die Upstream-Server. Dazu kommt bis zu 1 Sekunde Warten auf einen freien Platz.
  Die ganze Anfrage hat höchstens 12 Sekunden, mit Ausweichen 9 Sekunden.
- Die Einstellung **Auswahlmodus** (Expertenmodus) gilt im rekursiven Modus nicht: Die
  eigene Auflösung kommt zuerst, die Upstream-Server danach der Reihe nach. Scheitert die
  Testanfrage, ist die Reihenfolge umgekehrt.
- Im Query-Log und in den Berichten zählen rekursive Antworten wie Upstream-Antworten.
  Der gespeicherte Name des Upstream-Servers ist `recursive`, auch in Exporten und der API.
- Bei einem Docker-Netz mit Firewall muss ausgehend **UDP und TCP Port 53** zu
  beliebigen Zielen erlaubt sein.
