# JustPort

*A German version of this guide is in [justport.de.md](justport.de.md).*

JustPort gives services in your home network a short name. Instead of `192.168.20.40:8096`
you type `kino.justdns`, instead of `192.168.20.30:25566` Minecraft only needs `mc.justdns`.

DNS itself carries no ports. JustPort solves this in two ways, depending on the kind of
service:

| Kind | What JustDNS answers | What you type |
|---|---|---|
| **Web page** | The name points at this node, which sends the browser to the target with `302` | `kino.justdns/` in the browser |
| **Minecraft** | The name points at the target IP, an SRV record `_minecraft._tcp` carries the port | `mc.justdns` as server address, without port |
| **Other** | The name points at the target IP | `pi.justdns:22`, the port is still needed |

## Switching it on

Switch the module on under **Modules → Overview** on the **JustPort** card. The **JustPort**
page then appears under **Devices**. Only admins can create and change short names, everyone
else sees them read-only.

## Creating a short name

On the **JustPort** page, **+ New short name** opens the form on the right.

- **Name**: one word of letters, digits and hyphen, for example `kino`. JustDNS adds the
  `.justdns` ending itself, as with [JustHome](justhome.md).
- **Target**:
  - Web page: `address:port` or a full URL, like `192.168.20.40:8096` or
    `https://192.168.20.5:5001/app/`. Without a scheme `http://` is used. A path in the URL is
    kept, `?` and `#` are not allowed in the target, nor a `.justdns` name.
  - Minecraft: `IP` or `IP:port`. Without a port `25565` is used.
  - Other: `IP` or `IP:port`. The port is only used for display and the check.
- **Kind**: web page, Minecraft or other.

The form then asks in up to three steps:

1. **Where should it go?** The target. Next to it the page shows whether this node reaches
   the target over TCP, with response time.
2. **How do you want to open it?** Web pages only: **Home network only** (redirect to the
   target, optionally with **HTTPS with a local certificate**) or **Own domain with HTTPS**
   (reverse proxy, see below).
