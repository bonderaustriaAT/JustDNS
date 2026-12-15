# Encrypted client DNS (DoT & DoH)

*A German version of this guide is in [encrypted-dns.de.md](encrypted-dns.de.md).*

By default your devices talk to JustDNS **in the clear** on port 53: anyone on the
same network (or your internet provider, if the traffic leaves your house) can see
and tamper with the names they look up. **Encrypted client DNS** lets your own
devices reach JustDNS over an encrypted channel instead:

- **DNS-over-TLS (DoT)** on port **853** — this is what Android calls
  **“Private DNS”**.
- **DNS-over-HTTPS (DoH)** at **`/dns-query`** (port 8443 by default) — what
  browsers and many operating systems support.

This encrypts the link between your devices and JustDNS only. What JustDNS does
with a query — filtering, your per-device and per-group rules, caching, the
upstream lookup, is exactly the same as for a plain port-53 query. The hop to the
*upstream* resolvers is a separate setting (*Encrypt upstream* in the *JustDNS →
upstream resolvers* group; the shipped DNS4EU and Quad9 defaults use DoT); this adds
encryption on the *client* side too.

You find it under **Settings → Encryption** (turn on **Expert mode** at the top of
the settings page to reveal it), in the *Your devices → JustDNS* group. Both
endpoints are **off** until you turn them on.

## Setting it up

1. **Pick a hostname.** Enter the name your devices will use to reach JustDNS, for
   example `dns.fritz.box` or `dns.home`. This name goes into the certificate, so
   it must be the exact name the devices dial. DoT and DoH cannot be switched on
   without a hostname.
2. **Make the hostname resolve to JustDNS** on your network. Best put the name in
   **your router** (a local hostname entry), not in JustDNS itself. A
   [DNS rewrite](rewrites.md) in JustDNS works too, but has a catch: a device has to
   resolve the name **before** it can connect encrypted, and asks its current
   plaintext resolver to do so. If JustDNS answers that name itself, encrypted access
   hangs on unencrypted resolution by the same instance. In the router the entry is
   independent of that.
3. **Choose a certificate** for each endpoint (see below). Changing the hostname
   does not re-issue an existing certificate: generate one for the new name on the
   Certificates page. For one from the JustDNS CA, get it with **CA as .crt** or
   **CA as .pem** and install it on each device.
4. **Turn on DoT and/or DoH.** The endpoints start immediately — no restart.
5. **Point your devices at the endpoint** shown under *Endpoints to set up*.

## Seeing who asks encrypted

In the [query log](query-log.md) every row carries the transport it came in on: a **DoT** or **DoH** tag, while unencrypted queries on port 53 carry none. The filter bar's
**Transport** chips narrow the list to one transport or several at once, so you can see
which device already asks encrypted and which does not.

## The certificate

An encrypted connection needs a certificate the device trusts. DoT and DoH each
have a **certificate dropdown** (*Certificate for DoT* / *Certificate for DoH*):
pick any entry from the [certificate store](certificates.md), or *Default
(auto-generated)* for the store default. You can point both at the same certificate
or give each its own.

The certificates themselves are created and managed on the **Certificates** page
(System → Certificates). There you **generate** one from the JustDNS CA or **upload**
your own, give it a name, **renew** it in place when it is due, and **download the
JustDNS CA** to install on your devices. A fresh install already has a
certificate from the JustDNS CA named **Standard** that both endpoints use until you choose
otherwise. It is issued at the first start for the hostname set then, which on a new
install is usually empty (the certificate then only covers `localhost`), so generate
a certificate for your hostname once you have entered it. See the
[certificates guide](certificates.md) for the full workflow.

Picking a certificate here stores only your **choice**; nothing is uploaded on this
page, and renewing a certificate on the Certificates page is served live without
touching this screen.

## Pointing a device at JustDNS

The page shows the two ready-made endpoint addresses — copy them with the **Copy**
button:

- **DoT** — `your-hostname:853`
- **DoH** — `https://your-hostname:8443/dns-query`

**Android (Private DNS):** Settings → Network & internet → Private DNS → *Private
DNS provider hostname* → enter your hostname. Android uses DoT on 853. With a
certificate from the JustDNS CA you must install the CA first (below).

**A browser (Firefox, Chrome):** in the browser's secure-DNS / DoH setting, choose
a custom provider and paste the DoH URL.

**iOS / iPadOS:** iOS has no "Private DNS" switch. Use **Download profile
(.mobileconfig)** under *Endpoints to set up* (it needs the hostname to be set) and
install the profile via Settings → General → VPN & Device Management. The profile
points the device at the DoT endpoint. It is unsigned, so iOS shows a one-time "not
verified" note on install. With a publicly trusted certificate no CA install is
needed; with one from the JustDNS CA, trust the CA first.

**Whole-system DoH (Windows 11, macOS):** these accept a DoH URL in their network
settings or via a configuration profile. With a certificate from the JustDNS CA the system must
trust the CA first.

**With two nodes ([high availability](high-availability.md)).** Firefox and Chrome take
exactly **one** DoH URL and do not fall back to a second one: if that node is down, the
browser either fails or drops back to the system resolver, depending on its setting.
For a real fallback, set DoH at the system level instead. On Windows 11 enter both node
IPs as DNS servers (Settings → Network & internet → your adapter → DNS server
assignment → Edit) and give **each** IP its own DoH template, for example
`https://dns1.home.example:8443/dns-query` and `https://dns2.home.example:8443/dns-query`.
Windows then moves to the second server when the first does not answer. Each node
needs its own hostname and a certificate that covers it.

