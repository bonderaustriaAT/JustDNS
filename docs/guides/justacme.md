# JustACME

*A German version of this guide is in [justacme.de.md](justacme.de.md).*

JustACME gets real certificates from **Let's Encrypt** or **ZeroSSL** and renews them by itself.
The check runs over **DNS-01**: through your DNS provider's API, JustACME briefly sets a TXT
record under `_acme-challenge.<name>`, the CA reads it, then JustACME removes it again. JustDNS
does not have to be reachable from the internet for this, and wildcards like
`*.home.example.com` work too.

The certificates land in the [certificate store](certificates.md). There you pick them like any
other certificate for DoT, DoH, the module web server or the dashboard over HTTPS.

## Switching it on

Turn the module on under **Modules → Overview** on the **JustACME** card. The **JustACME** page
then shows up under **System** next to **Certificates**. Only admins see and change it. While the
module is off, nothing is ordered or renewed.

## DNS providers

First add access to your DNS under **Add DNS provider**:

| Provider | What you need |
|---|---|
| **Cloudflare** | API token with the *Zone.DNS edit* permission for the zone |
| **deSEC** | Token from the deSEC account |
| **Hetzner** | API token from the Hetzner Console, project with the DNS zone, read and write |
| **RFC 2136** | DNS server, zone, TSIG key name, algorithm and TSIG key (Base64), for BIND, Knot or PowerDNS for example |

For Cloudflare, deSEC and Hetzner JustACME finds the zone itself; for RFC 2136 it uses the
zone you enter. **Test** checks for a name whether the provider finds the right
zone; nothing is changed. Tokens and keys are stored encrypted on the node and are never shown
in the dashboard again. When editing, an empty field keeps the stored value. A provider still
used by a certificate cannot be deleted.

## Step by step

The same steps are also right in the dashboard: in the **Add DNS provider** dialog,
**How to set up …** opens the guide for the chosen provider, and under **Account** the one for
ZeroSSL.

### Cloudflare

1. Sign in at dash.cloudflare.com and open **API Tokens** from the profile at the top right.
2. Click **Create Token** and pick the **Edit zone DNS** template. It grants
   *Zone · DNS · Edit*.
3. Under **Zone Resources** choose *Include*, *Specific zone* and your domain. The token can
   then only change this one zone.
4. Click **Continue to summary** and **Create Token**. Copy the token right away, Cloudflare
   shows it only once.
5. In JustDNS pick **Cloudflare**, give it a name, paste the token under **API token** and save.

### deSEC

1. Sign in at desec.io and open **Token Management**.
2. Add a new token with **+**, named *JustDNS* for example.
3. Copy the token right away, deSEC shows it only once.
4. In JustDNS pick **deSEC**, give it a name, paste the token and save. deSEC requires a TTL of
   at least one hour, so issuing takes a little longer.

### Hetzner

1. Sign in at console.hetzner.com and open the project that holds your DNS zone. Move zones from
   the old DNS Console to the Hetzner Console first.
2. Open **Security** on the left, then the **API Tokens** tab and **Generate API Token**.
3. Enter a description and choose the **Read & Write** permission.
4. Copy the token right away, Hetzner shows it only once.
5. In JustDNS pick **Hetzner**, give it a name, paste the token and save.

### RFC 2136 (BIND as example)

1. Create a key on the DNS server: `tsig-keygen -a hmac-sha256 acme-update`
2. Add the output to `named.conf` and allow TXT updates with this key for the zone. The zone has
   to be dynamically writable:

```
key "acme-update" {
    algorithm hmac-sha256;
    secret "…";
};

zone "example.com" {
    type primary;
    file "/var/lib/bind/example.com.zone";
    update-policy { grant acme-update zonesub TXT; };
};
```

3. Reload BIND, for example with `rndc reconfig`.
4. In JustDNS pick **RFC 2136** and enter: **DNS server** (IP or name, JustDNS talks DNS over
   TCP port 53), **Zone**, **Key name** `acme-update`, **Algorithm** `hmac-sha256` and as
   **TSIG key** the value after `secret`.

### Then

1. Click **Test** on the provider and enter a domain. JustACME reports the zone it found.
2. **Add certificate**, pick **Staging** as CA first and save. The table shows the steps live.
3. Once that works, edit the certificate and switch to **Let's Encrypt**. JustACME fetches the
   real certificate right away.
