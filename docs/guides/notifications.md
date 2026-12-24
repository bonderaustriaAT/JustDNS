# Notifications & alerts

*A German version of this guide is in [notifications.de.md](notifications.de.md).*

JustDNS can **reach out to you** when something in your network needs attention, instead
of waiting for you to notice it in the dashboard. Turn it on, point it at a webhook, and
JustDNS sends a short message when a cluster node goes down, a new version is ready, a TLS
certificate is about to expire, a single device suddenly starts blocking a suspicious
amount of traffic, a device contacts a watched country or network, or phishing protection
fires.

Everything is configured in **Settings → Notifications**. There is no separate account to
create and no cloud service in the middle: JustDNS posts directly to the webhook you
choose, from each node. Notifications are an **admin** setting and are off until you
switch on **Send notifications**.

## Choosing a channel

JustDNS delivers over a **webhook** — a URL that receives a message by HTTP POST. Pick the
**format** that matches your receiver:

- **Generic / ntfy (JSON)**: a plain `{ "event", "title", "message" }` body. This is what
  [ntfy](https://ntfy.sh), [Gotify](https://gotify.net) and most self-hosted receivers
  accept. The simplest option, and a good default.
- **ntfy (plain text)**: the message as a plain-text body with the title as a `Title`
  header, matching ntfy's own publish format.
- **Slack** and **Discord** — their *incoming webhook* format. Create an incoming webhook
  in the channel, paste its URL, and messages land in that channel.
- **Telegram** — talk to [@BotFather](https://t.me/BotFather) to create a bot, put its
  **token** in the **Bot token** field, and the **chat ID** of the person or group to
  notify in the **Chat ID** field (a number, negative for groups).

The URL (or Telegram token) often contains a secret, so the field is **masked** like a
password. It still stores and sends normally — the masking is only on screen.

Use **Send test** to post a one-off message with your saved settings. Save first (the form
saves automatically a moment after you stop typing), then send: the test uses the stored
configuration, not the unsaved form. If the webhook rejects the message you get the error
back inline, so you can fix the URL or format before relying on it.

### Email

JustDNS connects directly via SMTP to your mail provider's outgoing server.
When you create an email method, pick a **provider** from the list. Server,
port and encryption are filled in automatically; with **Custom server** you
enter them yourself.

| Provider | Server | Port | Encryption | Note |
|---|---|---|---|---|
| Gmail | smtp.gmail.com | 587 | STARTTLS | Account password is not accepted. Enable two-factor authentication, create an App Password and enter its 16 characters. |
| GMX | mail.gmx.com | 587 | STARTTLS | Enable POP3 and IMAP access in your GMX account. Username = full address. |
| web.de | smtp.web.de | 587 | STARTTLS | Enable POP3 and IMAP access in the settings. Username = full address. |
| Outlook / Hotmail | smtp-mail.outlook.com | 587 | STARTTLS | Personal accounts accept only OAuth2; a password is rejected. Works with a Microsoft 365 mailbox that has SMTP AUTH enabled. |
| Proton Mail | smtp.protonmail.ch | 587 | STARTTLS | Needs a paid plan with a custom domain. Under Settings > IMAP/SMTP create an SMTP token and enter it as the password; it is shown only once. |
| mailbox.org | smtp.mailbox.org | 465 | TLS | With two-factor authentication, create a mail app password that allows SMTP. Without two-factor the account password works. |
| Posteo | posteo.de | 465 | TLS | Account password, no special setting needed. |
| Custom server | any | any | any | For any SMTP server not in the list. Without encryption use only on your own network. |

**Recipients**: one or more addresses, each receives the same message. Addresses
are sent in plain text as separate messages (no BCC).

**Sender**: empty means the same address as the username. The sender name
defaults to "JustDNS", the subject prefix to "[JustDNS]", both changeable.

## What JustDNS tells you about

Six events, each switched on or off on its own:

- **Node down / back up** — a node in your [high-availability](high-availability.md)
  cluster stops answering its peers. You get one message when it goes down and another when
  it returns, so a brief blip and a real outage look different. On by default.
- **Update available** — a new JustDNS version has been published and is ready to install
  from the [Updates](updates.md) page. On by default.
- **Certificate expiring** — a stored TLS [certificate](certificates.md) is within its
  **lead time** of expiring (**Lead time (days)**, 14 by default), or has already expired.
  It is the nudge to renew before DoT, DoH or the module web server start serving
  an expired certificate. On by default.
- **Device traffic spike** — a single device is blocked an unusual number of times inside
  a short window. A device that suddenly makes hundreds of blocked lookups is a classic
  sign of malware beaconing to domains on your block lists. This one is a **heuristic**, so
  it is **off by default** and has two knobs: the **threshold** (blocks per device, 100 by
  default) and the **window** (minutes, 10 by default). Start loose and tighten once you
  know your network's normal.
- **Watched country/network contacted**: an answer resolved into a country or network you
  marked as watched on the [world map](world-map.md), globally or for a device or group.
  Needs the [GeoIP](geoip.md) database. Off by default; it only marks, it blocks nothing.
- **Phishing hits**: [phishing protection](phishing.md) warned about or blocked a name.
  This one is switched on the Phishing protection page (**Webhook alert on hits**), not in
  Settings, and needs a webhook set up first. Off by default. Its message text is in
  German.

## Who sends what, in a cluster

Every node evaluates on its own and sends its **own** alerts, and each message is prefixed
with the sending node's **instance name** so you can tell them apart. Node-down,
certificate-expiry, device-spike and phishing are things each node knows about its own
world, so each node reports its own. The watched-network check also reads only the node's
own queries, not the rows synced from the other nodes, so each contact is reported once, by
the node that answered it. "Update available" is identical on every node, so to avoid getting it
once per node, **only one node sends it** — the others stay quiet.

---

## For the technically curious

**Delivery** happens once per method. Webhook methods use a single blocking HTTP POST over
the same `ureq` client the cluster uses for peer sync. Mail methods use `lettre` (SMTP,
`rustls`) with a 10-second timeout. Each format shapes the request differently: Generic and Slack
and Discord send a small JSON body (`{event, title, message}`, `{text}` and `{content}`
respectively); ntfy sends the body as plain text with a `Title` header; Telegram posts to
`https://api.telegram.org/bot<token>/sendMessage` with the chat ID and text. There is no
queue and no retry: a failed send is logged and that alert is not sent again. Requests time
out after 10 seconds and redirects are not followed.

**The `event` field** of the generic format names the alert in a fixed form, so an
automation can react without parsing the text: `node_down`, `node_up`, `sync_failing`,
`sync_restored`, `update`, `cert_expiry`, `device_spike`, `watched_geo`, `phishing`,
and `test` for **Send test**. Title and message stay as before.

**The evaluator** is a background thread, in the same family as the update check, the HA
sync and the retention prune. It wakes once a minute (a phishing hit wakes it at once), and if notifications are on it
compares the current world against a small in-memory record of what it last alerted about,
so it fires on **transitions**, not on every tick:

- *Node down* comes from the HA peer roster — a peer counts as down when it has a recorded
  error **and** its last successful sync is older than roughly three sync intervals. The
  alert fires when a peer enters or leaves that set, not while it stays there.
- *Update* fires once per new version string, from the same update snapshot the Updates
  page reads.
- *Certificate expiry* is computed from each stored certificate's not-after time against
  the configured lead time; it alerts once per certificate, and again only after the
  certificate was renewed (a new not-after time) or the node restarted.
- *Device spike* runs a `GROUP BY client` count over the blocked rows in the window, node-
  local only (it reads this node's own rows, not the cluster-wide union), looks at the 20
  busiest devices, and alerts a device over the threshold at most once per window so one
  noisy device does not spam you.
- *Watched network* scans the last five minutes of the log and alerts once per device and
  network per hour.
- *Phishing* scans this node's own rows of the last five minutes and alerts once per
  device, site (registrable domain), kind and mode per hour, so an open page that resolves
  many sub-hosts raises a single message.

**The "only one node sends the update alert" rule** is a simple deduplication: the node
with the lowest reachable node id in the HA roster is the one that sends cluster-identical
alerts. No election and no shared lock — just a deterministic choice every node can make
from the roster it already has, so exactly one sends and the rest skip it.

**The configuration** rides in the main [settings](settings.md), so in a cluster it syncs
like any other setting — every node agrees on the channel, the format and which events are
on. The webhook URL and Telegram token are stored in `config.json` on the `/data` volume, which
is [encrypted at rest](secrets-at-rest.md) like the rest of the configuration. The webhook
URL is a write-only secret: `GET /api/settings` returns it only to an **administrator**,
lower roles get it blanked, and a **downloaded** backup omits it. Restoring such a backup
keeps the webhook already set on the node; on a fresh node, enter it once after the
restore. Link-local /
cloud-metadata targets (such as `169.254.169.254`) are also refused as a destination, while a
self-hosted ntfy/Gotify on your own LAN stays allowed.

**Migration**: An existing single webhook is adopted as a method on the first start after
the update. Older cluster nodes that still read the single webhook field are kept in sync:
the first webhook method is mirrored into the legacy field.
