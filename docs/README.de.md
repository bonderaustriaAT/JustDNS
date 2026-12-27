# JustDNS-Handbuch

Schritt-für-Schritt-Anleitungen für alles, was JustDNS kann, in einfacher Sprache.
Eine englische Fassung dieser Seite liegt daneben: [README.md](README.md).

Jede Anleitung erklärt **was ein Feature ist**, **wie man es Klick für Klick
bedient** und — wo ein Feature technischer ist — ergänzt einen klar
gekennzeichneten Abschnitt **„Für die technisch Neugierigen“** mit Funktionsweise und
Sonderfällen, gedacht für jemanden, der sich mit Netzwerk und DNS auskennt.

Neu bei JustDNS? Beginne mit [Ersteinrichtung](guides/setup.de.md), danach
[Die Übersicht](guides/overview.de.md).

## Anleitungen

| Anleitung | Worum es geht |
| --- | --- |
| [Ersteinrichtung](guides/setup.de.md) | Der Einrichtungs-Assistent, dein Admin-Konto, das Anmelden |
| [Die Übersicht](guides/overview.de.md) | Das Live-Dashboard: Zähler, Diagramm, aktivste Clients |
| [Das Protokoll](guides/query-log.de.md) | Was gefragt wurde, von welchem Gerät, wie es beantwortet wurde |
| [Warum eine Anfrage geblockt wurde (Entscheidungs-Trace)](guides/decision-trace.de.md) | Das Grund-Tag und der Trace pro Anfrage über die Stufen, die einen Block entschieden, mit Ein-Klick-Sprung zur Regel |
| [Privatsphäre-Dashboard](guides/privacy-trackers.de.md) | Sehen, mit welchen Firmen jedes Gerät redet; Tracker-Anfragen der Organisation dahinter zugeordnet |
| [Land & Netz der Antworten (GeoIP)](guides/geoip.de.md) | Land und Netz (ASN) hinter jeder Antwort sehen – offline |
| [Weltkarte & beobachtete Netze](guides/world-map.de.md) | Weltkarte, wohin die Geräte telefonieren; ein Land oder Netz beobachten, um es zu markieren und zu alarmieren |
| [DNSSEC-Validierung](guides/dnssec.de.md) | Antwort-Signaturen prüfen und manipulierte Antworten abweisen |
| [Rekursive Auflösung](guides/recursive-dns.de.md) | Ab den Root-Servern selbst auflösen statt an einen Upstream weiterleiten, optional mit Ausweichen |
| [Phishing-Schutz](guides/phishing.de.md) | Nachahmer-Domains (verwechselbare Zeichen, Punycode) und frisch registrierte Domains erkennen und wahlweise warnen oder blockieren |
| [Sperr- & Erlauben-Listen](guides/lists.de.md) | Blocklisten abonnieren, einzelne Domains erlauben oder sperren |
| [Blockierte Dienste](guides/blocked-services.de.md) | Ganze Dienste (TikTok, YouTube, …) mit einem Schalter sperren, global oder je Ebene |
| [Conditional Forwarding](guides/conditional-forwarding.de.md) | Zonen und Netze an eigene DNS-Server weiterleiten (Router, Firma, Tailscale), mit Namen im Protokoll |
| [JustHome](guides/justhome.de.md) | Startseiten fürs Heimnetz mit eigener Adresse, direkt auf der Seite gestaltet, Dock, Login und Erreichbarkeit |
| [JustPort](guides/justport.de.md) | Kurze Namen wie kino.justdns statt IP und Port: Weiterleitung für Webseiten, SRV für Minecraft |
| [JustZone](guides/justzone.de.md) | Eigene Zonen mit Wildcards, TTL je Eintrag und CNAME, unbekannte Namen weiterreichen oder NXDOMAIN |
| [JustACME](guides/justacme.de.md) | Echte Zertifikate von Let's Encrypt oder ZeroSSL per DNS-01 (Cloudflare, deSEC, Hetzner, RFC 2136), auch Wildcards, Auto-Erneuern pro Zertifikat |
| [JustConnect](guides/justconnect.de.md) | SSH zu deinen Geräten im Browser, Rechte pro JustDNS-Benutzer, gespeicherte Schlüssel, Host-Key-Prüfung |
| [JustDHCP](guides/dhcp.de.md) | Der eingebaute DHCPv4-Server: mehrere Pools, feste Zuweisungen, Leases, DNS-Registrierung und Ereignisse |
| [JustGeo](guides/justgeo.de.md) | DNS-Antworten nach Land blocken: Weltkarte, Presets, CDN-Schutz, GeoIP-Datenbank mit Auto-Update |
| [JustSpeed](guides/justspeed.de.md) | Periodische und manuelle Speedtests mit Download, Upload, Latenz, Zeitplan und Benachrichtigung |
| [Geräte](guides/devices.de.md) | Gib den Clients im Netzwerk sprechende Namen |
| [Design](guides/design.de.md) | Vier Farbwelten der Oberflaeche, per Klick umschaltbar, dazu hell und dunkel |
| [Richtlinien pro Gerät & Gruppe](guides/policies.de.md) | Gib einem Gerät oder einer Gruppe eigene Filterregeln |
| [Zeitpläne](guides/schedules.de.md) | Filterung nach wiederkehrendem Wochenplan pausieren oder verschärfen |
| [DNS-Rewrites & Adress-Objekte](guides/rewrites.de.md) | Eigene Namen aus festen Adressen beantworten |
| [Verschlüsseltes Client-DNS (DoT & DoH)](guides/encrypted-dns.de.md) | Geräte erreichen JustDNS per DNS-over-TLS und DNS-over-HTTPS |
| [Zertifikate](guides/certificates.de.md) | Der benannte TLS-Zertifikatsspeicher, aus dem DoT, DoH und der Modul-Webserver schöpfen |
| [Einstellungen](guides/settings.de.md) | Resolver, Tempo, Block-Antwort, Safe Search, Protokollierung und mehr |
| [Benutzer, Rollen & Zwei-Faktor](guides/users-roles-mfa.de.md) | Konten anlegen, festlegen, was jeder ändern darf, Anmeldungen per MFA absichern und API-Tokens für Integrationen erstellen |
| [Browser-Härtung](guides/browser-hardening.de.md) | Die HTTP-Sicherheits-Header, die das Dashboard sendet, standardmäßig aktiv |
| [Zustand](guides/health.de.md) | Je Knoten Container-RAM, Festplatte, DNS, Version und Updater auf einen Blick |
| [System & Diagnose](guides/system-logs.de.md) | Support-Bundle, aktuelle Probleme, Zeitleiste, Fehler nachstellen und das Diagnose-Protokoll |
| [Home Assistant](guides/home-assistant.de.md) | JustDNS in Home Assistant anzeigen und steuern, mit der HACS-Integration und einem API-Token |
| [Prometheus-Metriken](guides/metrics.de.md) | Betriebskennzahlen unter `/metrics` für ein externes Monitoring-System bereitstellen |
| [Geplante Berichte](guides/reports.de.md) | Tägliche oder wöchentliche Zusammenfassungen des DNS-Geschehens, in der App angesehen und als HTML oder CSV heruntergeladen |
| [Benachrichtigungen & Alerts](guides/notifications.de.md) | Webhook-Alerts bei Node-Ausfall, Update, ablaufendem Zertifikat, Geräte-Spike oder einem beobachteten Land oder Netz |
| [Übernahme aus Pi-hole und AdGuard](guides/uebernahme.de.md) | Blocklisten-Abos, Block- und Freigaberegeln und Geräte aus einer vorhandenen Installation übernehmen, live oder aus einer Datei; es wird nur ergänzt, Konten und Passwörter nie |
| [Sicherung & Wiederherstellung](guides/backup.de.md) | Die ganze Konfiguration in eine Datei sichern und zurückholen |
| [JustDNS auf dem Raspberry Pi](guides/raspberry-pi.de.md) | Installation auf einem Pi mit 64-bit-System, welche Modelle passen |
| [JustDNS im LXC ohne Docker](guides/lxc.de.md) | Installation als systemd-Dienst im Debian-LXC, Pfade, Updates, DHCP und Port 53 |
| [JustDNS aktualisieren](guides/updates.de.md) | Auf GitHub prüfen und mit einem Klick updaten, mit automatischer Sicherung |
| [Hochverfügbarkeit](guides/high-availability.de.md) | Bis zu acht Knoten betreiben, die synchron bleiben, sodass jeder von ihnen antworten kann |
| [Verschlüsselung im Ruhezustand](guides/secrets-at-rest.de.md) | Konten und geheime Einstellungen liegen automatisch verschlüsselt auf der Platte — ein geklautes Volume oder Backup ist ohne den Schlüssel wertlos |
| [Installation](guides/installation.de.md) | Docker, Raspberry Pi, Unraid, Proxmox oder NAS: der passende Weg für deine Umgebung |
| [JustDNS in Docker](guides/docker.de.md) | Images, Volumes, Ports, Compose-Optionen und Sicherheitseinstellungen |
| [Statistik](guides/stats.de.md) | Anfragen, Cache-Quote, Blockierungen, Upstream-Anfragen und Latenz im Zeitverlauf |
| [Erweiterte Adblock-Syntax](guides/extended-syntax.de.md) | Ausnahmen mit `@@` sowie `$important`, `$dnstype` und `$denyallow` in Blocklisten |
| [JustDHCP](guides/dhcp.de.md) | Der eingebaute DHCPv4-Server: mehrere Pools, feste Zuweisungen, Leases und Ereignisse |
| [JustConnect Scripts](guides/justconnect-scripts.de.md) | Befehle auf mehreren Servern gleichzeitig ausführen und die Ergebnisse vergleichen |
| [MCP Connector](guides/mcp.de.md) | Lesenden Zugriff für externe Werkzeuge einrichten |
| [Passwort und MFA zurücksetzen](guides/password-reset.de.md) | Zugang per Kommandozeile oder Umgebungsvariable zurückholen |