4. Under **Certificates** pick the new certificate for DoT, DoH, the module web server or the
   [dashboard over HTTPS](certificates.md#dashboard-over-https).

### ZeroSSL

1. Create an account at app.zerossl.com or sign in.
2. Open **Developer** and click **Generate** under **EAB Credentials for ACME Clients**.
3. Enter *EAB KID* and *EAB HMAC Key* in JustDNS under **Account** in the **ZeroSSL** tile and
   click **Save and check**. JustACME creates the account at ZeroSSL right away.
4. Once ZeroSSL shows **Ready**, pick **ZeroSSL** as CA on the certificate.

## Adding a certificate

**Add certificate** opens the form:

- **Names in the certificate**: one or more, separated by commas, at most 20. A leading `*.`
  gets a wildcard certificate.
- **Name**: what the certificate is called in the certificate store. Empty takes the first name.
- **DNS provider**: where the TXT record is set.
- **CA**: Let's Encrypt, **Staging** or ZeroSSL. Staging is for trying things out without
  limits; its certificates are not trusted. ZeroSSL needs the EAB credentials under **Account**.

On save, JustACME asks the DNS provider whether every name is in one of its zones. If the
provider finds no zone, for example because of a typo, nothing is saved and the message names
the name. If the provider cannot be reached right now, the certificate is saved anyway.
- **Auto renew**: see below.

After saving, JustACME fetches the certificate right away. The table shows the steps
**Account, Order, Set TXT, Visible, Check, Issue, Download**. At **Visible** JustACME waits until
the provider's authoritative servers serve the TXT record, for at most three minutes. Every
certificate key is ECDSA P-256.

If you later change the names, the CA or the provider, JustACME fetches a matching new
certificate right away. A CA change adds a new entry to the certificate store; otherwise the same
entry is replaced in place and everything that picked it keeps working.

### From rewrites and zones

The dialog of a [DNS rewrite](rewrites.md#linking-a-certificate) or a [JustZone](justzone.md)
entry offers **Request a new certificate**. It adds a certificate with the names of the entry
here (Let's Encrypt, renew automatically) and fetches it right away. With only one DNS provider
with an API token, that one is used, otherwise you pick one. If an existing JustACME entry already
covers the names, also through a wildcard, no new one is added. Only entries that renew
automatically are reused, none for Let's Encrypt Staging and, if you picked a provider, only
entries of that provider.

## Renewing

**Auto renew** can be switched per certificate, right in the table or in the form. New
certificates start with **on**.

- **on**: JustACME fetches a new certificate 30 days before expiry. The *Valid until* column
  shows from when.
- **off**: nothing happens by itself. Renewal only happens through **Renew now**. The column then
  shows how many days are left.

**Renew now** fetches a new certificate at any time, whatever the switch says.

When an order fails, the reason is shown in the row, for example a missing TXT record or a
rejected token. JustACME tries again with a growing gap: after one hour, then two, four and so on
up to once a day. The first failure sends a [notification](notifications.md) when notifications
are on and *Certificate expiring* is selected. Every attempt is in the
[system log](system-logs.md) under *Certificates & TLS*.

## Account

The top line shows how many CAs are ready. Below, every CA has a tile with check marks:
credentials (ZeroSSL only), account key, registered at the CA and certificates issued. The
state is **Ready**, **Not checked**, **Error** or **Credentials missing**.

- **Check now** creates the account at the CA right away or looks it up. If the CA refuses, for
  example because EAB key ID and HMAC key do not match, its answer shows in the tile. Checking
  and ordering run on the primary node only, every check is in the
  [audit log](users-roles-mfa.md) (`acme.account.check`).
- **ZeroSSL EAB key ID and HMAC key**: from the ZeroSSL dashboard under *Developer*. Only needed
  for ZeroSSL. The HMAC key is stored encrypted and not shown again. **Save and check** saves and
  checks at once. New credentials create a new ZeroSSL account, existing certificates stay valid.
- **E-mail**: optional. The CA sends notices there, about changes for example.

JustACME creates the account keys itself, one per CA. ZeroSSL often needs several minutes to
validate and issue. JustACME waits up to 15 minutes for a ZeroSSL certificate, two for Let's
Encrypt.

## Cluster

With [high availability](high-availability.md) only the **primary** orders and renews.
Providers, certificates, account and keys are synced to every node; the finished certificates
reach them through the certificate store sync. On the other nodes the page is read only. When
another node becomes the primary, that node renews from then on. In a cluster without a
primary no node orders, so that not every node fetches the same certificates; the page then
asks you to choose a primary.

## Backup

Providers, the list of certificates, account and all keys are part of the
[backup](backup.md). The fetched certificates themselves are not, like the whole certificate
store: after a restore on a fresh machine, JustACME fetches them again by itself. The file is
`/data/justacme.json` (`JUSTDNS_JUSTACME_PATH`) and is encrypted.

## Removing

**Remove** on a certificate first revokes it at the CA (Let's Encrypt or ZeroSSL), then deletes
it together with its entry from the certificate store. That way it is really gone at the CA as
well; ZeroSSL only allows revoking ACME certificates through the ACME client, not in its
portal. Revoking goes through your ACME account with the reason "cessation of operation". If
the account may not (for example after new ZeroSSL credentials), JustDNS signs with the
certificate's own key; the CA may record that as a compromised key. Expired certificates are
removed without revoking. While a fetch for the certificate is running, wait until it is done.

If the CA cannot be reached, removing stops and names the error. **Delete without revoking**
removes it anyway, the certificate then stays valid at the CA until it expires. The audit log
notes `revoked`, `not revoked` or `expired`.

While JustACME manages a certificate it cannot be deleted under Certificates; remove it here.
While DoT, DoH, the module web server or the dashboard still use the certificate it cannot be removed,
assign another one there first.

A certificate still linked to a rewrite or zone entry cannot be removed here. JustDNS names the
entries, unlink it there first.
