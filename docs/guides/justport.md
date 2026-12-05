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

Switch the module on under **Settings → Modules** on the **JustPort** card. The **JustPort**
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
  purpose gives a connection error.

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
the [backup](backup.md).
