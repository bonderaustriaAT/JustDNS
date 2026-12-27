# Users, roles & two-factor

*A German version of this guide is in [users-roles-mfa.de.md](users-roles-mfa.de.md).*

Besides the first administrator you can add **more accounts**, give each one a
**role** that decides what it may change, and protect
sign-ins with **two-factor authentication (MFA)** — optionally **required** for
everyone or for individual people.

You'll find these in two places: your own **Account** sits under the account menu
in the top bar, and — for administrators only — **Users** and the **Audit log**
live in the **System** group of the sidebar (on a phone the sidebar slides in from
the menu button in the top-left corner).

## Roles

Every account has one of four roles, from most to least powerful:

| Role | May do |
| --- | --- |
| **Administrator** | Everything: users and the audit log, server settings, TLS and certificates, backups, updates, high availability, reports, notifications, blocked services, the protection pause and System & diagnostics, plus all of the below. |
| **Editor** | Change filtering content: block/allow lists, DNS rewrites, devices, groups, schedules, and clear the cache. None of the administrator areas. |
| **Viewer** | Read-only. Sees the overview, the log and the content pages, changes nothing. The administrator pages are hidden. |
| **Portal** | JustHome only. Can use the [JustHome](justhome.md) page but has no access to the dashboard, logs or settings. |

A higher role can always do what a lower one can. On a page your role may only
read, a short **read-only** note appears at the top, so you know a change would be
refused before you try it. The server enforces every role on its own — hiding a
button is a convenience, not the lock. In a [cluster](high-availability.md) with a
main node, the other nodes are read-only for every role: changes, including your own
password and MFA, are made on the main node.

Your existing administrator is unchanged: an account from before this feature
loads as an **Administrator** with full access.

> **The last administrator is protected.** JustDNS refuses to demote or delete the
> only remaining administrator, so you can never lock yourself out of management.

## Your account menu

Top right in the bar sits your account menu: a round badge with your initial, your
username and your role. Below 1180 pixels width only the badge and the arrow stay;
on a phone the account entries are in the **More** sheet.

The ring around the badge shows your two-factor state at a glance:

- **Solid green**: two-factor is on.
- **Dashed amber with a small dot**: two-factor is not set up yet.
- **Neutral**: the account cannot use two-factor, or the state is still loading.

A click (or Enter / Space) opens the menu:

- The head shows your name, your role and what it may do.
- **My account** opens the account page.
- **Password and two-factor** jumps to the password section. The tag shows **On**
  when two-factor is active, or **Set up** in amber when it is missing.
- **API tokens** jumps to your tokens, the number is how many you hold.
- **Language** switches between DE and EN.
- **Sign out** ends the session.

Escape or a click outside closes the menu, focus goes back to the badge.

## Two-factor authentication (MFA)

Two-factor adds a second step to signing in: after your password, a **6-digit
code** from an authenticator app on your phone (Google Authenticator, Microsoft
Authenticator, Aegis, and similar). Even someone who learns your password cannot
sign in without your phone.

When you set MFA up you also get **ten recovery codes**. Each works **once** in
place of the app code at sign-in, for when you don't have your phone. Each app code
is accepted only once, too: a code that was just used cannot be replayed. They are shown **only
once** — save them somewhere safe.

### Turn it on for yourself

1. Open **Account** from the menu.
2. Under **Two-factor authentication**, click **Set up**.
3. **Scan the QR code** with your authenticator app (or type the key by hand).
4. **Save your recovery codes.**
5. Enter the 6-digit code the app now shows and click **Enable two-factor**.

From the next sign-in on, JustDNS asks for a code after your password.

### Turn it off, or get fresh recovery codes

On the **Account** page, with MFA on:

- **Regenerate recovery codes** — mints a new set and invalidates the old one.
  Confirm with your password.
- **Turn off**: removes MFA (confirm with your password) and signs out your other
  devices. This is unavailable when MFA is **required** for your account.

## Requiring MFA (administrators)

As an administrator you can make MFA mandatory, two ways — they combine (the
server enforces the **or** of the two, so either one requires MFA for an account):

- **For everyone** — the **Require two-factor for all accounts** banner at the top
  of the **Users** page. Flip it on and every account must use MFA. While it is on,
  each row's per-person switch is moot and shows **Enforced** instead.
- **For one person** — on the **Users** page, flip the switch in the **Required**
  column next to their account.

When MFA is required for someone who has not set it up, their next sign-in walks
them through enrolment **before** they reach the dashboard — they cannot skip it,
and they cannot turn MFA off afterwards while it stays required.

## Managing users (administrators)

Open **Users** from the **System** group in the sidebar.

### Add someone

Click **+ Add user**. In the dialog, fill in a **username** (at most 64 characters,
upper and lower case count as different), an initial **password** (8 to 1024
characters), pick a **role**, optionally flip on **Require
two-factor**, and click **Create**. Tell them the password over a trusted channel;
they can change it on their own Account page.

### Where an account comes from

Below the username the list shows where the account signs in: **Local account** for
an account with a password in JustDNS, otherwise the name of the OIDC provider (for
example *Keycloak*) it comes from. Provider accounts are created at their first
sign-in there and have no local password.

