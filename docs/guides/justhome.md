# JustHome

*A German version of this guide is kept in [justhome.de.md](justhome.de.md).*

JustHome builds start pages for your home network: one page with every service you run,
such as Nextcloud, Jellyfin, Home Assistant or the printer. You can create several
portals, for example one for the family and one for admins only.

- Every portal has **its own address**, for example `home.justdns`. JustDNS creates the DNS
  entry for it on its own, there is no rewrite to maintain.
- A portal is either **open to the home network** or **login only**.
- You design it **right on the page**: drag tiles into groups, pick a size, put up to 6
  favourite services in the **dock**, set background and glass.
- Optionally every tile shows whether the service is **reachable** right now. That is the
  only live value; JustHome deliberately shows no system values like disk or CPU.

## Turning it on

Switch the module on under **Modules → Overview** on the **JustHome** card. The
**JustHome** page then shows up in the menu. Only admins can create and
change portals, everyone else can view them.

## Designing a portal

On the **JustHome** page, **Edit** on a portal card opens the portal page in edit mode.
The tiles wiggle while you design.

- **Hold and drag** arranges tiles, groups and the dock. Dragging a tile onto the dock
  puts it there, dragging it out of the dock takes it out again.
- **Place groups freely**: the page sits on an invisible grid of 12 columns. Grab a group
  by its handle (⠿) and drop it anywhere, empty areas included. While dragging the grid
  shows and the group snaps into place. A group already there moves down. Gaps stay where
  you leave them.
- **Width**: the bottom right corner of a group drags it 3 to 12 columns wide. Wide groups
  show several tiles side by side. The height follows the content.
- On narrow screens (phones, small tablets) and while searching the groups stand one below the other, in grid order from
  top left to bottom right. Existing portals without a saved arrangement are spread over
  three columns automatically the first time they open. In a cluster update every node first:
  older nodes do not know the arrangement and may otherwise drop it.
- **Tap** a tile to open its menu: size (small, medium, large), check reachability, name,
  address, line, symbol, color, in the dock and remove.
- Rename groups right in the title. **Group** adds a new one.
- **Add** opens the gallery with the services JustDNS found in your DNS rewrites and a
  field for your own address.
- **Background and style**: mountains, lake, dunes, forest, calm or your own photo, glass
  blur and opacity, light or dark (like the device, by time of day or fixed).
- Clicking **Photo** with no image of your own opens the file picker. Once a photo is set,
  **Replace photo** and **Remove photo** appear below it. After removing, the background
  falls back to mountains.
- After removing something there is **Undo**. **Preview** shows the page without the edit
  bar, **Done** saves, **Cancel** discards after asking.

Name, address and who may open the portal are set on the portal card under **Settings**.
The portal can be deleted there too.

## How the address works

There is nothing to enter. Every portal address ends in `.justdns`, so it is clear it comes
from JustDNS. The first portal is `home.justdns`, every further one gets a name from its
title, such as `family.justdns`. You can change the part before `.justdns` under
**Settings** on the portal; the ending stays fixed. Renaming the portal keeps the address. Older
addresses like `home.lan` move to `.justdns` on their own with the update.

JustDNS answers the address with **its own IP** and serves the page itself on port 80
(HTTP) and 443 (HTTPS). That is the same service as the module web server; no
extra web server starts. JustDNS detects its own IP automatically.

- Devices have to use JustDNS as their DNS server, otherwise they do not know the
  address.
- If the address already exists as your own [DNS rewrite](rewrites.md), the rewrite wins
  and JustHome shows a warning on that portal. New addresses avoid such names on their
  own.
- For services the address without `http://` is enough, for example `nas.lan:5000`.
  JustHome adds `http://` itself.
- Type the address with `http://` in front, so `http://home.justdns`. Without it some
  browsers search for the word instead of opening the page.
- Names like `home.justdns` cannot get a public certificate. A certificate of your own for
  a real domain does not fit either, since the address always ends in `.justdns`. HTTPS
  comes from the JustDNS CA, see below.

## HTTPS with a local certificate

