# Richtlinien pro Gerät & Gruppe

*Eine englische Fassung dieser Anleitung liegt in [policies.md](policies.md).*

Standardmäßig filtert JustDNS jedes Gerät im Netzwerk gleich. **Richtlinien** ändern
das: Ein einzelnes Gerät oder eine ganze **Gruppe** von Geräten kann eigene Regeln
zusätzlich zur globalen Vorgabe bekommen — strenger für das Kinder-Tablet, lockerer
fürs Arbeits-Notebook.

Verwaltet wird das alles auf der Seite **Geräte**.

## Was du je Gerät oder Gruppe einstellen kannst

- **Welche Sperrlisten an sind.** Schalte jede eingebaute Kategorie (angezeigt als
  *Werbung & Tracker* und *Schadsoftware*) oder jedes Sperrlisten-Abo **an** oder
  **aus**: nur für diesen Bereich. Auch global ausgeschaltete Abos stehen hier, damit
  du eine Liste nur für einen Bereich einschalten kannst. Erlauben-Feeds und
  IP-Sperrlisten gelten immer für alle und erscheinen hier nicht.
- **Welche [Dienste](blocked-services.de.md) gesperrt sind**, mit denselben drei
  Zuständen.
- **Immer erlauben** — bestimmte Domains werden hier nie geblockt, auch wenn eine
  Liste sie blocken würde.
- **Immer sperren** — bestimmte Domains werden hier immer geblockt, auch wenn sonst
  nichts sie blocken würde.
- **Länder beobachten / Netze (ASN) beobachten**: Antworten, die in eines davon
  auflösen, werden im Protokoll markiert und können einen Alarm auslösen. Nur eine
  Markierung, sie sperrt nichts (siehe [Weltkarte](world-map.de.md)).

Eine **Freigabe gewinnt immer über eine Sperre**, überall. Steht ein Name auf einer
„Immer erlauben“-Liste, wird er aufgelöst — Punkt.

## Wie sich die Regeln stapeln (Vererbung)

Stell dir drei Ebenen vor, jede baut auf der darüber auf:

```
Globale Vorgabe   ← Einstellungen + Listen: gilt für alle
      │  (eine Gruppe ändert nur, was sie will)
   Gruppe          ← z. B. „Kinderzimmer“
      │  (ein Gerät ändert nur, was es will)
   Gerät           ← z. B. „Wohnzimmer-Tablet“
```

- Die **globale Vorgabe** ist das, was du unter [Einstellungen](settings.de.md) (die
  Schalter für Werbung und Schadsoftware) und [Listen](lists.de.md) (deine Feed-Abos
  und manuellen Einträge) festlegst.
- Eine **Gruppe** erbt die globale Vorgabe und ändert nur, was abweicht.
- Ein **Gerät** erbt seine Gruppe (oder, ohne Gruppe, die globale Vorgabe) und
  ändert nur, was abweicht.

