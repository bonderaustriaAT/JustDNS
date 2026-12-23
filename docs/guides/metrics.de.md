# Prometheus-Metriken

*Die englische Fassung dieses Leitfadens steht in [metrics.md](metrics.md).*

JustDNS kann seine Betriebskennzahlen — Anfragezahlen, Cache- und Listengrößen,
DNSSEC-Ergebnisse, Listener-Zustand und Latenz — unter **`GET /metrics`** im
[Prometheus](https://prometheus.io/)-Textformat bereitstellen, sodass du sie in ein
bestehendes Monitoring- und Alarmierungssystem einlesen kannst. Das ist das
maschinenlesbare Gegenstück zur Seite [System & Diagnose](system-logs.de.md).

Der Endpunkt läuft über den **Web-Port** (denselben `8080` wie das Dashboard), ein
zusätzlicher Port muss also nicht geöffnet werden.

## Einschalten

Der Endpunkt ist **standardmäßig aus**. Am einfachsten schaltest du ihn im Dashboard
ein: Öffne **Einstellungen → Netzwerk**, finde **Metrics-Token (Prometheus)**, drücke
**Token generieren**, kopiere es — es wird automatisch gespeichert. Danach ist
`/metrics` erreichbar und der Scraper muss dieses Token mitschicken. Leerst du das
Feld (**Entfernen**), ist der Endpunkt wieder aus. Das Token ändern kann nur ein Admin;
andere Rollen sehen das Feld leer. Das Token liegt bei der übrigen Konfiguration,
verschlüsselt im Ruhezustand.

Ohne gesetztes Token antwortet `/metrics` mit **404** (als gäbe es ihn nicht). Mit
Token muss ein Scraper es als `Authorization: Bearer <token>` mitschicken, sonst
kommt **401**. Ein Prometheus-Scraper kann keine Anmeldesitzung halten — deshalb hat
der Endpunkt ein eigenes Token statt der Dashboard-Konten.

### Stattdessen per Umgebungsvariable setzen

Wenn du das Token lieber nicht im Dashboard hältst, setze es als Umgebungsvariable am
Container:

```
JUSTDNS_METRICS_TOKEN=<eine lange Zufallszeichenkette>
```

Nimm einen langen, zufälligen Wert (zum Beispiel `openssl rand -hex 32`). Ein im
Dashboard gesetztes Token hat Vorrang; die Umgebungsvariable greift nur, solange kein
Dashboard-Token gesetzt ist — bestehende Installationen laufen also unverändert
weiter. Halte das Token geheim — wer es hat, kann deine Betriebskennzahlen lesen.

## Aus Prometheus abholen

```yaml
scrape_configs:
  - job_name: justdns
    metrics_path: /metrics
    authorization:
      type: Bearer
      credentials: "<dasselbe Token>"
    static_configs:
      - targets: ["dein-justdns-host:8080"]
```

## Aus node64 (oder einem ähnlichen Monitor) abholen

Manche selbstgehosteten Monitore holen JustDNS über ein kleines Zugangs-Formular statt
über eine `scrape_config` ab. node64 ist ein Beispiel; anderswo gilt das Gleiche. Worauf
es ankommt, ist die **Anmeldung**: JustDNS nutzt einen **Bearer-Token**, kein Basic-Auth.

| Feld | Was eintragen |
| --- | --- |
| Art | `Prometheus` |
| Benutzer | **leer lassen** — ein Benutzername schaltet den Client auf Basic-Auth, das JustDNS mit `401` ablehnt. Leer heißt: es wird ein Bearer-Token geschickt. |
| URL | `https://dein-justdns-host/metrics` (oder `http://dein-justdns-host:8080/metrics`) |
| Geheimnis | dein JustDNS-Metrics-Token (der Bearer-Token) |
| Fingerabdruck | optional; leer lassen, außer du willst das TLS-Zertifikat pinnen |

Viele solche Monitore zeigen nur die Metriken, die du ausdrücklich auflistest. node64
nimmt eine JSON-Liste der Reihen: `name` ist die Metrik, `title` der Anzeigename,
`rate: true` macht aus einem `*_total`-Zähler eine Rate pro Sekunde, `unit` ist die
Anzeige-Einheit, und `labels` ist ein **Objekt** (`{"label":"wert"}`, kein Array), das
eine einzelne gelabelte Reihe auswählt:

```json
[
  {"name":"justdns_queries_total","title":"Anfragen/s","rate":true},
  {"name":"justdns_cache_hits_total","title":"Cache-Treffer/s","rate":true},
  {"name":"justdns_queries_blocked_total","title":"Blockiert/s","rate":true},
  {"name":"justdns_queries_upstream_total","title":"Upstream/s","rate":true},
  {"name":"justdns_responses_nxdomain_total","title":"NXDOMAIN/s","rate":true},
  {"name":"justdns_cache_entries","title":"Cache-Einträge"},
  {"name":"justdns_active_clients","title":"Aktive Clients"},
  {"name":"justdns_query_duration_avg_ms","title":"Latenz Ø","unit":"ms"},
  {"name":"justdns_list_entries","labels":{"list":"custom"},"title":"Liste: Block"},
  {"name":"justdns_list_entries","labels":{"list":"allow"},"title":"Liste: Freigabe"},
  {"name":"justdns_listener_up","labels":{"listener":"udp"},"title":"Listener UDP"},
  {"name":"justdns_listener_up","labels":{"listener":"doh"},"title":"Listener DoH"},
  {"name":"justdns_uptime_seconds","title":"Uptime","unit":"s"}
]
```

Mögliche Label-Werte: `list` ist `allow` / `custom`; `listener` ist
`udp` / `tcp` / `dot` / `doh`. Für ein schlankeres Dashboard lass die `labels`-Zeilen
weg. Mit dem *Testen*-Knopf des Monitors prüfst du es: `200` ist Erfolg, `401` heißt
falscher Token (oder ein versehentlicher Benutzername), und `404` heißt, in JustDNS ist
noch kein Token gesetzt.

## Was bereitgestellt wird

Alle Namen tragen das Präfix `justdns_`.

| Metrik | Typ | Bedeutung |
| --- | --- | --- |
| `justdns_build_info{version}` | gauge | Immer 1; die laufende Version steht im Label. |
| `justdns_uptime_seconds` | gauge | Sekunden seit Betriebsstart des Servers. |
| `justdns_queries_total` | counter | Insgesamt bearbeitete DNS-Anfragen. |
| `justdns_cache_hits_total` | counter | Aus dem Antwort-Cache beantwortete Anfragen. |
| `justdns_queries_upstream_total` | counter | An einen Upstream-Server weitergereichte Anfragen. |
| `justdns_queries_local_total` | counter | Lokal beantwortete Anfragen (Rewrites, unterdrückte Records). |
| `justdns_queries_blocked_total` | counter | Von der Block-Engine abgewiesene Anfragen. |
| `justdns_responses_nxdomain_total` | counter | Als NXDOMAIN zurückgegebene Antworten. |
| `justdns_responses_servfail_total` | counter | Als SERVFAIL zurückgegebene Antworten. |
| `justdns_dnssec_verdicts_total{verdict}` | counter | DNSSEC-Ergebnisse nach Art (`secure`/`insecure`/`bogus`/`indeterminate`). |
| `justdns_cache_entries` | gauge | Aktuell im Antwort-Cache liegende Einträge. |
| `justdns_active_clients` | gauge | Verschiedene Client-Adressen unter den letzten 1.000 Anfragen, die diese Node beantwortet hat. |
| `justdns_list_entries{list}` | gauge | Geladene Listeneinträge nach Herkunft (`allow`/`custom`). |
| `justdns_listener_up{listener}` | gauge | Ob ein Listener bedient, `1`/`0` (`udp`/`tcp`/`dot`/`doh`). |
| `justdns_feed_last_refresh_timestamp_seconds` | gauge | Unix-Zeit der letzten Listenaktualisierung (erst vorhanden, wenn eine gelaufen ist). |
| `justdns_feed_last_refresh_success` | gauge | Ob die letzte Listenaktualisierung gelang, `1`/`0` (erst vorhanden, wenn eine gelaufen ist). |
| `justdns_query_duration_avg_ms` | gauge | Mittlere Bearbeitungszeit über den letzten Tag. |
| `justdns_query_duration_ms{quantile}` | gauge | Median und 95. Perzentil der Bearbeitungszeit über den letzten Tag. |
| `justdns_queries_by_type_total{type}` | counter | DNS-Anfragen nach Record-Typ (`A`/`AAAA`/`HTTPS`/`PTR`/`other`). |
| `justdns_blocked_by_reason_total{reason}` | counter | Blockierte Anfragen nach Grund (`blocklist`/`phishing`/`threat_ip`). |
| `justdns_blocked_by_list_total{list}` | counter | Blockierte Anfragen der letzten 24 Stunden je Liste (Abo-ID, `own` für die eigene Liste, `svc:…` für einen gesperrten Dienst; fehlt, solange keine Liste getroffen hat). |
| `justdns_nrd_hits_total` | counter | Anfragen, die als neu registrierte Domains erkannt wurden. |
| `justdns_resolver_queries_total{resolver}` | gauge | Antworten je Upstream-Server über den letzten Tag (bis zu 20 Upstream-Server; fehlt, solange kein Upstream-Server geantwortet hat). |
| `justdns_resolver_duration_ms{resolver,quantile}` | gauge | Median/p95 der Bearbeitungszeit je Upstream über den letzten Tag. |

Alle Werte gelten **je Node**: Im [Cluster](high-availability.de.md) fragst du jede Node
ab. Anfragezähler und Latenzwerte stammen aus dem Protokoll, wachsen also nur, solange
**Anfrageprotokoll** in den [Einstellungen](settings.de.md) eingeschaltet ist.

---

## Für die technisch Neugierigen

**Billig abzuholen.** Jede Zahl kommt aus denselben In-Memory-Griffen, die auch das
Dashboard liest — die laufenden Summen des Anfragespeichers, die Latenz-Zusammen­
fassung des Tages sowie die Cache-, Blocker- und Laufzeitstatus-Griffe — ein Scrape
führt also nie eine DuckDB-Abfrage aus. Die Counter zählen die eigenen Anfragen dieser Node. Beim Start werden sie aus den
noch im Log liegenden Zeilen dieser Node neu aufgebaut, ein Neustart setzt sie also
nicht auf null. Sie beginnen aber bei dem, was das Aufbewahrungsfenster noch hält, daher
kann ein Counter nach einem Neustart niedriger zurückkommen als vorher; `rate()` und
`increase()` behandeln das wie einen normalen Counter-Reset.

**Latenz ist eine Zusammenfassung, kein Histogramm.** JustDNS hält Mittel, Median und
p95 des Tages vor, nicht die rohen Buckets — die Dauer-Metriken sind daher einfache
Gauges mit genau diesen Werten (`quantile="0.5"` / `"0.95"`), kein Prometheus-
`histogram`. Du liest die Quantile also direkt ab und wendest **kein**
`histogram_quantile()` darauf an. Ein echtes Bucket-Histogramm bräuchte Buchführung je
Anfrage im Hot-Path und ist ein möglicher späterer Schritt.

**Das Token.** Es wird in konstanter Zeit verglichen, ein falsches Token lässt sich
also nicht über die Antwortzeit erraten. Der Endpunkt ist die einzige Stelle, an der
die Version einem Aufrufer ohne Anmeldesitzung gezeigt wird — deshalb ist er
abgesichert; das offene [`/api/health`](system-logs.de.md) lässt die Version bewusst
weg.