### Change an existing account

Each row lets you:

- **Change the role** from the dropdown.
- Toggle the switch in the **Required** column to demand MFA for that person (hidden
  behind **Enforced** while the global requirement above is on).
- **Reset password** — set a new one (e.g. after someone is locked out). Every
  session of that account is signed out at once, so a reset in response to a
  compromised login actually takes effect.
- **Reset two-factor** — clear their MFA after a lost phone. If MFA is still
  required for them, they enrol again at the next sign-in. Their sessions are
  signed out too, since the second factor no longer stands guard.
- **Delete** the account (its sessions end at once). You cannot delete your own, and
  the last administrator is protected. That holds for provider accounts too: sign in
  as another administrator to delete one. If that person signs in through the
  provider again and the provider creates accounts automatically, the account comes
  back.

## API tokens

Scripts and integrations such as Home Assistant sign in with an **API token**
instead of a password. Under **Account > API tokens**:

1. Enter a **name** (for example *Home Assistant*) and pick a **role**: Viewer is
   enough to read figures, Editor may also clear the cache or update lists,
   Administrator may also pause protection and install updates. You can only pick
   your own role or a lower one.
2. Confirm with your **password**, and with a code from your authenticator app if
   two-factor is on. So a session someone else took over cannot create a lasting
   token on its own.
3. **Create token** shows the token (it starts with `jdns_`) **once**. Copy it right
   away; JustDNS keeps only a fingerprint and cannot show it again.
4. The list shows each token with its first characters, role, when it was created
   and when it was last used on this node. **Revoke** and then **Really revoke**
   stops it at once.

The program sends the token as `Authorization: Bearer jdns_...`. A token acts as
your account, but never with more than its own role and never more than your
account has right now: lowering your role or deleting the account limits or stops
all its tokens. Changing your password keeps your tokens; revoke them separately if
one may have leaked. A token cannot manage accounts, users, tokens, HA or backups;
of those it may only read `GET /api/account` and the HA views (status, diagnostics), and start the
cluster update. Up to 20 tokens per
account.

In a cluster tokens are created and revoked on the main node and work on every node
after the next sync. Integrations that pause, clear the cache or update lists must
talk to the main node; the other nodes only answer reads. Administrators see the
number of tokens per account under **Users** and can revoke them there too.

Calls a script typically needs:

| Call | Role | What it does |
|---|---|---|
| `GET /api/integration` | Viewer | Everything for a dashboard in one call (see below) |
| `POST /api/cache/clear` | Editor | Clear the DNS cache |
| `POST /api/lists/refresh` | Editor | Update the block lists now |
| `POST /api/blocking/pause` with `{"seconds": 300}` | Administrator | Pause protection (1 second up to 24 hours) |
| `POST /api/blocking/resume` | Administrator | End a pause early |
| `POST /api/ha/cluster-update` with `{}` | Administrator | Update the whole cluster in order (main node only) |

A wrong or revoked token answers **401**, a missing role or a write on a follower
**403**, and **429** once an address sent too many wrong tokens.

`GET /api/integration` returns the version, node name, whether this is the main node
and where it is, the pause state, the whole cluster's last 24 hours as on the overview (queries, blocked, from
cache, median, active devices, most blocked domain) and the number of current
problems. With an Administrator token it also contains the update state and the
other cluster nodes with their sync state.

## The audit log (administrators)

**Audit log** in the sidebar's **System** group shows the recent security-relevant events,
newest first: who signed in (and failed sign-ins), sign-outs, account and MFA
changes, user management, settings changes and backup restores, plus other admin
actions such as HA, certificate or update changes. Changes to lists, rewrites,
aliases, devices, groups and schedules are in it too, as are failed certificate,
backup and update actions, backup exports, throttled JustHome sign-ins, support
bundles and "Reproduce an error", and creating or revoking API tokens (plus an
address locked out after too many wrong tokens). A change made with a token shows the
account as actor; for changes to lists, allow rules, rewrites, aliases, devices, groups
and schedules the details also name the token. Pause, resume and updates show the
account only.
Each row shows the time, the **actor**, the **action**, the **target** and whether it
**succeeded**. Events without a signed-in user, such as a failed sign-in or a
throttled login, show **system** as the actor and the attempted username as the
target. The page shows the newest 300 entries; use **Refresh** to reload.

It never contains a password, a secret or a code — only *that* something happened.
Use it to answer "who changed this, and when".

## Good to know

- Sessions are not stored on disk, so **restarting JustDNS signs everyone out** —
  they log straight back in, unless **Stay signed in for 30 days** was active
  (see below). MFA and accounts themselves do persist.
- Changing your own password (or turning your own MFA off) keeps the session you
  made the change from and **signs out every other device** of that account.
- Repeated wrong passwords or codes are **rate-limited** for five minutes, to slow
  down guessing: per username together with the source address, and per source
  address alone, so rotating made-up usernames does not slip past it. Because the
  username limit is tied to the address, nobody can lock an account for everyone
  from one place.
