# HTTP/3

JustDNS automatically serves the web interface over HTTP/3 (QUIC) when HTTPS is enabled. HTTP/3 uses UDP instead of TCP for faster connection establishment.

## Requirements

- HTTPS must be enabled in the settings
- A valid certificate must be configured
- The UDP port must be reachable on the same port as HTTPS (default: 9443)

## How it works

- HTTP/3 starts automatically alongside the HTTPS listener on the same port (TCP for HTTPS, UDP for QUIC)
- Browsers discover HTTP/3 via the `Alt-Svc` header in HTTPS responses
- Certificate changes are picked up automatically
- Same routes and middleware as HTTPS

## Disabling

HTTP/3 can be disabled with an environment variable:

```
JUSTDNS_DISABLE_H3=1
```

The HTTPS listener is not affected.

## Firewall

For HTTP/3 to work, **UDP** must be open on the HTTPS port (default 9443). TCP remains necessary for regular HTTPS.

## Technical details

- Protocol: QUIC (RFC 9000) + HTTP/3 (RFC 9114)
- ALPN: `h3`
- Up to 64 concurrent QUIC connections
- Alt-Svc header: `h3=":PORT"; ma=86400`