## Wie die Filterung zusammenspielt

JustDNS beantwortet jede DNS-Frage, die dein Netzwerk stellt. Für jede Frage läuft
eine kurze, feste Kette ab:

1. **Lokale Rewrites** — hast du für einen Namen eine eigene Antwort hinterlegt
   (siehe [Rewrites](guides/rewrites.de.md)), wird sie sofort zurückgegeben.
2. **Filterung**: der Name wird gegen die Richtlinie geprüft, die für den
   fragenden Client gilt. Eine **Freigabe** gewinnt immer über eine **Sperre**.
   Welche Listen und Regeln gelten, hängt vom Client ab (siehe
   [Richtlinien](guides/policies.de.md)); standardmäßig bekommt jeder Client die
   **globale Standard-Richtlinie** aus [Listen](guides/lists.de.md). Der [Phishing-Schutz](guides/phishing.de.md) im
   Block-Modus lehnt den Namen ebenfalls hier ab.
3. **Safe Search**: Suchmaschinen werden auf ihre gefilterten Endpunkte gelenkt.
4. **Cache & Upstream** — alles, was oben nicht beantwortet wurde, wird bei deinen
   Resolvern nachgefragt und die Antwort fürs nächste Mal zwischengespeichert.
5. **Antwort-Prüfung:** eine aufgelöste Antwort wird doch noch geblockt, wenn ihr
   CNAME auf einen Namen aus einer hinterlegten Blockliste zeigt (CNAME-Cloaking entlarven) oder eine
   ihrer Adressen auf einer Response-IP-Liste steht.

Der Cache enthält nur echte Upstream-Antworten, die für alle gleich sind — deshalb
kostet die Filterung pro Gerät kein Tempo.

Installation und Umgebungsvariablen beschreibt
[JustDNS in Docker betreiben](docker.md) (Englisch).