Du gibst also nie alles neu ein — du stellst auf jeder Ebene nur den Unterschied
ein. Ein Gerät ohne Gruppe und ohne eigene Regeln verhält sich wie der benannte
[Bereich](devices.de.md#einen-ganzen-bereich-benennen), in dem es liegt, sofern dieser
eine Gruppe oder Regeln hat, und sonst wie die globale Vorgabe.

## Schritt für Schritt

### Eine Gruppe anlegen

1. Öffne die Seite **Geräte**.
2. Der Bereich **Gruppen** steht oben, über der Geräteliste.
3. Tippe einen Namen ein (z. B. *Kinderzimmer*) und klick **Gruppe anlegen**.

Die Gruppe startet identisch zur globalen Vorgabe. Klick **Bearbeiten**, um ihr
Regeln zu geben.

### Einem Gerät eigene Regeln geben

1. Öffne auf der Seite **Geräte** die Liste **Benannte & gesehene Geräte**, finde das
   Gerät und klick **Bearbeiten**. Nur benannte Geräte haben **Bearbeiten**; ein
   unbenannter Client zeigt stattdessen **Benennen** (siehe [Geräte](devices.de.md)),
   also benenne es zuerst.
2. **Gruppe** — ordne das Gerät optional einer Gruppe zu.
3. **Sperrlisten** — jede Liste zeigt drei Knöpfe:
   - **Erben** — nimm, was der Elternbereich entschieden hat (die Beschriftung zeigt,
     ob das an oder aus bedeutet).
   - **An** — diese Liste hier erzwingen.
   - **Aus** — diese Liste hier abschalten.
4. **Dienste**: dieselben drei Knöpfe je Dienst.
5. **Immer erlauben / Immer sperren**: Domains eintippen, eine pro Zeile.
6. Achte auf die Zeile **Hier aktiv**: Sie zeigt die Sperrlisten, die nach dem
   Zusammenfalten wirklich gelten.
7. Klick **Aktualisieren**.

### Beispiel: lockerere Regeln für ein Notebook

Deine globale Vorgabe blockt Werbung für alle, aber ein Arbeitswerkzeug streikt auf
deinem Notebook. Bearbeite das Notebook, setze **Werbung & Tracker → Aus**, und trag
die Domain des Werkzeugs zur Sicherheit unter **Immer erlauben** ein. Alle anderen
Geräte bekommen Werbung weiterhin geblockt.

### Beispiel: strengere Regeln für die Kinder

Lege eine Gruppe *Kinderzimmer* an, schalte eine zusätzliche strenge Liste für sie
**An**, und trag ein paar Spieleseiten unter **Immer sperren** ein. Ordne das Gerät
jedes Kindes der Gruppe zu. Änderst du die Gruppe einmal, folgt jedes Gerät darin.

## Gut zu wissen

- Ein Gerät wird über seine **IP-Adresse** oder über einen **Bereich** erkannt
  (siehe technischen Hinweis unten). Der genaueste Treffer gewinnt.
- Fragt ein Gerät JustDNS auch über IPv6, kommt es mit einer anderen Adresse an als
  über IPv4. Ein Eintrag für `192.168.20.10` gilt dann nicht für seine IPv6-Anfragen,
  die laufen über die globale Vorgabe. Damit Freigaben und Regeln auch dort greifen,
  leg für das IPv6-Netz einen Bereich an (etwa `2001:db8:1:2::/64`) oder gib JustDNS
  den Geräten nur per IPv4 als DNS-Server.
- Eine Gruppe zu löschen löscht ihre Geräte nicht, sie verlieren nur die Zuordnung
  und behalten ihre eigenen Regeln auf der globalen Vorgabe.
- [Zeitpläne](schedules.de.md) legen zeitabhängige Regeln über all das.
- Alles hier steckt in deiner [Sicherung](backup.de.md).
- Änderungen wirken sofort für neue Abfragen — nichts muss neu gestartet werden.

---

## Für die technisch Neugierigen

**Wie ein Client erkannt wird.** Jeder Geräte-Eintrag hat ein *Ziel*: entweder eine
einzelne IP (`192.168.20.10`) oder einen CIDR-Bereich (`192.168.30.0/24`). Kommt eine
Abfrage herein, schaut JustDNS auf die Quell-IP des Clients und wählt das
**genaueste** passende Gerät per Longest-Prefix: eine exakte IP (ein /32 oder /128)
schlägt einen Bereich, ein engerer Bereich schlägt einen weiteren. Passt nichts,
bekommt der Client die globale Vorgabe. Ein Client, der als IPv4-gemappte
IPv6-Adresse (`::ffff:192.168.20.10`) auftaucht, trifft den reinen IPv4-Eintrag, und
umgekehrt. Ein Gerät, das nur einen Namen trägt (keine Gruppe, keine Regeln), hat
keine eigene Richtlinie: Es übernimmt die Einstellungen des genauesten benannten
Bereichs um es herum, der eine Gruppe oder Regeln hat, sonst die globale Vorgabe. Ein
Gerät mit eigener Gruppe oder eigenen Regeln nutzt nur diese; Gruppe und Regeln eines
umgebenden Bereichs kommen nicht obendrauf. Ausnahme sind Freigaben: Hat das Gerät
eigene Regeln, aber keine eigene Gruppe, bleibt frei, was für den Bereich, seine Gruppe
oder deren gerade aktive Zeitpläne freigegeben ist. Ein Gerät mit eigener Gruppe erbt
keine Freigaben, so lockert ein Bereich keine strengere Gruppe. Zeitpläne für einen Bereich erreichen auch
jedes Gerät darin, und ein Zeitplan auf einem einzelnen Gerät behält die Gruppe und die
Regeln, die es von seinem Bereich bekommt.

**Wie die Vererbung aufgelöst wird.** Jeder Bereich speichert nur ein *Delta*
gegenüber dem, was er erbt:

- `listsAdded` / `listsDisabled` — Listen-IDs, die gegenüber dem Elternbereich an-
  oder ausgeschaltet werden. Eine Listen-ID ist die ID eines Sperrlisten-Abos, die
  eingebauten `ads` / `malware` oder ein Dienst als `svc:<id>`.
- `allow` / `block` — einzelne Ad-hoc-Domains.
- `watchCountries` / `watchAsns`: nur Markierungen im Protokoll, nie Teil der
  Sperr-Richtlinie.

Zur Rebuild-Zeit (beim Start und nach jeder Änderung an Listen, Gruppen, Geräten,
Zeitplänen, gesperrten Diensten oder den Werbung/Schadsoftware-Schaltern) faltet
JustDNS `global → Gruppe → Gerät` und danach die gerade offenen Zeitpläne zu **einer
fertigen Richtlinie je Gerät** plus einer globalen Richtlinie. Der
DNS-Hot-Path läuft nie durch den Vererbungsbaum — er macht einen
Longest-Prefix-Lookup des Clients und dann eine normale Erlauben/Sperren-Einordnung
gegen eine fertige Richtlinie. Deshalb kostet die Filterung pro Client keine
messbare Verzögerung.

**Reihenfolge innerhalb einer Richtlinie.** In der aufgelösten Richtlinie gilt:
zuerst die Erlauben-Menge (eine Freigabe bricht ab, der Name wird aufgelöst), dann
die Sperrquellen in fester Reihenfolge: Schadsoftware, deine eigene manuelle
Sperrliste, Sperren aus globalen Zeitplänen, Ad-hoc-Sperren der Gruppe, Sperren aus
Gruppen-Zeitplänen, Ad-hoc-Sperren des Geräts, Sperren aus Geräte-Zeitplänen, deine
aktiven Feeds, gesperrte Dienste, dann Werbung. Die erste treffende Quelle gewinnt und
ist das, was das Protokoll als Grund meldet. Die Erlauben-Menge ist die Vereinigung
aus der globalen Erlauben-Liste (manuelle Einträge plus Erlauben-Feeds), den
Erlauben-Einträgen von Gruppe und Gerät und denen jedes offenen Zeitplans, also
schlägt eine Freigabe auf jeder Ebene eine Sperre auf jeder Ebene. Ein offener
Pause-Zeitplan sperrt alles, was nicht erlaubt ist.

**Vor und nach der Richtlinie.** Ein [DNS-Rewrite](rewrites.de.md) wird beantwortet,
bevor die Richtlinie überhaupt gefragt wird, für jeden Client, und nie geblockt. Die
Fehlersuch-Pause hebt jede Sperre auf, lässt Rewrites aber unberührt. Nach dem
Eintreffen der Antwort können [CNAME-Uncloaking](settings.de.md) und
[Response-IP-Listen](lists.de.md#response-ip-listen-nach-antwort-adresse-sperren) sie
noch verwerfen.

**Warum der Cache trotzdem geteilt wird.** Sperren, Rewriting und Safe Search laufen
*vor* dem Antwort-Cache, und der Cache speichert nur echte Upstream-Antworten, die
client-unabhängig sind. Zwei Clients mit unterschiedlichen Richtlinien teilen sich
also gefahrlos einen Cache: Die Richtlinie entscheidet, *ob* ein Client für einen
Namen in den Cache greift, nicht *was* die gecachte Antwort ist.

**Dauerhaftigkeit.** Gruppen und Geräte-Deltas liegen in `clients.json` auf dem
`/data`-Volume, jedes neue Feld mit Default, sodass eine ältere Datei unverändert
lädt und eine heute geschriebene Datei auch auf einem älteren Build lädt. Sie
überleben Neustarts und Image-Updates und sind Teil von Sicherung/Wiederherstellung.