- Usernames longer than 64 characters and passwords longer than 1024 characters are
  refused at sign-in before any checking.
- First-run setup (creating the very first admin on a fresh box) is only
  reachable from the local network, so a fresh instance exposed to the internet
  cannot be claimed by whoever finds it first. Behind a reverse proxy every request
  looks local, so setup through a proxy (a request with `X-Forwarded-For`,
  `Forwarded` or `X-Real-IP`) is refused. Open the dashboard directly from the LAN
  for setup, or set `JUSTDNS_TRUST_PROXY_SETUP=true` if the proxy is only reachable
  from your LAN.
- Write requests from another site are refused, so a page you visit cannot change
  JustDNS in your name.
- Accounts, MFA and API tokens are part of every [backup](backup.md), which is therefore
  always encrypted. A restore replaces the account list; the account running the
  restore is kept if the backup does not have it.

---

## For the technically curious

**Where it is stored.** Accounts live in `auth.json` on the `/data` volume,
[encrypted at rest](secrets-at-rest.md): a
username, an Argon2id password hash, the role, and — once enrolled — the MFA state
(a base32 TOTP secret, a confirmed flag, the last accepted time step, and Argon2
hashes of the unused recovery codes). In a cluster the account list follows the main
node and travels with the HA sync. Every field added for this feature has a serde default, so an older
`auth.json` (a lone admin with no role or MFA) loads unchanged as a full
administrator. The server-wide *Require two-factor* switch is a field in
`config.json`.

**API tokens** are stored in the same file with their account: name, role, the first
characters and a SHA-256 hash of the token, never the token itself. A token is
`jdns_` plus 32 random bytes (base64url), so a plain hash is enough and checking it
costs no Argon2 round per request. Only wrong tokens count against a limit per source
address: after 20 within five minutes that address gets 429 for wrong tokens until the
five minutes are over, while a valid token keeps working. "Last used" is kept in memory
per node only. In a cluster each token syncs as its own entry next to the account, so
revoking one is a deletion of its own and cannot be undone by an unrelated change to
the account on another node.

**TOTP.** Codes are standard RFC 6238 TOTP: SHA-1, 6 digits, a 30-second step, with
a ±1 window for clock drift. The QR code is an `otpauth://` URI rendered to SVG by
the server, so the secret never leaves the box through a third-party QR service.
Recovery codes are ten `XXXXX-XXXXX` strings; only their Argon2 hashes are kept,
and a used one is removed on the spot. Each accepted TOTP time step is stored, and a
later code must belong to a newer step, so a code cannot be used twice (RFC 6238
§5.2).

**Setting MFA up again.** Starting a new enrolment while MFA is already on asks for
the current password or a current code. The new secret and its recovery codes wait as
*pending*; the active factor stays in force until the new one is confirmed with a code,
so an abandoned re-setup never leaves the account without a second factor.

**Stay signed in for 30 days.** The login page offers a **Stay signed in for 30 days**
checkbox. When checked, the server stores a signed remember token alongside the
session cookie (`HttpOnly`, `SameSite=Strict`, 30 days). When the session expires or
the container restarts, the server verifies the token and creates a fresh session
automatically, without asking for the password again. The checkbox is only available
for accounts **without MFA**. Changing the password invalidates all existing remember
tokens for that account. Signing out deletes the token. The signing key lives on the
`/data` volume and is generated on first start.

**Sign-in flow.** The password check mints a short-lived *pending* session. If the
user has MFA, the session waits in `PendingMfa` until a valid TOTP or recovery code
promotes it; if MFA is required but not set up, it waits in `PendingEnroll` until
the user enrols. Only a fully promoted session passes the auth guard — a pending
cookie opens nothing. Full sessions last a week; pending ones expire in ten
minutes. The session cookie is `HttpOnly` and `SameSite=Strict`, and `Secure` when the
dashboard is served over HTTPS. Sessions live in memory on each node, so in a cluster
you sign in to each node on its own.

**Authorisation.** One middleware runs on every API request behind the guard: it
resolves the session to a user, looks up their role live (so a role change takes
effect at once), and compares it to the minimum the endpoint needs — reads are open
to any signed-in user, content changes need Editor, and settings, TLS, backups,
user management and the audit log need Administrator. Self-service account
endpoints are open to the holder and only ever act on themselves.

**Audit log.** Events are appended to `audit.log` on `/data` as one JSON object per
line, bounded to the most recent 2000 entries so the file cannot grow without limit.
When it is full, configuration entries go first; sign-in and account events are kept longer.
Each node keeps its own audit log. It
is rewritten atomically on each event and holds no secrets — only actor, action,
target, outcome and a short non-secret detail. It is deliberately excluded from
backups.

**Rate limiting.** Failed password and second-factor attempts are counted in memory
over a five-minute window: 10 per username and source address, and 40 per source
address. Past a limit, further attempts are refused with `429` until the window
elapses; the first refusal of each window is written to the audit log as
`login.throttled`. Re-confirming a sensitive action (such as starting MFA setup again)
has its own budget per user. It resets on restart,
appropriate for a LAN appliance, not a public server.
