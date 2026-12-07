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
- **Kind**: web page, Minecraft or other. Below it the page says how to use the address.

On the right, **How you get there** shows the way in three steps, **Check** shows:

- **Name active**: whether JustDNS answers the name and where it points.
- **Target reachable**: whether this node reaches the target over TCP, with response time.
- **Cluster**: on how many nodes the short names are the same.

**Test** opens a web page address in a new tab. The **Active** switch takes an entry out for a
while without deleting it.

## Web pages: how the redirect works

1. The browser asks for `kino.justdns`, JustDNS answers with its own IP.
2. The browser connects on port 80. This is the same service as the
   [block page](block-page.md) and JustHome, no extra web server starts. It also runs when the
   block page is off, as soon as there is at least one web page name.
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
  purpose gives a connection error. For HTTPS without a warning see the next section.

## HTTPS with your own domain

The default is always the short address `.justdns` without a certificate. No public CA issues
a certificate for `.justdns`. To reach a web page over HTTPS without a certificate warning,
give the entry a domain of your own plus a certificate:

1. Under **HTTPS** pick a **Certificate**: one from [Certificates](certificates.md), a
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
- The browser connects on port 443, the same port as the block page. JustDNS picks the
  certificate by the name in the TLS handshake (SNI), the block page keeps its own
  certificate.
- JustDNS works as a reverse proxy for the domain: it fetches the page from the target and
  passes it on instead of redirecting the browser. The address bar stays
  `https://kino.example.com`, the browser never sees the target's IP and port. WebSockets pass
  through.
- The target may speak HTTP or HTTPS. A certificate of the target is not checked, so
  self-signed certificates in the home network work. The target gets `Host` with your domain
  plus `X-Forwarded-For`, `X-Forwarded-Proto: https` and `X-Forwarded-Host`. Redirects of the
  target to its own address are rewritten to your domain.
- If the target has a path (such as `/web/index.html`), a page load of `/` leads there, all
  other requests go to the target unchanged.
- `http://kino.example.com` and the short address `kino.justdns` redirect to
  `https://kino.example.com` while the certificate is served. If it is missing or not issued
  yet, the `302` redirect to the target applies again. Entries without an own domain keep the
  `302` redirect.
- Important for access: through the proxy every device that reaches port 443 of this node
  reaches the target, also from a guest VLAN or, with port forwarding, from the internet. The
  target itself does not need to be reachable for that. Protect the target with its own login
  or limit access to port 443.
- The redirect to HTTPS names no port. The block page HTTPS port must therefore be 443, also
  with Docker port mappings.
- If another reverse proxy in front of JustDNS ends TLS, it must send `X-Forwarded-Proto:
  https`, otherwise the domain keeps redirecting to HTTPS.
- A renewed certificate is served without a restart.
- In the list a lock shows the state: valid, expires within 30 days, expired, being requested,
  failed, missing or does not cover the domain.
- A certificate or JustACME entry a JustPort entry links cannot be deleted. **Certificates**
  then lists **JustPort** under "used by".
- Setting the certificate to **No certificate** removes the domain as well.

Web pages only. The domain must not already be a rewrite of your own, a JustHome portal or
used by another JustPort entry. A domain under `.justdns` is refused, so is a certificate that does not cover the domain
(a JustACME request still running excepted). If the same domain reaches two entries at once
in a cluster, the first keeps it, the other loses HTTPS with an entry in the journal.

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
in a collection of their own, older nodes pass them on unchanged. The certificate itself syncs
like every certificate, JustACME orders only on the main node.
