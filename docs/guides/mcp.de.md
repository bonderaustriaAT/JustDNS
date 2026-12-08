# MCP Connector

*Eine englische Fassung dieser Anleitung liegt in [mcp.md](mcp.md).*

Der MCP Connector gibt externen Tools wie Claude, Cursor oder GitHub Copilot **nur lesenden** Zugriff
auf dein JustDNS. Du kannst in natürlicher Sprache fragen, was im Netz passiert, ohne das Dashboard
zu öffnen.

| Was | Wie |
|---|---|
| **Zugriff** | nur lesend, keine Änderungen möglich |
| **Transport** | stdio (lokaler Prozess, kein offener Port) |
| **Token** | ein JustDNS-API-Token, Viewer reicht für die meisten Abfragen |
| **Cluster** | immer auf die Hauptnode zeigen |

## Beispiele

- „Warum kommt mein TV nicht auf Netflix?" → durchsucht das Query-Log nach geblockten Domains
- „Welche Geräte sind im Netz?" → listet alle DNS-Clients mit Richtlinien
- „Verdächtige Aktivität heute?" → prüft NRD-Treffer, Phishing-Blocks, Anomalien
- „Welche Blocklisten hab ich und wie groß?" → Abos mit Domain-Anzahl
- „Laufen meine Zertifikate ab?" → ACME/TLS-Status

## Einrichtung

### 1. API-Token erzeugen

Öffne **Konto → API-Tokens** und lege einen neuen Token an. Ein **Viewer**-Token
reicht für die meisten Abfragen. Für Cluster-Status, Zertifikate, Audit-Log und Systemlogs ist ein
**Admin**-Token nötig.

Nach dem Erstellen zeigt die UI direkt einen kopierbereiten MCP Connector Config-Block an.

### 2. MCP-Client konfigurieren

#### Claude Desktop / Claude Code

Füge in die MCP-Konfiguration ein:

```json
{
  "mcpServers": {
    "justdns": {
      "command": "npx",
      "args": ["-y", "justdns-mcp"],
      "env": {
        "JUSTDNS_URL": "http://<deine-justdns-ip>:8080",
        "JUSTDNS_TOKEN": "<dein-api-token>"
      }
    }
  }
}
```

#### Cursor / andere MCP-Clients

Gleiche Konfiguration — wo sie hingehört, steht in der Doku deines Clients.

### 3. Cluster

Im Cluster zeigt die URL immer auf die **Hauptnode**. Der MCP Connector funktioniert auf Einzelinstanzen
und im Cluster, aber der Zugriff läuft im Cluster immer über die Hauptnode.

### Schnellzugriff

Den MCP Connector findest du auch per **Strg+K** (bzw. Cmd+K) in der Suchleiste.

## Verfügbare Tools

### Dashboard

| Tool | Beschreibung |
|---|---|
| `get_overview` | Queries, Blocks, Block-Rate, Top-Domains, aktive Clients |
| `get_stats_day` | Query-Statistik nach Stunde |
| `get_top_domains` | Meistgefragte und meistgeblockte Domains |
| `get_resolvers` | Upstream-Resolver: Latenz und Erfolgsrate |
| `get_activity` | Query-Volumen im Zeitverlauf |
| `get_stats_clock` | Verteilung nach Tageszeit |

### Queries

| Tool | Beschreibung |
|---|---|
| `search_queries` | Query-Log durchsuchen (nach Client, Domain, Status, Land, ASN) |
| `get_query_trace` | Auflösungs-Trace einer Abfrage |
| `get_query_history` | Query-Verlauf für eine Domain oder einen Client |
| `classify_domain` | Wie würde JustDNS eine Domain einstufen? |

### Clients und Listen

| Tool | Beschreibung |
|---|---|
| `get_clients` | Alle DNS-Clients mit Richtlinien |
| `get_lists` | Block-/Allow-Listen und Abos |
| `get_lists_hits` | Treffer-Statistik pro Blockliste |

### Privacy

| Tool | Beschreibung |
|---|---|
| `get_privacy_trackers` | Erkannte Tracking-Domains |
| `get_privacy_networks` | Tracking-Netzwerke |
| `get_privacy_graph` | Tracker-Verbindungsgraph |

### DNS

| Tool | Beschreibung |
|---|---|
| `get_dnssec` | DNSSEC-Validierungsstatistik |
| `get_phishing` | Phishing-Erkennung: Marken-Imitationen |
| `get_forwarding` | Conditional-Forwarding-Regeln |
| `get_rewrites` | Service-basierte Blockierung |
| `get_settings` | Aktuelle Konfiguration |

### Cluster

| Tool | Beschreibung |
|---|---|
| `get_cluster_status` | HA-Status und Sync (Admin) |
| `get_cluster_health` | Node-Erreichbarkeit und Sync-Lag (Admin) |
| `get_cluster_stats` | Aggregierte Statistik aller Nodes |
| `get_nodes` | Alle Cluster-Nodes mit Status |

### Module

| Tool | Beschreibung |
|---|---|
| `get_zones` | Lokale DNS-Zonen (JustZone) |
| `get_proxy` | Reverse-Proxy-Konfiguration (JustPort) |
| `get_proxy_status` | Proxy-Laufzeitstatus |
| `get_acme` | ACME-Zertifikatsverwaltung (Admin) |
| `get_certs` | TLS-Zertifikate und Ablauf (Admin) |
| `get_connect` | SSH-Verbindungen (JustConnect) |
| `get_home` | JustHome-Dashboard-Portale |
| `get_home_status` | Portal-Erreichbarkeit |

### System

| Tool | Beschreibung |
|---|---|
| `get_tls` | TLS/DoT/DoH-Konfiguration |
| `get_system_logs` | Systemlogs (Admin) |
| `get_audit_log` | Audit-Log: wer hat wann was geändert (Admin) |
| `get_diagnostics` | Version, Laufzeit, RAM, CPU (Admin) |
| `get_update_status` | Verfügbare Updates (Admin) |
| `get_integration` | Aktivierte Module |
| `get_support_status` | Erkannte Probleme und Warnungen (Admin) |
| `get_access_requests` | Ausstehende Client-Zugriffsanfragen (Admin) |

Tools mit **(Admin)** brauchen einen Admin-Token, alle anderen funktionieren mit Viewer.

## Voraussetzungen

- Node.js 18+
- JustDNS-Instanz mit API-Token
