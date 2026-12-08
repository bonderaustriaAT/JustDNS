/**
 * Thin HTTP client for the JustDNS REST API.
 * Every method is read-only (GET requests only).
 */

export class JustDnsApi {
  private baseUrl: string;
  private token: string;

  constructor(baseUrl: string, token: string) {
    this.baseUrl = baseUrl.replace(/\/+$/, '');
    this.token = token;
  }

  private async get<T = unknown>(path: string, params?: Record<string, string>): Promise<T> {
    const url = new URL(`${this.baseUrl}${path}`);
    if (params) {
      for (const [k, v] of Object.entries(params)) {
        if (v !== undefined && v !== '') url.searchParams.set(k, v);
      }
    }
    const res = await fetch(url.toString(), {
      headers: {
        'Authorization': `Bearer ${this.token}`,
        'Accept': 'application/json',
      },
    });
    if (!res.ok) {
      const body = await res.text().catch(() => '');
      throw new Error(`JustDNS API ${res.status}: ${body.slice(0, 200)}`);
    }
    return res.json() as Promise<T>;
  }

  // --- Dashboard / Overview ---

  async stats() { return this.get('/api/stats'); }
  async statsDay() { return this.get('/api/stats/day'); }
  async topDomains(params?: Record<string, string>) { return this.get('/api/stats/top-domains', params); }
  async resolvers() { return this.get('/api/stats/resolvers'); }
  async activity() { return this.get('/api/activity'); }
  async statsClock() { return this.get('/api/stats/clock'); }

  // --- Queries ---

  async queries(params?: Record<string, string>) {
    return this.get('/api/queries', params);
  }
  async queryTrace(params?: Record<string, string>) {
    return this.get('/api/queries/trace', params);
  }
  async queriesHistory(params?: Record<string, string>) {
    return this.get('/api/queries/history', params);
  }

  // --- Clients ---

  async clientsShare() { return this.get('/api/clients/share'); }

  // --- Lists ---

  async lists() { return this.get('/api/lists'); }
  async listsHits() { return this.get('/api/lists/hits'); }

  // --- Rewrites ---

  // rewrites are under /api/services and sub-routes
  async services() { return this.get('/api/services'); }

  // --- Settings ---

  async settings() { return this.get('/api/settings'); }

  // --- Forwarding ---

  async forwarding() { return this.get('/api/forwarding'); }
  async forwardingTemplates() { return this.get('/api/forwarding/templates'); }

  // --- Privacy ---

  async privacyTrackers() { return this.get('/api/privacy/trackers'); }
  async privacyNetworks() { return this.get('/api/privacy/networks'); }
  async privacyGraph() { return this.get('/api/privacy/graph'); }

  // --- DNSSEC ---

  async dnssec() { return this.get('/api/dnssec'); }

  // --- Phishing ---

  async phishingBrands() { return this.get('/api/phishing/brands'); }

  // --- Nodes / Cluster ---

  async nodes() { return this.get('/api/nodes'); }
  async haStatus() { return this.get('/api/ha/status'); }
  async haInsights() { return this.get('/api/ha/insights'); }
  async haCoverage() { return this.get('/api/ha/coverage'); }
  async clusterStats() { return this.get('/api/cluster/stats'); }
  async clusterHealth() { return this.get('/api/cluster/health'); }

  // --- Classify ---

  async classify(params?: Record<string, string>) {
    return this.get('/api/classify', params);
  }

  // --- JustZone ---

  async justzone() { return this.get('/api/justzone'); }

  // --- JustPort ---

  async justport() { return this.get('/api/justport'); }
  async justportStatus() { return this.get('/api/justport/status'); }
  async justportLocalCa() { return this.get('/api/justport/local-ca'); }

  // --- JustACME ---

  async acme() { return this.get('/api/acme'); }
  async certOptions() { return this.get('/api/cert-options'); }

  // --- JustConnect ---

  async connect() { return this.get('/api/connect'); }

  // --- JustHome ---

  async home() { return this.get('/api/home'); }
  async homeStatus() { return this.get('/api/home/status'); }

  // --- Certificates ---

  async certs() { return this.get('/api/certs'); }

  // --- TLS ---

  async tls() { return this.get('/api/tls'); }

  // --- Notifications ---

  // notification config is part of settings

  // --- Audit ---

  async audit(params?: Record<string, string>) {
    return this.get('/api/audit', params);
  }

  // --- Logs ---

  async systemLogs(params?: Record<string, string>) {
    return this.get('/api/logs/system', params);
  }

  // --- Diagnostics ---

  async diag() { return this.get('/api/diag'); }

  // --- Update ---

  async update() { return this.get('/api/update'); }
  async updateStatus() { return this.get('/api/update/status'); }

  // --- Integration ---

  async integration() { return this.get('/api/integration'); }

  // --- Support ---

  async supportStatus() { return this.get('/api/support/status'); }
  async supportJournal() { return this.get('/api/support/journal'); }

  // --- Access Requests ---

  async accessRequests() { return this.get('/api/access-requests'); }

  // --- Account ---

  async account() { return this.get('/api/account'); }
}
