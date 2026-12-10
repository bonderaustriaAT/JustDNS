# Certificates

*A German version of this guide is in [certificates.de.md](certificates.de.md).*

Several JustDNS features serve TLS: the encrypted client endpoints
[DoT and DoH](encrypted-dns.md) and the HTTPS side of the
module web server. Rather than each one carrying its own certificate,
JustDNS keeps a single **certificate store** — a named catalogue you manage in one
place and then **pick from** wherever a certificate is needed, with no repeat
upload.

You find it under **System → Certificates** (admin only).

JustDNS issues a certificate from its own JustDNS CA, stores one you obtained elsewhere, or, with
the [JustACME](justacme.md) module, gets real certificates from Let's Encrypt or
ZeroSSL and renews them by itself.

## What a stored certificate is

Each entry has a **name** you choose, a **type**, and the facts read from the
certificate itself, its subject, the names it is valid for, its expiry (*Valid
until*, with an *expires soon* badge in the last 30 days and *expired* after), and a
SHA-256 fingerprint. The **Used by** column shows which features currently select
it (DoT, DoH, the module web server or the dashboard over HTTPS while they are switched on,
plus JustACME while it manages the certificate), so you can see at a glance
what a change would affect.

Three types:

- **JustDNS CA**: JustDNS issued it itself from the JustDNS CA, the one
  certificate authority of the cluster. There is exactly one per instance; wherever
  JustPort or JustHome show it, it is that same one, recognisable by its fingerprint.
  Download that CA once and install it on each device
  that should trust the connection (steps per platform are in the
  [encrypted-DNS guide](encrypted-dns.md)). Like the JustPort certificates it is valid
  for the public maximum of the day (200 days now, 100 days from 2027-03-15, 47 days
  from 2029-03-15). JustDNS renews it on its own when a third of the lifetime is
  left and keeps name, id, hostname and IP addresses, so DoT, DoH and the module web server
  pick up the new certificate without a restart. Issuing and renewing happens on the
  main node, the other nodes receive the certificates through the cluster sync.
- **Uploaded** — a certificate chain and private key you supplied, for example
  from an internal company CA or one you obtained through an external ACME client.
  Devices that already trust that issuer need no extra setup.
- **JustACME**: fetched by [JustACME](justacme.md) from Let's Encrypt or ZeroSSL and
  renewed from there. Every browser and device trusts it without setup.

A fresh install starts with a single certificate named **Standard**, issued from
the JustDNS CA on the first start (or migrated from the pre-store era, see below);
DoT and DoH point at it until you choose otherwise. On the very first start the
JustDNS CA does not exist yet, so the Standard certificate briefly has its own CA;
on the main node it is reissued from the JustDNS CA within about a minute. It is issued for the encrypted-DNS
hostname set at that moment, which on a new install is usually still empty, so it
then only covers `localhost`. After you have entered your hostname, **generate** a
new certificate for it and select it for DoT and DoH.

## Adding a certificate

In **Add certificate**, give it a name, then either:

- **Generate**: issue a new certificate from the JustDNS CA. Leave the hostname
  empty to use your encrypted-DNS hostname, or set a specific one. Besides names you
  can enter IP addresses. JustDNS creates the certificate for you.
- **Upload** — paste a certificate chain and its private key (both PEM). The pair
  is validated before it is stored; a mismatch is rejected with a clear message.

The new certificate appears in the catalogue immediately and becomes selectable in
every feature's certificate dropdown.

## Renewing a certificate

A certificate is replaced **in place** with **Renew**: upload a fresh chain and
key, and if they are currently valid they take over the same entry — same name,
same id, so **every feature that already selected it keeps working** without you
touching their settings. The replacement is checked first: an expired or
not-yet-valid upload is refused and the old certificate stays. Renew is how you
rotate an uploaded certificate before it expires, or swap a JustDNS CA one for a
real one later. Renewing a JustDNS CA entry with an upload removes its `ca.pem`,
because the new chain brings its own issuer, so *Download CA* disappears for it.

