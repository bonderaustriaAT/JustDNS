# Statistik

*Die englische Fassung dieses Leitfadens steht in [stats.md](stats.md).*

Die Seite **Statistik** zeigt DNS-Auswertungen und Trends des gewählten Zeitraums auf
einen Blick: Anfragenvolumen, Cache-Quote, Blockierungen, Upstream-Anfragen, Latenz,
die aktivsten Geräte und Domains sowie die Verteilung nach Abfragetyp und
Blockierungsgrund. Der Zeitraum ist oben umschaltbar: **24 h**, **7 Tage**,
**14 Tage**, **30 Tage** oder ein eigener **Zeitraum**.

## Eckzahlen (KPI-Karten)

Oben stehen sechs Kennzahlen:

- **Anfragen gesamt**: alle DNS-Anfragen im Zeitfenster.
- **Geblockt**: davon durch Blockliste, Phishing-Schutz oder Threat-IP-Filter abgelehnt,
  mit Prozentanteil.
- **Cache-Treffer**: Anfragen, die aus dem Antwort-Cache bedient wurden, mit
  Prozentanteil.
- **Upstream-Anfragen**: Anfragen, die wirklich an einen Upstream gegangen sind, mit
  Prozentanteil. Cache-Treffer, geblockte Anfragen sowie Anfragen, die aus einer lokalen
  Zone oder per Rewrite beantwortet wurden, zählen nicht dazu.
- **Aktive Geräte**: Clients, die im Zeitfenster mindestens eine Anfrage gestellt haben.
- **Median-Latenz**: die mittlere Bearbeitungszeit in Millisekunden.

Jede Karte hat ihren eigenen kleinen Verlauf. Beim Fahren mit der Maus über den Verlauf
erscheinen Uhrzeit und Wert der jeweiligen Stelle. **Aktive Geräte** und
**Median-Latenz** zeigen dabei ihren eigenen Verlauf und nicht mehr den der Anfragen.

Unter der Zahl steht bei **Anfragen gesamt**, **Geblockt**, **Cache-Treffer** und
**Upstream-Anfragen** ein Vergleich zum Vorzeitraum, je nach gewähltem Zeitfenster
gegenüber dem **Vortag**, der **Vorwoche** oder dem gleich langen **Vorzeitraum**.
**Aktive Geräte** und **Median-Latenz** zeigen keinen Vergleich, weil sich für diese
beiden Werte kein sauberer Vergleich bilden lässt.

## Zeitverlauf

Der Zeitverlauf nutzt die volle Breite der Seite und passt sich der Fenstergröße an.
Er zeigt drei Serien gleichzeitig: **Anfragen**, **Cache-Treffer** und **Geblockt**.
Über dem Diagramm steht eine Legende mit diesen drei Serien und ihren Farben. Das
Raster richtet sich nach der Länge des Zeitraums und steht ebenfalls über dem Diagramm
(zum Beispiel `Raster 15 Minuten`).

Beim Fahren mit der Maus läuft ein Hinweis mit und zeigt die Werte aller drei Serien
zum jeweiligen Zeitpunkt. Die Bedienung geht auch per Tastatur: den Verlauf fokussieren,
dann mit den Pfeiltasten links und rechts durch die Zeitpunkte gehen, `Escape` schließt
den Hinweis.

Hinweis für Cluster: ältere Knoten liefern die neuen Werte noch nicht. Für diese Knoten
fällt die Oberfläche auf 0 zurück, es erscheinen also flache Nulllinien im Verlauf und
Kennzahlen mit 0, bis der Knoten aktualisiert ist.

## Die vier Donut-Karten

Nebeneinander stehen **Abfragetypen**, **Blockierungsgründe**, **Blocklisten** und
**Blockanteil**, jeweils
als Donut mit Legende daneben. Die Legende nennt je Eintrag Farbe, Namen und Anteil in
Prozent. Fährst du über ein Segment oder eine Legendenzeile, treten die übrigen zurück und
die Mitte des Donuts zeigt Namen und Anteil. Eine Karte, zu der es keine Daten gibt, zeigt
den Hinweis auf den leeren Zeitraum.

### Abfragetypen

Die Verteilung der DNS-Abfragen nach Record-Typ (A, AAAA, HTTPS, PTR usw.), die acht
häufigsten.

### Blockierungsgründe

Aufschlüsselung der blockierten Anfragen nach Kategorie:

- **Blockliste**: durch eine Name-Blockliste abgelehnt.
- **Phishing**: durch den Phishing-Schutz erkannt.
- **Threat-IP**: die aufgelöste Adresse stand auf einer IP-Blockliste.
- **Warnung**: der Phishing-Schutz hat nur gewarnt, die Antwort wurde ausgeliefert.

### Blocklisten

Welche Liste wie viele Treffer im gewählten Zeitraum hatte, die acht größten. Abonnierte
Listen und gesperrte Dienste stehen mit ihrem Namen, deine eigenen Sperren unter **Eigene
Liste**. Hat eine Liste keinen Namen, steht dort ihre gekürzte ID; der vollständige Wert
erscheint, wenn du auf der Zeile stehen bleibst.

### Blockanteil

Wie viel Prozent aller Anfragen im gewählten Zeitraum blockiert wurden: **Geblockt** gegen
**Durchgelassen**. Derselbe Wert steht als Zahl in der Kennzahl **Geblockt** oben auf der
Seite.

## Top geblockte Domains / Top-Geräte

Listen der am häufigsten blockierten Domains und der aktivsten Geräte, jeweils mit
Anfragenzahl. Zu jeder Zeile gehört ein Anteilsbalken, der die Zeile ins Verhältnis zum
höchsten Wert der jeweiligen Liste setzt.

## Prometheus-Metriken

Zusätzlich exportiert `/metrics` neue Counter:

| Metrik | Labels | Beschreibung |
|--------|--------|-------------|
| `justdns_queries_by_type_total` | `type` (A, AAAA, HTTPS, PTR, other) | Anfragen nach Record-Typ |
| `justdns_blocked_by_reason_total` | `reason` (blocklist, phishing, threat_ip) | Blockierungen nach Grund |
| `justdns_blocked_by_list_total` | `list` (Abo-ID, own, svc:...) | Blockierungen je Blockliste (24 h) |
| `justdns_nrd_hits_total` | - | NRD-Treffer (Newly Registered Domains) |

## API-Endpunkte

| Pfad | Parameter | Beschreibung |
|------|-----------|-------------|
| `GET /api/stats/query-types` | `from`, `to`, `node` | Abfragetyp-Verteilung |
| `GET /api/stats/block-reasons` | `from`, `to`, `node` | Blockierungsgrund-Verteilung |
| `GET /api/stats/window-figures` | `from`, `to`, `node` | Aktive Geräte und Median-Latenz über den ganzen Zeitraum |

Die ersten beiden liefern JSON-Arrays, sortiert nach Häufigkeit absteigend.
`window-figures` liefert ein Objekt mit `activeClients` und `medianMs`. Beide Werte
sind genähert, damit auch lange Zeiträume ohne hohen Speicherbedarf auswertbar bleiben.