**Not behind a reverse proxy.** Point clients straight at JustDNS on port 8443, not
through Nginx Proxy Manager, Traefik, Caddy or similar. JustDNS ends TLS itself and,
for DoH, never trusts `X-Forwarded-For`. Behind a proxy every query would come from the
proxy's address: per-device and per-group rules would no longer match, and the query
log would show the proxy instead of the device. For a trusted certificate, use
[JustACME](justacme.md) or a certificate from the [Certificates](certificates.md) page
instead.

## DoH without any name resolution

DoT always needs a hostname: Android does not accept an IP address in its *Private
DNS* field, and the protocol has no bootstrap address. A device therefore has to
resolve the name once in the clear before it can connect encrypted.

With **DoH** you can avoid that. On the [Certificates](certificates.md) page you can
put **IP addresses** into a certificate alongside names. Generate one carrying
JustDNS's LAN address, select it as the certificate for DoH, and the endpoint works
over the IP directly:

```
https://192.168.20.2:8443/dns-query
```

That removes any name resolution, and with it any dependency on port 53. Firefox and
Chrome accept such a URL. The JustDNS CA still has to be installed on the device.

If JustDNS's IP changes the certificate no longer matches: give the instance a fixed
address before taking this route.

---

## For the technically curious

**What the endpoints are.** DoT is just DNS-over-TCP wrapped in TLS: JustDNS reuses
its length-framed TCP DNS handler over the decrypted stream. DoH is RFC 8484 — a
single `GET`/`POST /dns-query` endpoint speaking `application/dns-message`, served
over HTTP/1.1 or HTTP/2. Both terminate TLS inside JustDNS itself; there is no
reverse proxy, so the **client IP seen by the policy engine is the real device
address** and per-device/per-group rules apply unchanged. DoH responses carry a
`Cache-Control: max-age` equal to the smallest record TTL in the answer. A `GET`
carries the query base64url-encoded in the `dns` parameter; a `POST` body is limited
to 65,535 bytes, and a larger one is refused before it is read in full.

**Limits and timeouts.** Each listener (DoT, DoH, and plain TCP on 53) accepts at
most **512** open connections at a time. A TLS handshake must finish within **5 s**,
DoH request headers must arrive within **10 s**, and a connection with no read or
write progress for **15 s** is closed. HTTP/2 allows 64 concurrent streams per
connection. An error on one connection never stops the listener. Behind the
endpoints, each upstream query has **2 s**, and a whole lookup across all upstreams
tried has **4 s**; past that the client gets **SERVFAIL** instead of a hanging
request.

**Ports.** DoT listens on `0.0.0.0:853` and DoH on `0.0.0.0:8443` by default
(override with `JUSTDNS_DOT_LISTEN` / `JUSTDNS_DOH_LISTEN`). The container image
exposes both; your deployment maps them (`-p 853:853/tcp -p 8443:8443/tcp`). 443
is often taken by other services, which is why DoH defaults to 8443; put it behind
your own 443 only if nothing else there needs it.

**Where the certificate lives.** Certificates live in the
[certificate store](certificates.md) under `JUSTDNS_CERTS_DIR` (`/data/certs` in the
image), one sub-directory per certificate. DoT and DoH store only the **id** of the
one they serve (`dotCertId` / `dohCertId`); an empty id means the store default.
Because `/data` is the persistent volume, the store **survives image updates and
restarts** — a fingerprint stays the same across upgrades, so you install the CA
once. Keys are **not** included in a [configuration backup](backup.md) (a backup
carries the on/off settings, the hostname and the selections, not the server's
private identity); after restoring onto a fresh box, generate or re-upload the
certificates on the Certificates page. In a [cluster](high-availability.md) the
certificates themselves are synced between the nodes, but each node keeps its own
hostname and its own DoT/DoH selection.

**Installing the JustDNS CA.** Download it at the top of the
[Certificates page](certificates.md) first, as `.crt` or as `.pem`. It is the same CA
for the whole cluster, including where JustPort or JustHome show it. Then:

- **Windows:** double-click the file → *Install Certificate* → *Local
  Machine* → *Place all certificates in the following store* → **Trusted Root
  Certification Authorities**.
- **macOS:** open it in **Keychain Access** (System keychain), then set it to
  *Always Trust*.
- **iOS/iPadOS:** install the file as a profile (Settings → General → VPN & Device
  Management), then enable it under **General → About → Certificate Trust
  Settings**.
- **Android:** Settings → Security → *Encryption & credentials* → *Install a
  certificate* → **CA certificate**. Note that modern Android trusts user-installed
  CAs for the system resolver (Private DNS), but apps may not — this is fine for
  Private DNS.
- **Linux:** copy to `/usr/local/share/ca-certificates/justdns-ca.crt` and run
  `update-ca-certificates`.

**Verifying from the command line.**

```bash
# DoT
kdig +tls @your-hostname -p 853 example.com
# DoH (POST a wire-format query)
curl --http2 -H 'content-type: application/dns-message' \
  --data-binary @query.bin https://your-hostname:8443/dns-query | xxd
```

**DDR protection (RFC 9462).** Some clients (e.g. iOS) query
`_dns.resolver.arpa` for SVCB records when joining a network, attempting to
auto-upgrade to encrypted DNS (Discovery of Designated Resolvers). JustDNS
intercepts these queries and answers them locally with an empty response
(NODATA). Without this, the upstream would return its own DoT/DoH addresses
and the client would bypass JustDNS entirely.

**Security notes.** The private key is written owner-only (`0600`). An uploaded
certificate/key pair is validated before it replaces the live one, and a renewal is
written to temporary files first and renamed into place. Because JustDNS
terminates TLS, it never trusts an `X-Forwarded-For` header for the client IP — it
uses the real TLS peer address.