## Deleting a certificate

**Delete** removes a certificate from the store for good. A certificate that a
feature still selects **cannot be deleted**: reassign DoT, DoH, the module web server and the
dashboard over HTTPS to another certificate first, then delete. This includes the store default that an
empty selection falls back to. A certificate JustACME manages is removed on the
JustACME page. The store always keeps at least one certificate.
For a JustACME certificate without an entry there, **Delete** first revokes it at the CA that
issued it. If the CA cannot be reached, the dialog offers **Delete without revoking**.
A certificate linked to a [DNS rewrite](rewrites.md#linking-a-certificate) or a JustZone
entry cannot be deleted either; the **Used by** column then shows Rewrite or JustZone.

## Dashboard over HTTPS

At the bottom of the page, the **Dashboard over HTTPS** card controls the separate
HTTPS port for the dashboard, `9443` by default (`JUSTDNS_WEB_HTTPS_LISTEN`). Pick a
certificate from the store; without a choice of your own it shows the store default. The port starts a few seconds
after switching it on, and the card then shows *Running on port 9443* and a button to open
it. A renewed certificate is picked up by itself.

**New installs** start with HTTPS and the HTTP redirect already switched on, so the
dashboard is served over HTTPS out of the box using the self-signed Standard certificate.
Browsers show a certificate warning on the first visit; accept it once, or replace the
certificate with a trusted one (uploaded or via [JustACME](justacme.md)) to get rid of the
warning.

**Existing installs** that were set up before this default keep their current setting. To
switch, open the Certificates page, pick a certificate for the dashboard and switch on
HTTPS; then enable the redirect.

The normal HTTP port `8080` always stays open so you never lock yourself out. With
**Redirect HTTP to HTTPS**, page loads over HTTP jump to the HTTPS port. The API,
Prometheus and the sync between nodes stay on HTTP, and the redirect only applies while the
HTTPS port is actually running. To switch the redirect on, open the dashboard over HTTPS
first; that proves the port is reachable. The redirect is temporary and not cached, so
switching it off takes effect right away. Behind a reverse proxy that sends
`X-Forwarded-Proto: https`, nothing is redirected.

After a login over HTTPS the session cookie is marked *Secure* and is never sent over
plain HTTP; on the HTTP port you then log in again.

In an HA cluster the setting applies to every node: you set it on the main node and the
followers take over HTTPS, certificate and redirect through the sync. The chosen
certificate reaches every node through the certificate store. On each node the redirect
only applies once that node's dashboard has been opened over HTTPS there. So it never locks
anyone out, even when port 9443 is not published on a follower (see below). Older nodes
keep their own setting until they are updated.

**Behind your own reverse proxy** forward to port `8080` of this node (HTTP) or to
`9443` (HTTPS with this node's certificate). Not to 80 or 443, that is the
[module web server](settings.md) for JustHome and JustPort. If the proxy sends
`X-Forwarded-Proto: https`, JustDNS does not redirect again. First-run setup is refused
through a proxy until `JUSTDNS_TRUST_PROXY_SETUP=true` is set.

**The port has to be published.** *Running on port 9443* refers to the listener inside
the container; whether the port is reachable from outside is something JustDNS cannot
see. As long as no request has arrived over HTTPS yet, the page says so
explicitly: that nearly always means the published port is missing. With Compose
`"9443:9443/tcp"` belongs under `ports`, for a single container `-p 9443:9443/tcp`; a
running container cannot gain a port afterwards, it has to be recreated. A restart is not
enough, neither of the container nor of the server: Docker only picks up ports when the
container is created, so it takes a `docker compose up -d`. Updating through
the dashboard adds the port on the next update; the sidecar also recreates the container
once while idle as soon as the port is free on the host, and on a Compose install writes
it into the override file as well, as long as it is not in the Compose file already. See
[Updates](updates.md) for the details.

## Downloading the CA

At the top of the page sits the JustDNS CA itself, with its validity and fingerprint.
**CA as .crt** and **CA as .pem** download that same root in the two common formats:
`.crt` is what Windows and Android expect on a double click, `.pem` what Linux and
many programs read. The same two buttons sit on every generated certificate and on the
JustPort and JustHome pages, everywhere with the same root. One installed CA covers all of these
certificates and the `.justdns` names. Install it as a trusted authority on every
device that should connect without a warning, and only on your own devices: the CA
is not limited to certain names any more, so anyone who gets its key could create
certificates your devices trust for any site. Protect the `/data` volume and copies
of it. An uploaded certificate has no JustDNS CA, so the buttons are not shown for
it; those devices trust it through the issuer you uploaded. Which CA issued a
certificate is shown as a fingerprint in its row.

When you update from a version with a CA limited to `.justdns`, JustDNS replaces it
once on the main node with a new JustDNS CA (journal entry) and reissues all
JustDNS CA certificates from it. Install the new CA once on your devices; until
then JustPort short names and DoT, DoH and the module web server with generated
certificates show a warning. Uploaded and JustACME certificates are not touched.

---

## For the technically curious

**Where it lives.** The store is a directory, `JUSTDNS_CERTS_DIR`
(`/data/certs` in the image), with one sub-directory per certificate named by its
stable id. Each holds `cert.pem` (leaf + chain), `key.pem` (the private key, mode
`0600`), and `meta.json` (the name, the type, and when it was created); a
JustDNS CA entry also keeps `ca.pem`, the CA certificate (the CA key stays with the
cluster in `local-ca` and is not stored per certificate). Because `/data` is the
persistent volume, the store **survives image updates and restarts**, so a
fingerprint stays the same across upgrades and the CA is installed once. A renewal
or a synced update writes each file to a temporary name first and then renames it
into place (key first), so a reader never sees a half-written file.

**Migration.** When the store is empty at start, any single-certificate material
in the legacy `JUSTDNS_TLS_DIR` (`/data/tls`) is imported as the entry **Standard**
(a stable id of `standard`), and DoT/DoH keep serving it. Nothing is lost and no
re-install of the CA is needed.

**Validity checks.** Expiry, subject and SANs are parsed from the DER with
`x509-parser`. A renewal refuses a certificate whose `notBefore` is in the future
or whose `notAfter` is in the past, so a live feature is never swapped onto a
certificate that cannot complete a handshake.

**Hot-swap.** Each feature reads its TLS configuration from a shared slot
(`ArcSwap<ServerConfig>`) per connection. Picking a different certificate — or
renewing one in place — rebuilds that config and swaps it atomically; **no listener
is rebound and no connection is dropped.**

**Selection and the wire.** A feature stores the chosen **id**, not the material.
DoT and DoH keep theirs in the encrypted-DNS settings (`dotCertId` / `dohCertId`);
the module web server keeps `certId`. An empty / absent selection means "the store
default", so a feature always has a certificate even if the one it named was
deleted.

**High availability.** The **certificate store is shared across a
[cluster](high-availability.md)**: a certificate you add, upload or renew on one
node is carried to every other node — including its **private key** — so a store id
names the same certificate everywhere. (The key material travels only over the
cluster's own authenticated sync, never to a client.) Because the ids match, the
**module web server's** certificate selection is shared too. The **DoT/DoH** selections
stay **node-local**, though: each node answers on its own hostname, so each picks
the certificate issued for *its* name. Deleting a certificate on one node removes
it cluster-wide on the next sync.

**Private keys and backups.** Keys are written owner-only (`0600`) and are **not**
included in a [configuration backup](backup.md) — a backup carries the selections,
not the server's private identity. After restoring onto a fresh box, generate or
upload the certificates again.
