# JustHome (beta)

*A German version of this guide is kept in [justhome.de.md](justhome.de.md).*

> **Beta:** JustHome is only part of beta releases (`vX.Y.Z-rcN`). A stable release does
> not show the module. To try it, set the **update channel** to **Beta** in the update
> card on the *System & diagnostics* page, see [Updating JustDNS](updates.md#update-channel).

JustHome builds start pages for your home network: one page with every service you run,
such as Nextcloud, Jellyfin, Home Assistant or the printer. You can create several
portals, for example one for the family and one for admins only.

- Every portal has **its own address**, for example `home.lan`. JustDNS creates the DNS
  entry for it on its own, there is no rewrite to maintain.
- A portal is either **open to the home network** or **login only**.
- You arrange entries in sections by **drag and drop**, each with its own **icon**:
  symbol, service logo, emoji, letter or your own image.
- Optionally every entry shows whether the service is **reachable** right now.

## Turning it on

Switch the module on under **Settings → Modules** on the **JustHome** card. The
**JustHome** page then shows up in the menu (marked beta). Only admins can create and
change portals, everyone else can view them.

## How the address works

There is nothing to enter. JustDNS picks the address itself: the first portal is
`home.lan`, every further one gets a name from its title, such as `family.home.lan`. The
address stays the same when you rename the portal later.

JustDNS answers the address with **its own IP** and serves the page itself on port 80
(HTTP) and 443 (HTTPS). That is the same service as the [block page](block-page.md); no
extra web server starts. JustDNS detects its own IP automatically.

- Devices have to use JustDNS as their DNS server, otherwise they do not know the
  address.
- If the address already exists as your own [DNS rewrite](rewrites.md), the rewrite wins
  and JustHome shows a warning on that portal. New addresses avoid such names on their
  own.
- For services the address without `http://` is enough, for example `nas.lan:5000`.
  JustHome adds `http://` itself.
- Names like `home.lan` cannot get a public certificate. In the home network just use
  `http://home.lan`. If you have your own certificate (for example `*.home.example.com`),
  select it for the block page; HTTPS then works without a warning too.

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

With **Check reachability** on, JustDNS tries to connect to the address's port every
minute (80 for `http://`, 443 for `https://`, or the port in the URL). A green dot means
reachable, a red one not reachable. Only the port is checked, not whether the page loads
without errors.

## Limits

- Up to 20 portals, each with 20 sections and 200 entries.
- Your own images are scaled to 96 × 96 pixels, at most 48 KB each and 1 MB in total.
- Portals are part of the settings backup.

## Troubleshooting

| Problem | Fix |
|---|---|
| `home.lan` does not load | Does the device use JustDNS for DNS? Is port 80 of the container published? Does the JustHome page show a warning at the top? |
| The block page shows instead of the portal | The name is on a block list or taken by a rewrite. Check the warning on the portal. |
| Sign-in fails | Is the user allowed on this portal? Accounts with two-factor sign-in need the code. After too many failed tries, wait a moment. |
| All dots stay grey | The first check runs up to a minute after switching on. |