3. **Proxy settings**: with an own domain or with HTTPS with a local certificate, see
   [Proxy settings](#proxy-settings).

Below, the check shows:

- **Name active**: whether JustDNS answers the name and where it points.
- **Cluster**: on how many nodes the short names are the same.
- **Local certificate**: only with HTTPS with a local certificate, until when it is valid.

**Test** opens a web page address in a new tab. The **Active** switch takes an entry out for a
while without deleting it.

## Web pages: how the redirect works

1. The browser asks for `kino.justdns`, JustDNS answers with its own IP.
2. The browser connects on port 80. This is the same service as the module web server
   and JustHome, no extra web server starts. It runs as soon as there is at least one
   web page name.
3. JustDNS answers with `302` to the target, path and query are kept:
   `kino.justdns/web/index.html?x=1` leads to `http://192.168.20.40:8096/web/index.html?x=1`.

Good to know:

- After the redirect the address bar shows the target with IP and port. JustPort is a
  signpost, not a reverse proxy, the traffic never runs through JustDNS.
- JustDNS answers with `302`, not `301`. Browsers therefore remember no old target, a change
  takes effect at once.
- Chrome and Edge do not know the `.justdns` ending and search for the word the first time.
  Type the address once with `/` at the end (`kino.justdns/`) or with `http://` in front,
  afterwards the browser suggests it itself.
- If a browser tries HTTPS first, JustDNS closes the connection for JustPort names before any
  certificate. The browser then falls back to HTTP. With "Always use secure connections" on,
  the browser shows a notice first that you confirm once. Typing `https://kino.justdns` on
  purpose gives a connection error. For HTTPS without a warning see
  [HTTPS at home with the JustDNS CA](#https-at-home-with-the-justdns-ca) and
  [HTTPS with your own domain](#https-with-your-own-domain).

## HTTPS with your own domain

The default is always the short address `.justdns` without a certificate. No public CA issues
a certificate for `.justdns`. To reach a web page over HTTPS without a certificate warning,
use the [JustDNS CA](#https-at-home-with-the-justdns-ca) or give the entry a domain of your
own plus a certificate:

1. Under **How do you want to open it?** choose **Own domain with HTTPS**, then pick a
   **Certificate**: one from [Certificates](certificates.md), a
   [JustACME](justacme.md) certificate or **Request a new certificate (JustACME)**. Requesting
   works once JustACME is on and a DNS provider with an API token is set up (admins only). A
   JustACME certificate that already covers the domain is reused instead of ordered twice.
2. **Your domain** shows up next. Enter exactly the name the certificate covers, for example
   `kino.example.com`. With a wildcard certificate `*.example.com` JustPort suggests
   `<name>.example.com`.
3. Save.

What happens then:

- JustDNS answers the domain itself with this node's IP, like the short address. The query
  never goes to an upstream, a [DNS rewrite](rewrites.md) of your own is not needed, JustDNS
  sets the name up internally.
- The browser connects on port 443, the same port as JustHome. JustDNS picks the
  certificate by the name in the TLS handshake (SNI), the other names keep their own
  certificate.
- JustDNS works as a reverse proxy for the domain: it fetches the page from the target and
  passes it on instead of redirecting the browser. The address bar stays
  `https://kino.example.com`, the browser never sees the target's IP and port. WebSockets pass
  through.
- The target may speak HTTP or HTTPS. By default a certificate of the target is not checked,
  so self-signed certificates in the home network work. The target gets `Host` with your
  domain plus `X-Forwarded-For`, `X-Real-IP`, `X-Forwarded-Proto: https` and
  `X-Forwarded-Host`. Redirects of the
  target to its own address are rewritten to your domain.
- If the target has a path (such as `/web/index.html`), a page load of `/` leads there, all
  other requests go to the target unchanged.
- `http://kino.example.com` and the short address `kino.justdns` redirect to
  `https://kino.example.com` while the certificate is served. If it is missing or not issued
  yet, the `302` redirect to the target applies again. Entries without an own domain keep the
  `302` redirect.
- Important for access: without an access list every device that reaches port 443 of this
  node reaches the target through the proxy, also from a guest VLAN or, with port forwarding,
  from the internet. The target itself does not need to be reachable for that. Limit access
  under **Who may enter** or put a **Sign-in** in front.
- The redirect to HTTPS names no port. The module web server HTTPS port must therefore be 443, also
  with Docker port mappings.
- If another reverse proxy in front of JustDNS ends TLS, it must send `X-Forwarded-Proto:
  https`, otherwise the domain keeps redirecting to HTTPS.
- A renewed certificate is served without a restart.
- In the list a lock shows the state: valid, expires within 30 days, expired, being requested,
  failed, missing or does not cover the domain.
- A certificate or JustACME entry a JustPort entry links cannot be deleted. **Certificates**
  then lists **JustPort** under "used by".
- Choosing **Home network only** or setting the certificate to **No certificate** removes the
  domain as well. The proxy settings stay saved.

Web pages only. The domain must not already be a rewrite of your own, a JustHome portal or
used by another JustPort entry. A domain under `.justdns` is refused, so is a certificate that does not cover the domain
(a JustACME request still running excepted). If the same domain reaches two entries at once
in a cluster, the first keeps it, the other loses HTTPS with an entry in the journal.

## HTTPS at home with the JustDNS CA

Without an own domain, HTTPS works right on the short address: `https://kino.justdns`. JustDNS
issues the certificate itself, with a CA of its own that you install once on your devices.
Browsers then open every short address without a warning, after every renewal too.

1. Under **How do you want to open it?** choose **Home network only** and turn on **HTTPS with
   a local certificate**.
2. Save. Without a CA yet, the main node creates one: at once when you save there, otherwise
   within an hour. Without a designated main node, the node that also writes the cluster backup
   does it in a cluster, and only after the first sync.
3. Under **Settings > Certificates**, get the CA, either as **CA as .crt** or **CA as
   .pem**, and install it on every device. **How to install the CA** lists the steps for
   Windows, macOS, iPhone and iPad, Android and Firefox. There is exactly one JustDNS CA per
   instance and it lives in that one place; the **JustPort** page links to it.

What happens then:

- JustDNS acts as a reverse proxy for the short address, just like with an own domain: all
  [proxy settings](#proxy-settings) apply, so headers, host, access list, sign-in, time limits,
  upload limit and WebSocket. The target gets `X-Forwarded-For`, `X-Real-IP`,
  `X-Forwarded-Proto: https` and `X-Forwarded-Host`.
- `http://kino.justdns` redirects to `https://kino.justdns` while the certificate is served.
  Without a CA the `302` redirect to the target applies again.
- Services that need HTTPS run at home this way, Vaultwarden for example: the web vault needs
  a secure connection. Set `DOMAIN` there to `https://kino.justdns`. If you set an upload
  limit, make it large enough for attachments. Notifications use WebSocket on the same port,
  keep WebSocket on.
- With an access list or sign-in the short address never leads straight to the target: while
  no certificate is served it answers `503`. The protection only works if the target itself is
  not reachable directly, so bind it to the JustDNS node's address or block other devices with
  a firewall.

The CA:

- One CA per cluster. A P-256 key, valid for 10 years. It is not limited to certain names: it
  can sign any name and IP addresses, so the generated certificates of the
  [certificate store](certificates.md) are issued from it too, and one installed CA covers
  everything. Its key stays on the nodes of the cluster (synced over HA) and is not part of
  JustDNS backups.
- Because of that, install it only on your own devices and protect the `/data` volume and copies
  of it: anyone who gets the key could create certificates your devices trust for any site.
- When you update from a version with a CA limited to `.justdns`, the main node replaces it
  once with a new JustDNS CA (journal entry) and issues all generated certificates again. Every
  device has to install the new CA once, until then short addresses and DoT, DoH and the block
  page with generated certificates show a warning. Uploaded and JustACME certificates are not
  touched.
- If the stored CA cannot be read, JustDNS does not replace it on its own because your devices
  trust it. The page shows this, **Create new CA** moves the old files aside.
- Its name carries the creation date and time (UTC), like `JustDNS Local CA 2026-12-07 14:05`,
  so old and new CA can be told apart on a device.
- From one year before it expires the page warns. **Create new CA** replaces it at once: the
  `.justdns` certificates and all generated certificates are issued again and every device
  has to install the new CA.

The certificates of the short addresses:

- One per short address, issued on saving, on the other nodes on the first visit or within an
  hour at the latest.
- The lifetime follows the public maximum browsers allow for TLS certificates (CA/B Forum
  SC-081): 200 days, from 2027-03-15 100 days, from 2029-03-15 47 days.
- They are issued again automatically once only a third of the lifetime is left or the maximum
  drops. Devices notice nothing, they trust the CA.
- Turning HTTPS with a local certificate off or deleting the entry removes its certificate.

Web pages only, and not together with an own domain.

## Proxy settings

With an own domain or HTTPS with a local certificate, step 3 shows five collapsed rows, each
with a short summary. Everything is
optional, without changes the proxy behaves as before.

**Who may enter**

- **Everyone** (default) or **Only some**. With **Only some** you enter IP addresses and
  ranges (`192.168.20.0/24`, `fd00::/64`) and pick device groups from [Devices](devices.md).
  **Add private networks** adds `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16` and
  `fc00::/7`.
- A device counts for a group when it is listed under Devices with its IP.
- Everyone else gets `403`. This applies to every request to the domain, the sign-in page
  included.
- What counts is the address the connection comes from. `X-Forwarded-For` never counts here,
  not even behind a reverse proxy of your own (the list then sees that proxy's address).

**Sign-in**

- **Off** (default), **JustDNS login** or **Basic-Auth**.
- **JustDNS login**: anyone not signed in lands on `https://<your domain>/.justport/login` and
  signs in with their JustDNS account, with two-factor like the dashboard. **Allowed accounts**
  lists every account on this instance to click. Selected accounts can sign in, with nothing
  selected every account can. The sign-in lasts 12 hours for this
  domain, sign out with `/.justport/logout`. The target never sees the sign-in cookie and
  cannot overwrite it. A new password, a reset two-factor or a deleted account ends the
  sign-in at once.
- The sign-in page runs on the same domain as the target. A target with a security hole or
  uploaded foreign files could read along there. For such targets prefer Basic-Auth or list
  only accounts without admin rights under **Allowed accounts**.
- **Basic-Auth**: an own user with password for this entry only. The browser asks for it
  itself. The password is stored only as an Argon2id hash and never shown, leaving it empty
  keeps the stored one. The target does not get the `Authorization` header.
- Failed attempts are slowed down like the dashboard login, each one is in the audit log
  (`port.login`).
- Paths under `/.justport/` belong to JustDNS and never reach the target.

**Headers to the target**

- **Host header**: **Your domain** (default) or **Target address**, for devices that only
  answer to their own name.
- Set or remove own headers, up to 20. `Host`, `Connection`, `Content-Length`,
  `Transfer-Encoding`, `Upgrade` and similar headers cannot be changed.

**Response headers**

- Presets: `Strict-Transport-Security` (`max-age=31536000`), `X-Frame-Options`
  (`SAMEORIGIN`), `Referrer-Policy` (`strict-origin-when-cross-origin`),
  `X-Content-Type-Options` (`nosniff`) and `Content-Security-Policy`
  (`upgrade-insecure-requests; frame-ancestors 'self'`). They replace headers of the same name
  from the target.
- Set or remove own headers too, up to 20. Own headers override the presets.

**Connection**

- **HTTP/2** (default on for HTTPS targets). JustPort negotiates via ALPN whether the
  target speaks HTTP/2, falling back to HTTP/1.1 otherwise. WebSocket requests always
  use HTTP/1.1.
- **WebSocket** (default on). Off refuses upgrade requests with `403`.
- **Check the target's certificate** (default off). On checks the certificate of an HTTPS
  target against the public root certificates. The switch also sits right under the target
  once it starts with `https://`.
- **Response timeout** (5 to 3600 s, default 120), **Idle** of an open connection or WebSocket
  (15 to 86400 s, default 300) and **Max upload** in MB (0 = no limit, larger uploads get
  `413`).

## Path-Based Routing

A proxy entry can route requests to different targets based on the path. Under
**Proxy settings → Path routing** you create rules:

- **Exact path**: `/health` matches only `/health`.
- **Prefix**: `/api` matches `/api`, `/api/users`, `/api/v2/status` etc.

Exact matches take priority, then the longest prefix wins. Requests without a matching
rule go to the entry's default target.

Each rule has its own target (`address:port`) and optionally its own host header.

## Load Balancing

Instead of a single target, an entry can have multiple backends. Under
**Proxy settings → Load balancing** you choose the strategy:

| Strategy | Behaviour |
|---|---|
| **Round-robin** | Each backend takes a turn |
| **Weighted** | Backends with higher weight get more requests |
| **Least connections** | The backend with the fewest open connections wins |
| **IP hash** | The same client IP always reaches the same backend |

If a backend drops out, JustPort distributes to the remaining ones. Weight only applies
to the weighted strategy, the others ignore it.

## Rate Limiting

Under **Proxy settings → Rate limiting** you limit requests per entry:

- **Per IP**: maximum requests per minute from one client IP. Exceeding the limit returns
  `429 Too Many Requests` until the window expires.
- **Global** (optional): maximum requests per minute across all clients for this entry.

Default is no limit. Counters live in memory, a restart resets them.

## Redirects

Under **Proxy settings → Redirects** there are two mechanisms:

**HTTP to HTTPS**: When enabled, all HTTP requests to the domain receive a `301` redirect
to `https://`. On by default when using a custom domain or a local certificate.

**Domain redirects**: Enter old domains that should redirect to this entry's target domain.
Each old domain automatically gets a DNS record pointing to this node and replies with
`301` to the new domain (path and query are preserved). Useful when migrating from an old
address to a new one.

## Response Cache

Under **Proxy settings → Cache** JustPort stores responses in memory.

- **Cache enabled**: toggle per entry. Only GET requests with `2xx` responses are cached.
- Respects the target's `Cache-Control` (`max-age`, `s-maxage`). Responses with
  `no-store`, `no-cache` or `private` are never cached.
- **Max TTL** (optional): overrides the `Cache-Control` duration. `0` = use target value.
- **Max body** (optional): maximum size of a cached response in KiB. Default 512 KiB,
  larger responses pass through directly.
- A cache hit carries the header `x-justport-cache: hit`.
- Up to 2000 entries in cache, expired ones are evicted first.

## Access Log

Under **JustPort → Log** (link on the JustPort page) you see recent proxy requests in a
dedicated view, separate from the DNS query log:

- Table with time, client IP, host, method, path, status and latency.
- Colour-coded status: green (2xx), blue (3xx), amber (4xx), red (5xx).
- Filter by host, auto-refresh every 5 seconds.
- Last 10,000 entries in memory, a restart clears the log.

## Minecraft

Minecraft Java asks for `_minecraft._tcp.<name>` before it connects. JustDNS answers with an
SRV record that carries the port and adds the target IP right away. In Minecraft `mc.justdns`
is therefore enough as server address. Minecraft Bedrock does not read SRV, the port is still
needed there: use the kind **Other** for it.

## Names that are already taken

- Each name can be used only once, and not also for a JustHome portal.
- If the address already has its own [DNS rewrite](rewrites.md), JustPort refuses the name. If
  the rewrite is added later, it wins and **Check** shows a warning.

## Cluster and backup

Short names apply on every node of a [cluster](high-availability.md), each entry is synced on
its own. Each node points web page names at its own IP. The entries are stored in
`justport.json` in the data directory (change with `JUSTDNS_JUSTPORT_PATH`) and are part of
the [backup](backup.md). Own domain and certificate are the optional fields `publicName` and
`certId` or `acmeOrderId` of an entry, older files load unchanged. In a cluster they travel
in a collection of their own, older nodes pass them on unchanged. The proxy settings are the
optional field `proxy`, the Basic-Auth password only as a hash, and travel in a collection of
their own too. When an entry has an access list or sign-in, its HTTPS part travels apart as
well: older nodes then do not serve that domain at all instead of serving it unchecked. Still
update every node in a cluster so the domain is reachable everywhere. The certificate itself
syncs like every certificate, JustACME orders only on the main node.

HTTPS with a local certificate is the optional field `localTls` of an entry and travels in a
collection of its own in a cluster. Older nodes pass it on and keep redirecting the short
address to the target with `302`. The JustDNS CA covers the whole cluster: the main node
creates it, the cluster syncs it with its key encrypted, so one CA on your devices serves every
node. Each node issues the certificates of the short addresses itself. CA and certificates are
stored in the `local-ca` folder in the data directory (change with `JUSTDNS_LOCAL_CA_DIR`).
Like the other certificates they are not part of the backup: after a fresh install without a
cluster a new CA is created, which you install again. If the main node still runs an older
version it does not know the switch: update the main node first.
