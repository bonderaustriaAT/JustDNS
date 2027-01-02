# HTTP/3

JustDNS liefert das Web-Interface automatisch per HTTP/3 (QUIC) aus, sobald HTTPS aktiviert ist. HTTP/3 nutzt UDP statt TCP und baut Verbindungen schneller auf.

## Voraussetzungen

- HTTPS muss in den Einstellungen aktiviert sein
- Ein gültiges Zertifikat muss konfiguriert sein
- UDP-Port muss auf dem gleichen Port wie HTTPS erreichbar sein (Standard: 9443)

## Funktionsweise

- HTTP/3 startet automatisch neben dem HTTPS-Listener auf demselben Port (TCP für HTTPS, UDP für QUIC)
- Browser erfahren über den `Alt-Svc`-Header in HTTPS-Antworten, dass HTTP/3 verfügbar ist
- Zertifikatwechsel werden automatisch übernommen
- Dieselben Routen und Middleware wie bei HTTPS

## Deaktivieren

HTTP/3 lässt sich per Umgebungsvariable abschalten:

```
JUSTDNS_DISABLE_H3=1
```

Der HTTPS-Listener bleibt davon unberührt.

## Firewall

Damit HTTP/3 funktioniert, muss **UDP** auf dem HTTPS-Port (Standard 9443) freigeschaltet sein. TCP bleibt weiterhin für reguläres HTTPS nötig.

## Technische Details

- Protokoll: QUIC (RFC 9000) + HTTP/3 (RFC 9114)
- ALPN: `h3`
- Maximal 64 gleichzeitige QUIC-Verbindungen
- Alt-Svc-Header: `h3=":PORT"; ma=86400`
