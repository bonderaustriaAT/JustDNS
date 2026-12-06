# JustACME

*A German version of this guide is in [justacme.de.md](justacme.de.md).*

JustACME gets real certificates from **Let's Encrypt** or **ZeroSSL** and renews them by itself.
The check runs over **DNS-01**: through your DNS provider's API, JustACME briefly sets a TXT
record under `_acme-challenge.<name>`, the CA reads it, then JustACME removes it again. JustDNS
does not have to be reachable from the internet for this, and wildcards like
`*.home.example.com` work too.

The certificates land in the [certificate store](certificates.md). There you pick them like any
other certificate for DoT, DoH, the block page or the dashboard over HTTPS.

## Switching it on

Turn the module on under **Settings → Modules** on the **JustACME** card. The **JustACME** page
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

## Adding a certificate

**Add certificate** opens the form:

- **Names in the certificate**: one or more, separated by commas, at most 20. A leading `*.`
  gets a wildcard certificate.
- **Name**: what the certificate is called in the certificate store. Empty takes the first name.
- **DNS provider**: where the TXT record is set.
- **CA**: Let's Encrypt, **Staging** or ZeroSSL. Staging is for trying things out without
  limits; its certificates are not trusted. ZeroSSL needs the EAB credentials under **Account**.
- **Auto renew**: see below.

After saving, JustACME fetches the certificate right away. The table shows the steps
**Account, Order, Set TXT, Visible, Check, Issue, Download**. At **Visible** JustACME waits until
the provider's authoritative servers serve the TXT record, for at most three minutes. Every
certificate key is ECDSA P-256.

If you later change the names, the CA or the provider, JustACME fetches a matching new
certificate right away. A CA change adds a new entry to the certificate store; otherwise the same
entry is replaced in place and everything that picked it keeps working.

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

- **E-mail**: optional. The CA sends notices there, about changes for example.
- **ZeroSSL EAB key ID and HMAC key**: from the ZeroSSL dashboard under *Developer*. Only needed
  for ZeroSSL. The HMAC key is stored encrypted and not shown again.

JustACME creates the account keys at the CA itself with the first certificate, one per CA.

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

**Remove** on a certificate only stops renewing it. The certificate already fetched stays in the
certificate store. While JustACME manages a certificate it cannot be deleted there; remove it
here first.
