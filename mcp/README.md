# justdns-mcp

MCP server for [JustDNS](https://www.justdns.justfuture.at) — read-only access to your DNS filtering dashboard via the [Model Context Protocol](https://modelcontextprotocol.io).

## What can it do?

Ask your AI assistant about your DNS traffic, blocked domains, clients, lists, cluster status and more — without opening the dashboard.

**Examples:**
- "Why can't my TV reach Netflix?" → searches query log for blocked domains
- "Which devices are in my network?" → lists all DNS clients with their policies
- "Any suspicious activity today?" → checks for NRD hits, phishing blocks, anomalies
- "Which blocklists do I have and how big are they?" → lists subscriptions with domain counts
- "Are my certificates about to expire?" → checks ACME/TLS certificate status

All tools are **read-only**. The MCP server cannot change your configuration.

## Setup

### 1. Generate an API token in JustDNS

Go to **Settings → Account → API Tokens** and create a new token.

### 2. Add to your MCP client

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

### Cluster

In a cluster, always point the MCP at the **primary node**. The MCP server works on single nodes and in clusters, but cluster access is always through the primary.

## Available tools

| Tool | Description |
|------|-------------|
| `get_overview` | Dashboard: queries, blocked, block rate, top domains |
| `get_stats_day` | Query stats by hour |
| `get_top_domains` | Most queried / most blocked domains |
| `get_resolvers` | Upstream resolver latency and success rate |
| `get_activity` | Query volume over time |
| `get_stats_clock` | Hour-of-day distribution |
| `search_queries` | Search query log (by client, domain, status) |
| `get_query_trace` | DNS resolution trace for a query |
| `get_query_history` | Query history for a domain or client |
| `classify_domain` | Check how a domain would be classified |
| `get_clients` | All DNS clients with policies |
| `get_lists` | Block/allow lists and subscriptions |
| `get_lists_hits` | Hit stats per blocklist |
| `get_privacy_trackers` | Detected tracking domains |
| `get_privacy_networks` | Tracking network overview |
| `get_privacy_graph` | Tracker connection graph |
| `get_dnssec` | DNSSEC validation stats |
| `get_phishing` | Phishing brand impersonation detections |
| `get_settings` | Current configuration |
| `get_forwarding` | Conditional forwarding rules |
| `get_rewrites` | DNS rewrite rules |
| `get_cluster_status` | HA cluster status and sync state |
| `get_cluster_health` | Node reachability and sync lag |
| `get_cluster_stats` | Aggregated stats across nodes |
| `get_nodes` | All cluster nodes |
| `get_zones` | Local DNS zones (JustZone) |
| `get_proxy` | Reverse proxy config (JustPort) |
| `get_proxy_status` | Proxy runtime status |
| `get_acme` | ACME certificate management |
| `get_certs` | TLS certificates and expiry |
| `get_connect` | SSH connections (JustConnect) |
| `get_home` | JustHome dashboard portals |
| `get_home_status` | Portal reachability |
| `get_tls` | TLS/DoT/DoH config |
| `get_system_logs` | Diagnostic logs |
| `get_audit_log` | Who changed what and when |
| `get_diagnostics` | Version, uptime, memory, CPU |
| `get_update_status` | Available updates |
| `get_integration` | Enabled modules overview |
| `get_support_status` | Detected problems and warnings |
| `get_access_requests` | Pending client access requests |

## Requirements

- Node.js 18+
- JustDNS instance with API token

## License

MIT