Under **Settings** on a portal, turn on **HTTPS with a local certificate**. The portal then
gets a certificate from the JustDNS CA, the same CA as for [JustPort](justport.md), and is
reachable at `https://home.justdns`.

- Once the certificate exists, requests over `http://` are redirected to `https://`,
  signing in to the portal included. Until then the portal keeps running over `http://`.
- If there is no CA yet, the main node creates it: at once when you save there, otherwise
  within an hour. The portal's certificate renews automatically.
- Devices only trust the certificate once the JustDNS CA is installed. The download is
  right in the portal settings, as `.crt` and as `.pem`; the steps per device are under
  Certificates. It is the same CA as there. JustPort does not have to be on for this.
- Turn HTTPS off again and the portal runs over `http://` again; its certificate is
  deleted.
- In an HA cluster the switch applies on every node and the CA is the same. Older nodes pass
  the switch on but serve the portal themselves over HTTP.

## Custom domain with a public certificate

Instead of the `.justdns` address a portal can also be reachable under your own domain,
for example `portal.example.com`. The certificate then comes from JustACME (Let's Encrypt,
ZeroSSL, etc.) instead of the JustDNS CA.

1. Under **Settings** on a portal, enter the domain.
2. Below it, pick an existing certificate or order a new one through JustACME.
3. The domain must point to the node's IP via DNS (A or CNAME record at your domain
   provider). JustDNS does not create this record because the domain is not under
   `.justdns`.

- A custom domain and a local certificate are mutually exclusive: setting a custom domain
  removes the local certificate toggle, and vice versa.
- All `http://` requests are redirected to `https://`.
- In an HA cluster the domain applies on every node. Each node resolves the certificate
  order on its own; the nodes must be able to reach the domain.
- JustACME must be enabled and a DNS-01 provider must be configured.

## In an HA cluster

Portals sync to every node, and **every node serves them itself**. Each node answers the
portal address with its own IP. If a node fails, devices ask their second DNS server, get
that node's IP and land on its portal. For this, devices need every node set as a DNS
server.

A portal sign-in only counts on the node where it happened. After a failover people sign
in once more.

## Login portals

With **login only**, people sign in on the portal page itself with a JustDNS account. You
can limit access to chosen users; with no selection every JustDNS user may enter.

For family members who only need the portal, **Users** offers the role **JustHome
only**. Such an account can sign in to portals but never to the dashboard. If an account
has two-factor sign-in on, the portal asks for the code as well. A sign-in lasts 12
hours.

## Reachability

With **Check reachability** on for a tile, JustDNS tries to connect to the address's port every
minute (80 for `http://`, 443 for `https://`, or the port in the URL). The tile then shows a green dot with the answer time in
milliseconds or red "offline". Before the first check the ring is dashed. Tiles without
the check show no status sign. The top of the page says how many checked services are
reachable and names a service that is down. Only the port is checked, not whether the page loads
without errors.

To turn the check off for the whole page, use **Reachability** under **Background and style**.
JustDNS then checks no service on that page, and tiles, groups and the line at the top show no
status. This fits when JustDNS itself cannot reach the services, for example because they sit in
another network, while the devices at home can. The settings of the single tiles are kept and
apply again once the switch is on.

## Limits

- Up to 20 portals, each with 20 sections and 200 entries.
- Your own images are scaled to 96 × 96 pixels, at most 48 KB each and 1 MB in total.
- Your own background photo is shrunk in the browser, at most 600 KB per portal and 2 MB
  for all portals together.
- Portals are part of the settings backup.

## Troubleshooting

| Problem | Fix |
|---|---|
| `home.justdns` does not load | Typed with `http://` in front? Does the device use JustDNS for DNS? Is port 80 of the container published? Does the JustHome page show a warning at the top? |
| An error page shows instead of the portal | The name is on a block list or taken by a rewrite. Check the warning on the portal. |
| Sign-in fails | Is the user allowed on this portal? Accounts with two-factor sign-in need the code. After too many failed tries, wait a moment. |
| Status rings stay dashed | The first check runs up to a minute after switching on. |
| Everything "offline" although the services open in the browser | JustDNS itself cannot reach them (other network, firewall, Docker network). Turn reachability off for the page under **Background and style**. |
