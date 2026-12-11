# Statistik

*Die englische Fassung dieses Leitfadens steht in [stats.md](stats.md).*

Die Seite **Statistik** zeigt DNS-Auswertungen und Trends der letzten 24 Stunden auf
einen Blick: Anfragenvolumen, Cache-Quote, Blockierungen, Latenz, die aktivsten Geräte
und Domains sowie die Verteilung nach Abfragetyp und Blockierungsgrund.

## Eckzahlen (KPI-Karten)

Oben stehen fünf Kennzahlen:

- **Anfragen gesamt** — alle DNS-Anfragen im Zeitfenster.
- **Geblockt** — davon durch Blockliste, Phishing-Schutz oder Threat-IP-Filter abgelehnt,
  mit Prozentanteil.
- **Cache-Treffer** — Anfragen, die aus dem Antwort-Cache bedient wurden, mit
  Prozentanteil.
- **Aktive Geräte** — Clients, die im Zeitfenster mindestens eine Anfrage gestellt haben.
- **Median-Latenz** — die mittlere Bearbeitungszeit in Millisekunden.

## Zeitverlauf

Ein Balkendiagramm zeigt die Anfragenverteilung in Viertelstunden-Intervallen
über die letzten 24 Stunden.

## Abfragetypen

Die Verteilung der DNS-Abfragen nach Record-Typ (A, AAAA, HTTPS, PTR usw.)
als horizontale Balken, sortiert nach Häufigkeit.

## Blockierungsgründe

Aufschlüsselung der blockierten Anfragen nach Kategorie:

- **Blockliste** — durch eine Name-Blockliste abgelehnt.
- **Phishing** — durch den Phishing-Schutz erkannt.
- **Threat-IP** — die aufgelöste Adresse stand auf einer IP-Blockliste.

## Top geblockte Domains / Top-Geräte

Listen der am häufigsten blockierten Domains und der aktivsten Geräte,
jeweils mit Anfragenzahl.

## Prometheus-Metriken

Zusätzlich exportiert `/metrics` neue Counter:

| Metrik | Labels | Beschreibung |
|--------|--------|-------------|
| `justdns_queries_by_type_total` | `type` (A, AAAA, HTTPS, PTR, other) | Anfragen nach Record-Typ |
| `justdns_blocked_by_reason_total` | `reason` (blocklist, phishing, threat_ip) | Blockierungen nach Grund |
| `justdns_blocked_by_list_total` | `list` (Abo-ID, own, svc:...) | Blockierungen je Blockliste (24 h) |
| `justdns_nrd_hits_total` | — | NRD-Treffer (Newly Registered Domains) |

## API-Endpunkte

| Pfad | Parameter | Beschreibung |
|------|-----------|-------------|
| `GET /api/stats/query-types` | `from`, `to`, `node` | Abfragetyp-Verteilung |
| `GET /api/stats/block-reasons` | `from`, `to`, `node` | Blockierungsgrund-Verteilung |

Beide liefern JSON-Arrays, sortiert nach Häufigkeit absteigend.
