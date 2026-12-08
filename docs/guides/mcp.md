# MCP Connector

*A German version of this guide is in [mcp.de.md](mcp.de.md).*

The MCP Connector gives external tools like Claude, Cursor or GitHub Copilot **read-only** access to
your JustDNS. You can ask in natural language what is happening on your network without opening the
dashboard.

| What | How |
|---|---|
| **Access** | read-only, no changes possible |
| **Transport** | stdio (local process, no open port) |
| **Token** | a JustDNS API token, Viewer is enough for most queries |
| **Cluster** | always point at the primary node |

## Examples

- "Why can't my TV reach Netflix?" → searches the query log for blocked domains
- "Which devices are in my network?" → lists all DNS clients with their policies
- "Any suspicious activity today?" → checks for NRD hits, phishing blocks, anomalies
- "Which blocklists do I have and how big are they?" → lists subscriptions with domain counts
- "Are my certificates about to expire?" → checks ACME/TLS certificate status

## Setup

### 1. Create an API token

Go to **Account → API Tokens** and create a new token. A **Viewer** token is enough for
most queries. For cluster status, certificates, audit log and system logs an **Admin** token is
needed.

After creating the token, the UI shows a ready-to-copy MCP Connector config block.

### 2. Configure your MCP client

#### Claude Desktop / Claude Code

Add to your MCP configuration:

```json
{
  "mcpServers": {
    "justdns": {
      "command": "npx",
      "args": ["-y", "justdns-mcp"],
      "env": {
        "JUSTDNS_URL": "http://<your-justdns-ip>:8080",
        "JUSTDNS_TOKEN": "<your-api-token>"
      }
    }
  }
}
```

#### Cursor / other MCP clients

Same configuration — check your client's docs for where to put it.

### 3. Cluster

In a cluster, always point the URL at the **primary node**. The MCP Connector works on single instances
and in clusters, but cluster access always goes through the primary.

### Quick access

You can also find the MCP Connector via **Ctrl+K** (or Cmd+K) in the search bar.

## Available tools

### Dashboard

| Tool | Description |
|---|---|
| `get_overview` | Queries, blocks, block rate, top domains, active clients |
| `get_stats_day` | Query stats by hour |
| `get_top_domains` | Most queried and most blocked domains |
| `get_resolvers` | Upstream resolver latency and success rate |
| `get_activity` | Query volume over time |
| `get_stats_clock` | Hour-of-day distribution |

### Queries

| Tool | Description |
|---|---|
| `search_queries` | Search the query log (by client, domain, status, country, ASN) |
| `get_query_trace` | DNS resolution trace for a query |
| `get_query_history` | Query history for a domain or client |
| `classify_domain` | How would JustDNS classify a domain? |

### Clients and lists

| Tool | Description |
|---|---|
| `get_clients` | All DNS clients with policies |
| `get_lists` | Block/allow lists and subscriptions |
| `get_lists_hits` | Hit stats per blocklist |

### Privacy

| Tool | Description |
|---|---|
| `get_privacy_trackers` | Detected tracking domains |
| `get_privacy_networks` | Tracking networks |
| `get_privacy_graph` | Tracker connection graph |

### DNS

| Tool | Description |
|---|---|
| `get_dnssec` | DNSSEC validation stats |
| `get_phishing` | Phishing detection: brand impersonation |
| `get_forwarding` | Conditional forwarding rules |
| `get_rewrites` | Service-based blocking |
| `get_settings` | Current configuration |

### Cluster

| Tool | Description |
|---|---|
| `get_cluster_status` | HA status and sync (admin) |
| `get_cluster_health` | Node reachability and sync lag (admin) |
| `get_cluster_stats` | Aggregated stats across all nodes |
| `get_nodes` | All cluster nodes with status |

### Modules

| Tool | Description |
|---|---|
| `get_zones` | Local DNS zones (JustZone) |
| `get_proxy` | Reverse proxy configuration (JustPort) |
| `get_proxy_status` | Proxy runtime status |
| `get_acme` | ACME certificate management (admin) |
| `get_certs` | TLS certificates and expiry (admin) |
| `get_connect` | SSH connections (JustConnect) |
| `get_home` | JustHome dashboard portals |
| `get_home_status` | Portal reachability |

### System

| Tool | Description |
|---|---|
| `get_tls` | TLS/DoT/DoH configuration |
| `get_system_logs` | System logs (admin) |
| `get_audit_log` | Audit log: who changed what and when (admin) |
| `get_diagnostics` | Version, uptime, memory, CPU (admin) |
| `get_update_status` | Available updates (admin) |
| `get_integration` | Enabled modules |
| `get_support_status` | Detected problems and warnings (admin) |
| `get_access_requests` | Pending client access requests (admin) |

Tools marked **(admin)** need an admin token, all others work with Viewer.

## Requirements

- Node.js 18+
- JustDNS instance with API token
